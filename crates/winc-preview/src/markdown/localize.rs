//! 将点击的图片引用改为本地地址；只生成文本编辑，不读取或写入文件。

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Tag, TagEnd};

use crate::convert::{destination, html_attr};
use crate::data_image::ImageUrl;

/// 将原文 `text` 中从字节 `at` 开始的图片引用改为 `replacement`。
///
/// `expected` 是该图片当前的 [`ImageUrl::as_str`]，用于拒绝过期的点击位置。返回要替换的
/// 字节范围和新文字；不会改写其余引用或引用定义。行内 Markdown 保留原始替代文字、尺寸、
/// 标题和外层链接；引用式图片仅将本次引用改为行内写法。HTML 改当前 `<img>` 的 `src`，
/// 或当前主题实际采用的 `<source srcset>` 的第一个地址。
///
/// `dark` 表示当前主题。`<picture>` 必须闭合且仅含一个图片，不改变另一主题或后续候选。
/// 位置不是图片、来源不匹配、复杂语法无法准确定位时返回 `None`。
pub fn replace_image_url(
    text: &str,
    at: usize,
    expected: &str,
    replacement: &str,
    dark: bool,
) -> Option<(Range<usize>, String)> {
    if !text.is_char_boundary(at) || replacement.is_empty() {
        return None;
    }
    let input = super::emphasis::Input::new(text);
    let mut sources = Sources::default();
    let mut html_block: Option<Range<usize>> = None;
    for (event, range) in input.events() {
        match event {
            Event::Start(Tag::HtmlBlock) => html_block = Some(range.start..range.start),
            Event::End(TagEnd::HtmlBlock) => {
                if let Some(range) = html_block.take()
                    && let Some(found) =
                        html(text, range, at, &mut sources, (expected, replacement, dark))
                {
                    return found;
                }
            }
            Event::Html(_) if html_block.is_some() => {
                if let Some(block) = &mut html_block {
                    block.end = range.end;
                }
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                ..
            }) if range.start == at => {
                if ImageUrl::from(dest_url.as_ref()).as_str() != expected {
                    return None;
                }
                return markdown(text, range, link_type, &title, replacement);
            }
            Event::Html(_) | Event::InlineHtml(_) => {
                if let Some(found) =
                    html(text, range, at, &mut sources, (expected, replacement, dark))
                {
                    return found;
                }
            }
            _ => {}
        }
    }
    None
}

fn markdown(
    text: &str,
    mut range: Range<usize>,
    kind: LinkType,
    title: &str,
    replacement: &str,
) -> Option<(Range<usize>, String)> {
    let image = text.get(range.clone())?;
    let alt = alt_source(image)?;
    if kind == LinkType::Inline {
        let open = alt.end + 1;
        if image.as_bytes().get(open) != Some(&b'(') {
            return None;
        }
        let span = inline_destination(image, open + 1)?;
        return Some((
            range.start + span.start..range.start + span.end,
            destination(replacement),
        ));
    }
    if !matches!(
        kind,
        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
    ) {
        return None;
    }
    let suffix = image.get(alt.end + 1..)?;
    if !suffix.is_empty() && !(suffix.starts_with('[') && suffix.ends_with(']')) {
        return None;
    }
    // pulldown-cmark 的折叠引用范围不包含末尾 []；仅补当前图片紧邻的这两个字节。
    if kind == LinkType::Collapsed && text.get(range.end..)?.starts_with("[]") {
        range.end += 2;
    }
    let mut rewritten = format!("{}({})", &image[..alt.end + 1], destination(replacement));
    if !title.is_empty() {
        rewritten.pop();
        rewritten.push_str(" \"");
        for ch in title.chars() {
            if matches!(ch, '\\' | '"') {
                rewritten.push('\\');
            }
            rewritten.push(ch);
        }
        rewritten.push_str("\")");
    }
    Some((range, rewritten))
}

fn alt_source(image: &str) -> Option<Range<usize>> {
    let bytes = image.as_bytes();
    if !image.starts_with("![") {
        return None;
    }
    let (mut at, mut depth) = (2, 0);
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'`' => {
                let count = bytes[at..].iter().take_while(|b| **b == b'`').count();
                let mut close = at + count;
                let mut end = None;
                while let Some(next) = image.get(close..)?.find('`') {
                    close += next;
                    let run = bytes[close..].iter().take_while(|b| **b == b'`').count();
                    if run == count {
                        end = Some(close + run);
                        break;
                    }
                    close += run;
                }
                at = end.unwrap_or(at + count);
            }
            b'[' => {
                depth += 1;
                at += 1;
            }
            b']' if depth == 0 => return Some(2..at),
            b']' => {
                depth -= 1;
                at += 1;
            }
            _ => at += 1,
        }
    }
    None
}

