//! 可编辑预览中的分级全选：代码正文，或表格单元格与整张表格，最后是文档。

use std::ops::Range;

use super::line_end;
use super::*;
use winc_core::Selection;
use winc_preview::markdown::{Block, LeafRange, Markdown};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Code,
    Cell,
    Table,
    Document,
}

/// 分级全选的选区与发起全选前的真实光标。
#[derive(Clone, Copy)]
pub(in crate::app) struct ScopedSelection {
    doc: DocumentId,
    revision: u64,
    selection: Selection,
    scope: Scope,
    caret: usize,
}

/// 两端都在同一叶子内，且光标没有停在该块之后的下一行。
fn selection_leaf<'a>(
    parsed: &'a Markdown,
    rope: &ropey::Rope,
    selection: Selection,
) -> Option<(&'a LeafRange, Range<usize>)> {
    let byte = |pos: usize| rope.char_to_byte(pos.min(rope.len_chars()));
    let source = byte(selection.from())..byte(selection.to());
    let i = parsed
        .leaves
        .partition_point(|leaf| leaf.range.start <= source.start)
        .checked_sub(1)?;
    let leaf = &parsed.leaves[i];
    let head = if selection.head == selection.from() {
        source.start
    } else {
        source.end
    };
    let after_newline =
        head == leaf.range.end && head > 0 && matches!(rope.byte(head - 1), b'\r' | b'\n');
    (source.end <= leaf.range.end && !after_newline).then_some((leaf, source))
}

/// 在顶层块内按真实代码的来源锚点找对应的子块，容器可以是嵌套的列表、引用或脚注。
fn code_in<'a>(block: &'a Block, leaf: &Range<usize>) -> Option<(&'a str, Range<usize>)> {
    match block {
        Block::Code { text, map, .. } => {
            let start = map.source(0)?;
            if !(leaf.contains(&start) || text.is_empty() && start == leaf.end) {
                return None;
            }
            // 最后一个代码字节之后的位置；不包含围栏前的换行（CRLF 的两个字节均保留）。
            let end = match text.len().checked_sub(1) {
                Some(last) => map.source(last)? + 1,
                None => start,
            };
            Some((text, start..end))
        }
        Block::List(_, items) => items
            .iter()
            .flat_map(|item| &item.blocks)
            .find_map(|b| code_in(b, leaf)),
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) | Block::Details { blocks, .. } => {
            blocks.iter().find_map(|b| code_in(b, leaf))
        }
        _ => None,
    }
}

