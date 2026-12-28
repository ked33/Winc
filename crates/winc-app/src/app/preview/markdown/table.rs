//! 可编辑预览中光标在表格内时的组合键：单元格内换行、离开表格另起一段。

use winc_preview::markdown::cells;

use super::*;

impl App {
    /// 增删行列由可配置的表格命令处理，避免解绑后仍被旧的固定组合键触发。
    /// ⇧↩ 在单元格内换行，⌥↩ 在表格之后另起一段。
    pub(super) fn live_table_key(&mut self, key: &Key, cmd: bool) -> bool {
        if cmd || *key != Key::Named(NamedKey::Enter) {
            return false;
        }
        let Some(live) = self.live_leaf().filter(|l| l.table) else {
            return false;
        };
        let modifiers = self.pointer.modifiers;
        match (modifiers.shift_key(), modifiers.alt_key()) {
            (true, false) => self.live_break_cell(live.at, live.leaf.start),
            (false, true) => self.live_leave_table(live.leaf),
            _ => false,
        }
    }

    /// 在从 `table` 开始的表格的单元格中 `caret` 处（均为字节偏移）插入 `<br>`。光标在同一行的
    /// 单元格之外或表头下面那一行时不作修改，在表格之后的空行上时返回 `false`。
    fn live_break_cell(&mut self, caret: usize, table: usize) -> bool {
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        let line = rope.byte_to_line(caret);
        let at = caret - rope.line_to_byte(line);
        let text = rope.line(line).to_string();
        if cells::is_blank(&text) {
            return false;
        }
        let inside = |cell: &cells::Cell| (cell.segment.start..=cell.segment.end).contains(&at);
        let delimiter = line == rope.byte_to_line(table) + 1;
        if !delimiter && cells::cells(&text).iter().any(inside) {
            self.run(winc_editor::Command::Insert("<br>".to_owned()));
        }
        true
    }

    /// 在占据 `leaf`（字节范围）的表格之后另起一段，光标移到新的一段。
    fn live_leave_table(&mut self, leaf: std::ops::Range<usize>) -> bool {
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let table = rope.byte_slice(leaf.start..leaf.end.min(rope.len_bytes()));
        let end = rope.byte_to_char(leaf.start + table.to_string().trim_end().len());
        doc.collapse_selections();
        doc.selection = winc_core::Selection::point(end);
        self.live_insert_paragraph_break();
        self.ensure_caret_visible();
        true
    }
}
