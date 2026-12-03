//! 代码块格式切换：只移除已闭合的代码围栏，保留正文和容器。

use std::ops::Range;

use super::*;

pub(in crate::app) struct FencedCode {
    source: Range<usize>,
    content: Range<usize>,
    prefix: String,
    strip: usize,
}

impl App {
    /// 仅使用当前版本的代码叶子定位，避免把公式、缩进代码或正文里的反引号当作围栏。
    pub(in crate::app) fn live_fenced_code_at_caret(&self) -> Option<FencedCode> {
        if !self.markdown_live() {
            return None;
        }
        let doc = self.editor.active()?;
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id) || md.checked != Some(doc.revision) {
            return None;
        }
        let rope = doc.text().rope()?;
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let leaves = &md.parsed.as_ref()?.leaves;
        let i = leaves.partition_point(|leaf| leaf.range.start <= caret);
        let leaf = leaves.get(i.checked_sub(1)?)?;
        if !leaf.code || caret > leaf.range.end || leaf.range.is_empty() {
            return None;
        }
        let first = rope.byte_to_line(leaf.range.start);
        let last = rope.byte_to_line(leaf.range.end - 1);
        if first == last || rope.byte_to_line(caret) > last {
            return None;
        }
        let (_, code) = self.live_code_in(leaf)?;
        // 看似闭围栏的一行仍在代码正文中，说明它的缩进、容器前缀或宽度无效。
        if code.to() > rope.line_to_char(last) {
            return None;
        }
        let start = rope.line_to_byte(first);
        let open = super::super::writing::line_text(rope, first);
        let at = leaf.range.start - start;
        let opening = open.get(at..)?.trim_start_matches([' ', '\t']);
        let mark = *opening.as_bytes().first()?;
        if !matches!(mark, b'`' | b'~') {
            return None;
        }
        let width = opening.bytes().take_while(|&b| b == mark).count();
        if width < 3 {
            return None;
        }
        let close = super::super::writing::line_text(rope, last);
        let closing = close
            .trim_start_matches([' ', '\t', '>'])
            .trim_end_matches([' ', '\t']);
        if closing.len() < width || !closing.bytes().all(|b| b == mark) {
            return None;
        }
        let content_start = rope.line_to_byte(first + 1);
        let content_end = if last > first + 1 {
            rope.char_to_byte(line_end(rope, last - 1))
        } else {
            content_start
        };
        let content = content_start..content_end;
        if !content.is_empty() && !(content.start..=content.end).contains(&caret) {
            return None;
        }
        let opening_prefix = &open[..open.len() - opening.len()];
        // 围栏就在列表记号之后时，把列表记号移到第一行正文；其他容器的正文已有自身前缀。
        let list = opening_prefix
            .chars()
            .any(|c| !matches!(c, ' ' | '\t' | '>'));
        let prefix = if list || content.is_empty() {
            opening_prefix.to_owned()
        } else {
            String::new()
        };
        let strip = if list && !content.is_empty() {
            // 正文映射已扣除容器缩进；闭围栏允许额外缩进，不能用它推导正文前缀。
            let body = rope.char_to_byte(code.from());
            if (content.start..=rope.char_to_byte(line_end(rope, first + 1))).contains(&body) {
                body - content.start
            } else {
                0
            }
        } else {
            0
        };
        Some(FencedCode {
            source: start..rope.char_to_byte(line_end(rope, last)),
            content,
            prefix,
            strip,
        })
    }

    pub(in crate::app) fn live_unwrap_fenced_code(&mut self) -> bool {
        self.parse_markdown_inline();
        let Some(fenced) = self.live_fenced_code_at_caret() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let body_start = fenced.content.start + fenced.strip;
        let mut text = fenced.prefix;
        let prefix_chars = text.chars().count();
        text.push_str(&rope.byte_slice(body_start..fenced.content.end).to_string());
        let head = doc.selection.head.clamp(
            rope.byte_to_char(body_start),
            rope.byte_to_char(fenced.content.end),
        );
        let after = winc_core::Selection::point(
            rope.byte_to_char(fenced.source.start) + prefix_chars + head
                - rope.byte_to_char(body_start),
        );
        if self.apply_live_edit(fenced.source, text, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}