fn inline_destination(image: &str, after_open: usize) -> Option<Range<usize>> {
    let bytes = image.as_bytes();
    let start =
        after_open + image.get(after_open..)?.len() - image.get(after_open..)?.trim_start().len();
    let mut i = start;
    if bytes.get(i) == Some(&b'<') {
        i += 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'>' => return Some(start..i + 1),
                _ => i += 1,
            }
        }
        return None;
    }
    let mut depth = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' if depth == 0 => return Some(start..i),
            b')' => {
                depth -= 1;
                i += 1;
            }
            b if b.is_ascii_whitespace() && depth == 0 => return Some(start..i),
            _ => i += 1,
        }
    }
    None
}

#[derive(Default)]
struct Sources {
    light: Option<Candidate>,
    dark: Option<Candidate>,
    picture: Option<usize>,
}

struct Candidate {
    url: String,
    edit: Option<(Range<usize>, bool)>,
}

// 外层 Option 表示是否已找到点击的 img；内层 None 表示该图片不能安全改写。
fn html(
    text: &str,
    range: Range<usize>,
    target: usize,
    sources: &mut Sources,
    (expected, replacement, dark): (&str, &str, bool),
) -> Option<Option<(Range<usize>, String)>> {
    let raw = text.get(range.clone())?;
    let mut from = 0;
    while let Some((tag_range, name_end)) = next_tag(raw, &mut from) {
        let tag = &raw[tag_range.clone()];
        let name = &tag[..name_end];
        let offset = range.start + tag_range.start;
        if name.eq_ignore_ascii_case("picture") {
            sources.picture = Some(offset - 1);
        } else if name.eq_ignore_ascii_case("/picture") {
            *sources = Sources::default();
        } else if name.eq_ignore_ascii_case("source") {
            let candidate = source_candidate(tag, name_end, offset);
            let media = super::html::attribute(tag, "media").unwrap_or_default();
            if media.contains("dark") {
                sources.dark = candidate;
            } else if media.contains("light") {
                sources.light = candidate;
            }
        } else if name.eq_ignore_ascii_case("img") {
            let light = sources.light.take();
            let selected = sources.dark.take().filter(|_| dark).or(light);
            if offset - 1 == target {
                let rewritten = (|| {
                    if parsed_url(text, target, dark)?.as_str() != expected {
                        return None;
                    }
                    if let Some(candidate) = selected {
                        if !single_picture(text, sources.picture?, target)
                            || ImageUrl::from(candidate.url).as_str() != expected
                        {
                            return None;
                        }
                        let (span, quoted) = candidate.edit?;
                        let url = html_attr(replacement).replace('\'', "&#39;");
                        return Some((span, if quoted { format!("\"{url}\"") } else { url }));
                    }
                    let src = super::html::attribute(tag, "src")?;
                    if ImageUrl::from(src.as_str()).as_str() != expected {
                        return None;
                    }
                    let value = attribute_value(tag, name_end, "src")?;
                    let raw = &tag[value.clone()];
                    let raw = if raw.starts_with(['\'', '"']) {
                        &raw[1..raw.len() - 1]
                    } else {
                        raw
                    };
                    if super::html::decode_entities(raw) != src {
                        return None;
                    }
                    Some((
                        offset + value.start..offset + value.end,
                        format!("\"{}\"", html_attr(replacement)),
                    ))
                })();
                return Some(rewritten);
            }
        }
    }
    None
}

/// 返回标签内部范围及标签名长度；跳过注释，不把属性引号内的尖括号当标签。
fn next_tag(text: &str, from: &mut usize) -> Option<(Range<usize>, usize)> {
    loop {
        let start = *from + text.get(*from..)?.find('<')?;
        if text[start..].starts_with("<!--") {
            *from = start + text[start..].find("-->")? + 3;
            continue;
        }
        let end = super::html::tag_end(text, start + 1)?;
        *from = end;
        let tag = &text[start + 1..end - 1];
        let name_end = tag
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '/'))
            .unwrap_or(tag.len());
        return Some((start + 1..end - 1, name_end));
    }
}

