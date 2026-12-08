//! 分隔线的回车：保留分隔线并进入下方可见空段，维护 CRLF 和撤销选区。

use super::*;

impl App {
    /// 分隔线后的第一个空行只是排版分隔；一次回车直接进入可编辑的下一段，保留整条分隔线。
    pub(super) fn live_append_after_rule(&mut self) -> bool {
        if !self.markdown_live() || !self.parse_markdown_inline() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let md = &self.preview.markdown;
        // 按解析类型判定，Setext 标题下划线和围栏代码内的 --- 不能当成分隔线。
        if md.checked != Some(doc.revision) {
            return false;
        }
        let Some(live) = self.live_leaf().filter(|live| !live.prose && !live.table) else {
            return false;
        };
        let (Some(rope), Some(parsed)) = (doc.text().rope(), md.parsed.as_ref()) else {
            return false;
        };
        // 嵌套引用和列表继续使用各自的回车规则；这里只处理独立的顶层分隔线。
        let Some(winc_preview::markdown::Block::Rule(Some(at))) = parsed.blocks.get(live.block)
        else {
            return false;
        };
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        let line_end = line_end(rope, line);
        // 行内按回车仍拆开原文；只有行尾才保留完整分隔线并进入下一段。
        if head != line_end {
            return false;
        }
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end);
        let at = parsed.ranges[live.block].start + at;
        if !(start..end).contains(&at) {
            return false;
        }
        // 下方已有空行时复用行尾的完整换行；后面紧跟正文则留出独立空段，不移入后文。
        let reuse = end < rope.len_bytes()
            && line + 1 < rope.len_lines()
            && crate::app::preview::line_text(rope, line + 1)
                .trim()
                .is_empty();
        let ending = doc.line_ending.as_str();
        let inserted = ending.repeat(if reuse { 1 } else { 2 });
        let after =
            winc_core::Selection::point(rope.byte_to_char(end) + ending.chars().count() * 2);
        if self.apply_live_edit(end..end, inserted, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}