impl App {
    pub(super) fn live_code_in(&self, leaf: &LeafRange) -> Option<(&str, Selection)> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let parsed = self.preview.markdown.parsed.as_ref()?;
        let block = parsed
            .ranges
            .iter()
            .rposition(|range| range.contains(&leaf.range.start))?;
        let base = parsed.ranges[block].start;
        let (text, range) = code_in(
            &parsed.blocks[block],
            &(leaf.range.start - base..leaf.range.end - base),
        )?;
        let end = base + range.end;
        if end > rope.len_bytes() || range.start > range.end {
            return None;
        }
        let mut start = base + range.start;
        if text.starts_with('\n') && start > 0 && rope.byte(start - 1) == b'\r' {
            start -= 1;
        }
        let selection = Selection::new(rope.byte_to_char(start), rope.byte_to_char(end));
        Some((text, selection))
    }

    fn live_select_target(&self) -> Option<(Selection, Scope)> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let parsed = self.preview.markdown.parsed.as_ref()?;
        let (leaf, source) = selection_leaf(parsed, rope, doc.selection)?;
        let previous = self.live_scoped_selection().map(|s| s.scope);
        let already_selected = |region: Selection, scope| {
            doc.selection.range() == region.range()
                && (!region.is_empty() || previous == Some(scope))
        };
        if leaf.code {
            let (_, code) = self.live_code_in(leaf)?;
            return (!already_selected(code, Scope::Code)).then_some((code, Scope::Code));
        }
        if !leaf.table {
            return None;
        }
        let select = |range: Range<usize>| {
            Selection::new(rope.byte_to_char(range.start), rope.byte_to_char(range.end))
        };
        // 选中表头、分隔行和表身，停在末行换行符之前，避免把下一块带入选区。
        let last = rope.byte_to_line(leaf.range.end.saturating_sub(1));
        let end = leaf.range.end.min(rope.char_to_byte(line_end(rope, last)));
        let table = select(leaf.range.start..end);
        if already_selected(table, Scope::Table) {
            return None;
        }
        if let Some(cell) = self.live_table_cell_at(leaf.range.start, source.start)
            && source.end <= cell.segment.end
        {
            let content = select(cell.content);
            if !already_selected(content, Scope::Cell) {
                return Some((content, Scope::Cell));
            }
        }
        Some((table, Scope::Table))
    }

    pub(in crate::app) fn live_select_scope(&mut self) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if doc.has_cursors() {
            return false;
        }
        let (id, revision) = (doc.id, doc.revision);
        let previous = self.live_scoped_selection();
        let caret = previous.map_or(doc.selection.head, |s| s.caret);
        let (selection, scope) = match previous.map(|s| s.scope) {
            Some(Scope::Document) => return true,
            Some(Scope::Table) => (Selection::new(0, doc.text().end_pos()), Scope::Document),
            _ => {
                if self.live_document_selected() || !self.refresh_live_parse(true) {
                    return false;
                }
                let Some(target) = self.live_select_target() else {
                    return false;
                };
                target
            }
        };
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        if scope == Scope::Code {
            self.select(selection.anchor, selection.head);
        } else if let Some(doc) = self.editor.active_mut() {
            doc.selection = selection;
            doc.goal_cell = None;
            self.reset_blink();
            self.request_redraw();
        }
        self.preview.markdown.scoped_selection = Some(ScopedSelection {
            doc: id,
            revision,
            selection,
            scope,
            caret,
        });
        true
    }

    fn live_scoped_selection(&self) -> Option<ScopedSelection> {
        let selected = self.preview.markdown.scoped_selection?;
        let doc = self.editor.active()?;
        ((selected.doc, selected.revision, selected.selection)
            == (doc.id, doc.revision, doc.selection)
            && !doc.has_cursors()
            && self.markdown_live())
        .then_some(selected)
    }

    fn live_document_selected(&self) -> bool {
        self.markdown_live()
            && self.editor.active().is_some_and(|doc| {
                !doc.selection.is_empty()
                    && doc.selection.from() == 0
                    && doc.selection.to() >= doc.text().end_pos()
            })
    }

    /// 表格和文档全选的端点只定义范围，不跟随它滚动页面或表格。
    pub(crate) fn live_selection_keeps_scroll(&self) -> bool {
        self.live_scoped_selection()
            .is_some_and(|s| s.scope != Scope::Code)
            || self.live_document_selected()
    }

    /// 整表或整篇全选的终点可能落在表格末尾的 `|` 后面。此时终点用于选区，不进入源码编辑。
    pub(crate) fn live_table_selection_keeps_layout(&self) -> bool {
        self.live_scoped_selection()
            .is_some_and(|s| s.scope == Scope::Table)
            || self.live_document_selected()
    }

    /// Esc 退出表格的分级全选，回到开始全选前的光标。
    pub(in crate::app) fn live_cancel_table_selection(&mut self) -> bool {
        let Some(selected) = self
            .live_scoped_selection()
            .filter(|s| s.scope != Scope::Code)
        else {
            return false;
        };
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let caret = selected.caret.min(rope.len_chars());
        let source = rope.char_to_byte(caret);
        doc.selection = Selection::point(caret);
        doc.goal_cell = None;
        self.preview.markdown.followed = Some((selected.doc, source, selected.revision));
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 左右方向键收起整表选区时，将光标放在边缘单元格中。
    pub(super) fn live_collapse_table_selection(&mut self, right: bool) -> bool {
        let caret = (|| {
            let selected = self
                .live_scoped_selection()
                .filter(|s| s.scope == Scope::Table)?;
            let doc = self.editor.active()?;
            let rope = doc.text().rope()?;
            let parsed = self.preview.markdown.parsed.as_ref()?;
            let (leaf, source) = selection_leaf(parsed, rope, selected.selection)?;
            let first = rope.byte_to_line(leaf.range.start);
            let last = rope.byte_to_line(source.end);
            // 表格没有正文行时，尾端仍在表头的最后一格。
            let line = if right && last > first + 1 {
                last
            } else {
                first
            };
            let start = rope.line_to_byte(line).max(leaf.range.start);
            let end = rope.char_to_byte(line_end(rope, line));
            let physical = rope.byte_slice(start..end).to_string();
            let row = if line == first {
                &physical
            } else {
                winc_preview::markdown::cells::unquote(&physical)
            };
            let cells = winc_preview::markdown::cells::cells(row);
            let offset = if right {
                cells.last()?.content.end
            } else {
                cells.first()?.content.start
            };
            Some(rope.byte_to_char(end - row.len() + offset))
        })();
        let Some(caret) = caret else {
            return false;
        };
        self.start_live_editing();
        self.select(caret, caret);
        true
    }

    /// 空单元格全选后复制或剪切不应落回普通的整行操作。
    pub(in crate::app) fn live_empty_cell_selected(&self) -> bool {
        self.live_scoped_selection()
            .is_some_and(|s| s.scope == Scope::Cell)
            && self.editor.active().is_some_and(|d| d.selection.is_empty())
    }

    /// 整块全选的复制与代码框的复制按钮一样使用代码文字，剔除续行的引用标记和列表缩进。
    pub(in crate::app) fn live_selected_code(&self) -> Option<&str> {
        if self
            .live_scoped_selection()
            .is_none_or(|s| s.scope != Scope::Code)
        {
            return None;
        }
        let doc = self.editor.active()?;
        if doc.selection.is_empty() {
            return Some("");
        }
        let parsed = self.preview.markdown.parsed.as_ref()?;
        let (leaf, _) = selection_leaf(parsed, doc.text().rope()?, doc.selection)?;
        self.live_code_in(leaf).map(|(text, _)| text)
    }
}