fn first_candidate(value: &str) -> Range<usize> {
    let start = value.len() - value.trim_start().len();
    let trimmed = &value[start..];
    let end = if trimmed
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
    {
        trimmed.find(char::is_whitespace).unwrap_or(trimmed.len())
    } else {
        trimmed
            .find(|c: char| c == ',' || c.is_whitespace())
            .unwrap_or(trimmed.len())
    };
    start..start + trimmed[..end].trim_end_matches(',').len()
}

fn source_candidate(tag: &str, name_end: usize, offset: usize) -> Option<Candidate> {
    let value = super::html::attribute(tag, "srcset")?;
    let url = value[first_candidate(&value)].to_owned();
    if url.is_empty() {
        return None;
    }
    let edit = (|| {
        let range = attribute_value(tag, name_end, "srcset")?;
        let raw = &tag[range.clone()];
        let quoted = raw.starts_with(['\'', '"']);
        let inner = if quoted { &raw[1..raw.len() - 1] } else { raw };
        let first = first_candidate(inner);
        if super::html::decode_entities(&inner[first.clone()]) != url {
            return None;
        }
        let at = offset + range.start + usize::from(quoted);
        Some((at + first.start..at + first.end, !quoted))
    })();
    Some(Candidate { url, edit })
}

fn single_picture(text: &str, start: usize, target: usize) -> bool {
    let mut from = start;
    let (mut pictures, mut images, mut matched) = (0, 0, false);
    while let Some((range, name_end)) = next_tag(text, &mut from) {
        let name = &text[range.start..range.start + name_end];
        if name.eq_ignore_ascii_case("picture") {
            pictures += 1;
            if pictures > 1 {
                return false;
            }
        } else if name.eq_ignore_ascii_case("/picture") {
            return pictures == 1 && images == 1 && matched;
        } else if name.eq_ignore_ascii_case("img") {
            images += 1;
            matched |= range.start - 1 == target;
        }
    }
    false
}

/// 用真实解析结果再次核验源码位置和当前主题，防止简化 HTML 扫描改到未显示的属性。
fn parsed_url(text: &str, target: usize, dark: bool) -> Option<ImageUrl> {
    use super::{Block, IMAGE_MARK, Inline};
    let parsed = super::parse(text);
    for (block, range) in parsed.blocks.iter().zip(&parsed.ranges) {
        if !range.contains(&target) {
            continue;
        }
        let inline = |inline: &Inline| {
            inline
                .text
                .match_indices(IMAGE_MARK)
                .zip(&inline.images)
                .find_map(|((at, _), image)| {
                    (range.start + inline.source_of(at)? == target).then(|| {
                        image
                            .dark
                            .as_ref()
                            .filter(|_| dark)
                            .unwrap_or(&image.url)
                            .clone()
                    })
                })
        };
        let mut pending = vec![block];
        while let Some(block) = pending.pop() {
            let found = match block {
                Block::Paragraph(text) | Block::Heading(_, text) => inline(text),
                Block::Quote(_, blocks) | Block::Footnote(_, blocks) => {
                    pending.extend(blocks);
                    None
                }
                Block::List(_, items) => {
                    pending.extend(items.iter().flat_map(|item| &item.blocks));
                    None
                }
                Block::Table(_, rows, _) => rows.iter().flatten().find_map(inline),
                Block::Details {
                    summary, blocks, ..
                } => {
                    pending.extend(blocks);
                    inline(summary)
                }
                Block::Code { .. } | Block::Math(..) | Block::Rule(_) => None,
            };
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

/// 精确扫描属性，返回值的范围（包含原引号）；不误认其他属性值中的同名片段。
fn attribute_value(tag: &str, mut at: usize, key: &str) -> Option<Range<usize>> {
    let bytes = tag.as_bytes();
    while at < bytes.len() {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let start = at;
        while bytes
            .get(at)
            .is_some_and(|b| !b.is_ascii_whitespace() && !b"=/".contains(b))
        {
            at += 1;
        }
        if at == start {
            return None;
        }
        let name = &tag[start..at];
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            continue;
        }
        at += 1;
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let value_start = at;
        if let Some(&quote @ (b'\'' | b'"')) = bytes.get(at) {
            at += 1;
            while bytes.get(at).is_some_and(|b| *b != quote) {
                at += 1;
            }
            if bytes.get(at) != Some(&quote) {
                return None;
            }
            at += 1;
        } else {
            while bytes.get(at).is_some_and(|b| !b.is_ascii_whitespace()) {
                at += 1;
            }
        }
        if name.eq_ignore_ascii_case(key) {
            return Some(value_start..at);
        }
    }
    None
}

#[cfg(test)]
mod tests;
