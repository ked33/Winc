//! 多行 img 的独占结束符不能成为 Markdown 引用块。

use std::ops::Range;

use pulldown_cmark::{CowStr, Event, Parser, Tag, TagEnd};

use super::super::options;

/// 将完整 img 的独占 `>` 临时写成等长的 `/>`。img 是空元素，两者语义相同；
/// 只借用结束符前的空白，不修改源文档。普通引用、代码和不完整标签保持原样。
pub(in super::super) fn mask(text: &str) -> (Option<String>, Vec<(usize, u8)>) {
    if !text.contains('\n')
        || !text.lines().any(|line| {
            let line = line.trim();
            line.ends_with('>') && line.bytes().all(|b| b == b'>' || b.is_ascii_whitespace())
        })
        || !text
            .as_bytes()
            .windows(4)
            .any(|s| s.eq_ignore_ascii_case(b"<img"))
    {
        return (None, Vec::new());
    }
    let mut candidates = Vec::new();
    let mut quotes = 0;
    let mut code = false;
    for (event, range) in Parser::new_ext(text, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Text(_) if !code => {
                for (offset, _) in text[range.clone()].match_indices('<') {
                    let start = range.start + offset;
                    if !super::super::mark::escaped(text, start)
                        && text
                            .as_bytes()
                            .get(start..start + 4)
                            .is_some_and(|s| s.eq_ignore_ascii_case(b"<img"))
                        && text
                            .as_bytes()
                            .get(start + 4)
                            .is_some_and(u8::is_ascii_whitespace)
                    {
                        candidates.push((start, quotes));
                    }
                }
            }
            _ => {}
        }
    }
    let mut out: Option<Vec<u8>> = None;
    let mut changed = Vec::new();
    let mut consumed = 0;
    for (start, quotes) in candidates {
        if start < consumed {
            continue;
        }
        let Some((end, tag)) = candidate(text, start, quotes) else {
            continue;
        };
        let close = end - 1;
        let line = text[..close].rfind('\n').map_or(start, |at| at + 1);
        if line <= start
            || !text[line..close]
                .bytes()
                .all(|b| b.is_ascii_whitespace() || b == b'>')
        {
            continue;
        }
        // 紧贴容器前缀的 `>>` 没有可借用空白；不改变它的容器归属。
        let slash = close - 1;
        if !text.as_bytes()[slash].is_ascii_whitespace() {
            continue;
        }
        // 完整标签交由同一 HTML 语法验证；展平只用于验证，不改变解析事件的位置。
        let flat = tag.replace(['\r', '\n'], " ");
        let probe = format!("{flat} x");
        if !Parser::new_ext(&probe, options())
            .into_offset_iter()
            .any(|(event, range)| matches!(event, Event::InlineHtml(_)) && range == (0..flat.len()))
        {
            continue;
        }
        let bytes = out.get_or_insert_with(|| text.as_bytes().to_vec());
        if text.as_bytes()[slash] == b'\n' && slash > 0 && text.as_bytes()[slash - 1] == b'\r' {
            changed.push((slash - 1, b'\r'));
            bytes[slash - 1] = b' ';
        }
        changed.push((slash, text.as_bytes()[slash]));
        bytes[slash] = b'/';
        consumed = end;
    }
    (
        out.map(|bytes| String::from_utf8(bytes).expect("只替换 ASCII 空白")),
        changed,
    )
}

/// 逐行略过已有引用前缀，按 HTML 属性引号寻找结束符；遇到空行就结束候选。
fn candidate(text: &str, start: usize, quotes: usize) -> Option<(usize, String)> {
    let bytes = text.as_bytes();
    let mut tag = String::new();
    let mut at = start;
    let mut quote = None;
    let mut value = false;
    while at < bytes.len() {
        if at > start && bytes[at - 1] == b'\n' {
            for _ in 0..quotes {
                let spaces = bytes[at..]
                    .iter()
                    .take_while(|&&b| b == b' ')
                    .count()
                    .min(3);
                if bytes.get(at + spaces) != Some(&b'>') {
                    break;
                }
                at += spaces + 1;
                if bytes.get(at).is_some_and(|b| matches!(b, b' ' | b'\t')) {
                    at += 1;
                }
            }
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            if text[at..end].trim().is_empty() {
                return None;
            }
        }
        let c = text[at..].chars().next()?;
        tag.push(c);
        at += c.len_utf8();
        if let Some(open) = quote {
            if c == open {
                quote = None;
                value = false;
            }
        } else {
            match c {
                '>' => return Some((at, tag)),
                '<' if at > start + 1 => return None,
                '\'' | '"' if value => quote = Some(c),
                '=' => value = true,
                c if value && c.is_whitespace() => {}
                _ => value = false,
            }
        }
    }
    None
}

/// HTML 事件省略了容器前缀；按每行原文后缀对齐，只恢复借用过的字节。
/// 恢复换行后，HTML builder 仍可逐行映射到未修改的源文档。
pub(in super::super) fn restore(
    html: &mut CowStr<'_>,
    range: &Range<usize>,
    text: &str,
    changed: &[(usize, u8)],
) {
    let first = changed.partition_point(|(at, _)| *at < range.start);
    let changes = &changed[first..];
    if changes.first().is_none_or(|(at, _)| *at >= range.end) {
        return;
    }
    let mut out = html.as_bytes().to_vec();
    let mut source = range.start;
    let mut shown = 0;
    for (raw, line) in text[range.clone()]
        .split_inclusive('\n')
        .zip(html.split_inclusive('\n'))
    {
        let prefix = raw
            .trim_end_matches(['\r', '\n'])
            .len()
            .saturating_sub(line.trim_end_matches(['\r', '\n']).len());
        let begin = source + prefix;
        let end = source + raw.len();
        let first = changes.partition_point(|(at, _)| *at < begin);
        for &(at, original) in changes[first..].iter().take_while(|(at, _)| *at < end) {
            if let Some(byte) = out.get_mut(shown + at - begin) {
                *byte = original;
            }
        }
        source = end;
        shown += line.len();
    }
    *html = CowStr::from(String::from_utf8(out).expect("只恢复 ASCII 空白"));
}
