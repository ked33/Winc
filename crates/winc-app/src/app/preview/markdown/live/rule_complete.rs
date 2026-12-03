//! 独立段落输入第三个连字符时，完成分隔线并进入下方空段落。

use super::*;

impl App {
    pub(in crate::app) fn live_complete_rule(&mut self, input: &str) -> bool {
        if input != "-" || !self.markdown_live() || !self.preedit_at(Focus::Editor).is_empty() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        // 普通键入只检查当前行；只有精确命中 --| 才查询结构。
        if head != rope.line_to_char(line) + 2
            || super::super::writing::line_text(rope, line) != "--"
        {
            return false;
        }
        if !self.parse_markdown_inline() {
            return false;
        }
        let Some(live) = self.live_leaf().filter(|leaf| leaf.prose) else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let (Some(rope), Some(parsed)) = (doc.text().rope(), &self.preview.markdown.parsed) else {
            return false;
        };
        let start = rope.line_to_byte(line);
        // Setext 标题下划线、代码、列表和引用中的连字符不按独立分隔线补全。
        if !matches!(
            parsed.blocks.get(live.block),
            Some(markdown::Block::Paragraph(_))
        ) || parsed.ranges[live.block].start != start
        {
            return false;
        }
        let end = start + 2;
        let reuse = end < rope.len_bytes()
            && line + 1 < rope.len_lines()
            && super::super::writing::line_text(rope, line + 1)
                .trim()
                .is_empty();
        let ending = doc.line_ending.as_str();
        let inserted = format!("-{}", ending.repeat(if reuse { 1 } else { 2 }));
        let after = winc_core::Selection::point(head + 1 + ending.chars().count() * 2);
        if self.apply_live_edit(end..end, inserted, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}
