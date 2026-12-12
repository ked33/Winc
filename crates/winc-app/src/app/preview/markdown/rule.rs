//! 分隔线的回车：保留分隔线并进入下方可见空段，维护 CRLF 和撤销选区。

use super::*;
use std::ops::Range;
use winc_preview::markdown::Block;

impl App {
    /// 当前源码行上的真实分隔线标记，排除换行以及引用、列表等外围标记。
    fn markdown_rule_at(&self, source: usize) -> Option<Range<usize>> {
        if !self.markdown_live() {
            return None;
        }
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        if !doc.edits_text()
            || doc.readonly_reason().is_some()
            || md.doc != Some(doc.id)
            || md.checked != Some(doc.revision)
        {
            return None;
        }
        let rope = doc.text().rope()?;
        let line = rope.byte_to_line(source.min(rope.len_bytes()));
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end(rope, line));
        let parsed = md.parsed.as_ref()?;
        let at = parsed
            .blocks
            .iter()
            .zip(&parsed.ranges)
            .filter(|(_, range)| range.start <= end && start <= range.end)
            .find_map(|(block, range)| rule_source(block, range.start, start..end))?;
        Some(at..end)
    }

    /// 精确选中的分隔线由文档选区推导，不另存会随编辑失效的节点状态。
    pub(crate) fn selected_markdown_rule(&self) -> Option<Range<usize>> {
        let doc = self.editor.active()?;
        if doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let from = rope.char_to_byte(doc.selection.from().min(rope.len_chars()));
        let to = rope.char_to_byte(doc.selection.to().min(rope.len_chars()));
        if rope.byte_to_line(from) != rope.byte_to_line(to) {
            return None;
        }
        let rule = self.markdown_rule_at(from)?;
        (rule == (from..to)).then_some(rule)
    }

    /// 鼠标点击或普通上下键进入分隔线时，选择整个结构节点。
    pub(super) fn select_markdown_rule_at(&mut self, source: usize) -> bool {
        let Some(rule) = self.markdown_rule_at(source) else {
            return false;
        };
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let selected =
            winc_core::Selection::new(rope.byte_to_char(rule.start), rope.byte_to_char(rule.end));
        doc.goal_cell = None;
        doc.record_cursors();
        doc.collapse_selections();
        doc.selection = selected;
        self.preview.markdown.clicked = Some(rule.start);
        self.preview.markdown.live_drag = None;
        self.preview.markdown.selection = None;
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.caret_hidden();
        self.ime.cursor = None;
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 一次删除精确选中的分隔线，保留换行和容器，避免合并相邻段落；撤销恢复原子选区。
    pub(super) fn live_rule_delete(&mut self) -> bool {
        let Some(rule) = self.selected_markdown_rule() else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return false;
        };
        let after = winc_core::Selection::point(rope.byte_to_char(rule.start));
        if self.apply_live_edit(rule, String::new(), after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }

    /// 分隔线后的第一个空行只是排版分隔；一次回车直接进入可编辑的下一段，保留整条分隔线。
    pub(super) fn live_append_after_rule(&mut self) -> bool {
        if !self.markdown_live() || !self.parse_markdown_inline() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let selected_rule = self.selected_markdown_rule();
        if (!doc.selection.is_empty() && selected_rule.is_none())
            || !doc.extra_selections().is_empty()
        {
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
        let head = selected_rule.as_ref().map_or_else(
            || doc.selection.head.min(rope.len_chars()),
            |rule| rope.byte_to_char(rule.end),
        );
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

fn rule_source(block: &Block, base: usize, line: Range<usize>) -> Option<usize> {
    match block {
        Block::Rule(Some(at)) => base.checked_add(*at).filter(|at| line.contains(at)),
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) | Block::Details { blocks, .. } => {
            blocks
                .iter()
                .find_map(|block| rule_source(block, base, line.clone()))
        }
        Block::List(_, items) => items
            .iter()
            .flat_map(|item| &item.blocks)
            .find_map(|block| rule_source(block, base, line.clone())),
        _ => None,
    }
}
