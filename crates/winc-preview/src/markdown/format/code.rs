//! 按解析事件定位光标所在的完整行内代码，源码中的空白与容器前缀保留原样。

use std::ops::Range;

use pulldown_cmark::Event;

use super::super::{emphasis, reveal};

/// 一段行内代码在输入片段中的原文字节范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSpan {
    /// 含两端完整反引号串的范围。
    pub source: Range<usize>,
    /// 两端反引号之间的原文；保留空白、换行以及续行的引用或列表前缀。
    pub content: Range<usize>,
}

/// 返回光标所在的行内代码；光标紧接开标记或紧靠闭标记时也属于正文。
///
/// `text` 是当前段落、标题或表格单元格的原文，`caret` 是其中的字节偏移。只接受解析器确认
/// 的代码片段，转义、未闭合反引号、代码块和链接地址中的反引号不会被当作可移除的标记。
/// 返回原文范围而非解析后的代码文字，以免切换格式时规范化空格或换行。
pub fn code_span_at(text: &str, caret: usize) -> Option<CodeSpan> {
    if !text.is_char_boundary(caret) || !text.as_bytes().contains(&b'`') {
        return None;
    }
    let lines = reveal::Lines::strip(text);
    let input = emphasis::Input::new(&lines.plain);
    for (event, range) in input.events() {
        if !matches!(event, Event::Code(_)) {
            continue;
        }
        let bytes = &lines.plain.as_bytes()[range.clone()];
        let width = bytes.iter().take_while(|&&b| b == b'`').count();
        let closing = bytes.iter().rev().take_while(|&&b| b == b'`').count();
        if width == 0 || width != closing || width * 2 > range.len() {
            continue;
        }
        // 按两端实际反引号的位置映射，避免边界落在下一行时把去掉的前缀算入标记。
        let source = lines.to_text(range.start)..lines.to_text(range.end - 1) + 1;
        let content = source.start + width..source.end - width;
        if (content.start..=content.end).contains(&caret) {
            return Some(CodeSpan { source, content });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unwrap(marked: &str) -> Option<String> {
        let caret = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let span = code_span_at(&text, caret)?;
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
    fn every_content_boundary_targets_the_whole_code_span() {
        for text in ["`sadjsaasd  sadas`", "`` 中文 `code`  🙂 ``", "`   `"] {
            let width = text.bytes().take_while(|&b| b == b'`').count();
            let content = width..text.len() - width;
            for caret in (content.start..=content.end).filter(|&at| text.is_char_boundary(at)) {
                assert_eq!(
                    code_span_at(text, caret),
                    Some(CodeSpan {
                        source: 0..text.len(),
                        content: content.clone(),
                    }),
                    "{text:?}, caret {caret}"
                );
            }
            assert_eq!(code_span_at(text, 0), None);
            assert_eq!(code_span_at(text, text.len()), None);
        }
    }

    #[test]
    fn removal_preserves_raw_content_and_container_prefixes() {
        for (marked, expected) in [
            ("前 `sad|jsaasd  sadas` 后", "前 sad|jsaasd  sadas 后"),
            ("`sadjsaasd  |sadas`", "sadjsaasd  |sadas"),
            ("`sadjsaasd  sadas|`", "sadjsaasd  sadas|"),
            ("`` 中文 `字面` | ``", " 中文 `字面` | "),
            ("`甲` `乙| 丙`", "`甲` 乙| 丙"),
            ("> `前行\r\n> 后|行`", "> 前行\r\n> 后|行"),
            ("> `前|行`\r\n> 后行", "> 前|行\r\n> 后行"),
            ("- `前行\n  后|行`", "- 前行\n  后|行"),
            ("- `前|行`\n  后行", "- 前|行\n  后行"),
            ("[链接 `代|码`](target)", "[链接 代|码](target)"),
        ] {
            assert_eq!(unwrap(marked).as_deref(), Some(expected), "{marked:?}");
        }
    }

    #[test]
    fn unrelated_backticks_and_positions_are_not_code_content() {
        for marked in [
            r"\`字|面\`",
            "`未|闭合",
            "`第一段` | `第二段`",
            "`|`code``",
            "``code`|`",
            "```text\n`字|面`\n```",
            "    `字|面`",
            "<pre>\n`字|面`\n</pre>",
            "[链接](https://example.test/`字|面`)",
        ] {
            assert_eq!(unwrap(marked), None, "{marked:?}");
        }
        assert_eq!(code_span_at("`中文`", 2), None);
    }
}
