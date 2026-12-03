//! 光标在行内代码正文中时，取消完整代码片段的反引号，而不是只处理当前词。

use winc_preview::markdown::format::{self, CodeSpan};

use super::*;

impl App {
    /// 只解析当前段落或单元格的最新原文，菜单状态与实际修改共用相同的范围。
    pub(in crate::app) fn live_code_span_at_caret(&self) -> Option<CodeSpan> {
        if !self.markdown_live() {
            return None;
        }
        let doc = self.editor.active()?;
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let live = self.live_leaf()?;
        let scope = if live.prose {
            live.leaf
        } else if live.table {
            self.live_inline_edit_bounds(caret)?
        } else {
            return None;
        };
        if !(scope.start..=scope.end).contains(&caret) {
            return None;
        }
        let slice = rope.byte_slice(scope.clone());
        let owned;
        let text = if let Some(text) = slice.as_str() {
            text
        } else {
            owned = slice.to_string();
            &owned
        };
        let span = format::code_span_at(text, caret - scope.start)?;
        Some(CodeSpan {
            source: scope.start + span.source.start..scope.start + span.source.end,
            content: scope.start + span.content.start..scope.start + span.content.end,
        })
    }

    /// 一次事务移除两端标记，保留原始空白、换行和正文中的光标位置。
    pub(super) fn live_unwrap_code(&mut self) -> bool {
        let Some(span) = self.live_code_span_at_caret() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let content = rope.byte_slice(span.content.clone()).to_string();
        // 开标记全是 ASCII 反引号，字节长度就是移除的字符数。
        let after = winc_core::Selection::point(
            doc.selection.head.min(rope.len_chars()) - (span.content.start - span.source.start),
        );
        if self.apply_live_edit(span.source, content, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}
