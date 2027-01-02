//! 按解析事件定位光标所在的完整行内格式，源码中的空白与容器前缀保留原样。

use std::ops::Range;

use pulldown_cmark::{Event, Tag};

use super::super::{Block, emphasis, mark, reveal};

/// 一段行内格式在输入片段中的原文字节范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSpan {
    /// 含两端完整标记的范围。
    pub source: Range<usize>,
    /// 两端标记之间的原文；保留空白、换行、嵌套格式以及续行的引用或列表前缀。
    pub content: Range<usize>,
}

/// 返回光标所在的最内层目标格式；光标紧接开标记或紧靠闭标记时也属于正文。
///
/// `text` 是当前段落、标题或表格单元格的原文，`caret` 是其中的字节偏移。`marker` 为
/// `**`、`*`、`~~`、`==` 或反引号；粗体、斜体也识别下划线形式的源码。只接受解析后的
/// 有效格式，不把转义、未闭合标记或代码里的字面符号当成可移除的标记。
/// 返回原文范围而非解析后的文字，以免切换格式时规范化空格、换行或内部格式。
pub fn inline_span_at(text: &str, caret: usize, marker: &str) -> Option<InlineSpan> {
    let present = match marker {
        "**" | "*" => text.contains(['*', '_']),
        "~~" => text.contains('~'),
        "==" => text.contains("=="),
        "`" => text.contains('`'),
        _ => return None,
    };
    if !present || !text.is_char_boundary(caret) {
        return None;
    }
    let lines = reveal::Lines::strip(text);
    let input = emphasis::Input::new(&lines.plain);
    let mut found: Option<InlineSpan> = None;
    let mut text_ranges = Vec::new();
    let mut literal_end = 0;
    let mut consider = |range: Range<usize>, width: usize| {
        if width == 0 || width * 2 >= range.len() {
            return;
        }
        // 标记串是连续的 ASCII；按最后一个标记字节映射，避免吸收续行去掉的前缀。
        let source = lines.to_text(range.start)..lines.to_text(range.end - 1) + 1;
        let content = source.start + width..source.end - width;
        if (content.start..=content.end).contains(&caret)
            && found
                .as_ref()
                .is_none_or(|span| source.len() < span.source.len())
        {
            found = Some(InlineSpan { source, content });
        }
    };
    for (event, range) in input.events() {
        if marker == "==" {
            match event {
                Event::Start(
                    Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) | Tag::Image { .. },
                ) => literal_end = range.end,
                Event::Text(_) if range.start >= literal_end => text_ranges.push(range),
                _ => {}
            }
            continue;
        }
        let bytes = &lines.plain.as_bytes()[range.clone()];
        let width = match (marker, event) {
            ("**", Event::Start(Tag::Strong)) => 2,
            ("*", Event::Start(Tag::Emphasis)) => 1,
            ("~~", Event::Start(Tag::Strikethrough)) => {
                bytes.iter().take_while(|&&b| b == b'~').count()
            }
            ("`", Event::Code(_)) => {
                let width = bytes.iter().take_while(|&&b| b == b'`').count();
                if bytes.iter().rev().take_while(|&&b| b == b'`').count() != width {
                    continue;
                }
                width
            }
            _ => continue,
        };
        consider(range, width);
    }
    if marker == "==" {
        if !text_ranges
            .iter()
            .any(|range| lines.plain[range.clone()].contains("=="))
        {
            return None;
        }
        // 自动链接及 HTML 代码样式里的 == 也可能是 Text 事件。先排除实际可见的标记，
        // 再配对，避免它们抢走外围高亮的闭标记。仅高亮需要这次与预览一致的可见性校验。
        let inline = match reveal::reveal(text, None, None) {
            Block::Paragraph(inline) | Block::Heading(_, inline) => inline,
            _ => return None,
        };
        let mut visible = inline
            .map
            .0
            .iter()
            .map(|anchor| {
                let start = anchor.source as usize;
                start..start + (anchor.len as usize).max(1)
            })
            .collect::<Vec<_>>();
        visible.sort_unstable_by_key(|range| range.start);
        let mut ends = Vec::with_capacity(visible.len());
        for range in &visible {
            ends.push(range.end.max(ends.last().copied().unwrap_or(0)));
        }
        for [open, close] in mark::highlight_pairs(&lines.plain, |at| {
            let i = text_ranges.partition_point(|range| range.end <= at);
            if !text_ranges
                .get(i)
                .is_some_and(|range| range.start <= at && at + 2 <= range.end)
            {
                return true;
            }
            let start = lines.to_text(at);
            let i = ends.partition_point(|&end| end <= start);
            visible.get(i).is_some_and(|range| range.start < start + 2)
        }) {
            consider(open.start..close.end, 2);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unwrap(marked: &str, marker: &str) -> Option<String> {
        let caret = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let span = inline_span_at(&text, caret, marker)?;
        let after = caret - (span.content.start - span.source.start);
        let mut plain = format!(
            "{}{}{}",
            &text[..span.source.start],
            &text[span.content],
            &text[span.source.end..],
        );
        plain.insert(after, '|');
        Some(plain)
    }

    #[test]
    fn every_content_boundary_targets_the_whole_span() {
        for (text, marker, width) in [
            ("`sadjsaasd  sadas`", "`", 1),
            ("`` 中文 `code`  🙂 ``", "`", 2),
            ("`   `", "`", 1),
            ("**sadjsaasd  sadas**", "**", 2),
            ("__中文  🙂__", "**", 2),
            ("*sadjsaasd  sadas*", "*", 1),
            ("_中文  🙂_", "*", 1),
            ("~~sadjsaasd  sadas~~", "~~", 2),
            ("==中文  🙂==", "==", 2),
        ] {
            let content = width..text.len() - width;
            for caret in (content.start..=content.end).filter(|&at| text.is_char_boundary(at)) {
                assert_eq!(
                    inline_span_at(text, caret, marker),
                    Some(InlineSpan {
                        source: 0..text.len(),
                        content: content.clone(),
                    }),
                    "{text:?}, caret {caret}"
                );
            }
            for caret in (0..content.start).chain(content.end + 1..=text.len()) {
                assert_eq!(
                    inline_span_at(text, caret, marker),
                    None,
                    "{text:?}: {caret}"
                );
            }
        }
    }

    #[test]
    fn removal_preserves_raw_content_and_container_prefixes() {
        for (marked, marker, expected) in [
            ("前 `sad|jsaasd  sadas` 后", "`", "前 sad|jsaasd  sadas 后"),
            ("`sadjsaasd  |sadas`", "`", "sadjsaasd  |sadas"),
            ("`sadjsaasd  sadas|`", "`", "sadjsaasd  sadas|"),
            ("`` 中文 `字面` | ``", "`", " 中文 `字面` | "),
            ("`甲` `乙| 丙`", "`", "`甲` 乙| 丙"),
            ("> `前行\r\n> 后|行`", "`", "> 前行\r\n> 后|行"),
            ("> **前行\r\n> 后|行**", "**", "> 前行\r\n> 后|行"),
            ("> `前|行`\r\n> 后行", "`", "> 前|行\r\n> 后行"),
            ("- *前行\n  后|行*", "*", "- 前行\n  后|行"),
            ("- `前|行`\n  后行", "`", "- 前|行\n  后行"),
            ("[链接 `代|码`](target)", "`", "[链接 代|码](target)"),
            ("[链接 ==文|字==](target)", "==", "[链接 文|字](target)"),
            ("==前 **后|文**==", "==", "前 **后|文**"),
            ("**前 ==后|文==**", "**", "前 ==后|文=="),
            (
                "==前 https://e.com/?q==x==y 后|文==",
                "==",
                "前 https://e.com/?q==x==y 后|文",
            ),
            (
                "==前 <code>==字面==</code> 后|文==",
                "==",
                "前 <code>==字面==</code> 后|文",
            ),
        ] {
            assert_eq!(
                unwrap(marked, marker).as_deref(),
                Some(expected),
                "{marked:?}"
            );
        }
    }

    #[test]
    fn nested_and_adjacent_formats_remove_only_the_innermost_target() {
        for (marked, marker, expected) in [
            ("***a |b***", "**", "*a |b*"),
            ("***a |b***", "*", "**a |b**"),
            ("___a |b___", "**", "_a |b_"),
            ("___a |b___", "*", "__a |b__"),
            (
                "**outer __inner |text__ end**",
                "**",
                "**outer inner |text end**",
            ),
            ("*outer _inner |text_ end*", "*", "*outer inner |text end*"),
            ("**a b** **c |d**", "**", "**a b** c |d"),
            ("==a b== ==c |d==", "==", "==a b== c |d"),
            ("~~a b~~ ~~c |d~~", "~~", "~~a b~~ c |d"),
        ] {
            assert_eq!(
                unwrap(marked, marker).as_deref(),
                Some(expected),
                "{marked:?}"
            );
        }
    }

    #[test]
    fn literal_unclosed_and_outside_markers_are_not_format_content() {
        for (marked, marker) in [
            (r"\`字|面\`", "`"),
            ("`未|闭合", "`"),
            ("`第一段` | `第二段`", "`"),
            ("`|`code``", "`"),
            ("``code`|`", "`"),
            ("```text\n`字|面`\n```", "`"),
            ("    `字|面`", "`"),
            ("<pre>\n`字|面`\n</pre>", "`"),
            ("[链接](https://example.test/`字|面`)", "`"),
            ("`**a |b**`", "**"),
            ("`*a |b*`", "*"),
            ("`~~a |b~~`", "~~"),
            ("`==a |b==`", "=="),
            (r"\*a |b\*", "*"),
            (r"\==a |b==", "=="),
            ("**a |b", "**"),
            // 单波浪线已用于下标，不能把它识别为删除线。
            ("~sadjsa|asd  sadas~", "~~"),
            ("H~2|~O", "~~"),
            ("~~a |b", "~~"),
            ("==a |b", "=="),
            ("== a |b==", "=="),
            ("==a |b ==", "=="),
            ("$==a |b==$", "=="),
            ("<code>==a |b==</code>", "=="),
            ("<span title=\"==a |b==\">text</span>", "=="),
            ("https://e.com/?q==x|==y", "=="),
            ("<https://e.com/?q==x|==y>", "=="),
            ("[链接](https://e.com/?q==x|==y)", "=="),
        ] {
            assert_eq!(unwrap(marked, marker), None, "{marked:?}");
        }
        assert_eq!(inline_span_at("`中文`", 2, "`"), None);
    }
}
