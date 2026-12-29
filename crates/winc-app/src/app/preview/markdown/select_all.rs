//! 可编辑预览中的分级全选、整表和列表扩选。

use std::ops::Range;

use super::line_end;
use super::*;
use winc_core::Selection;
use winc_preview::markdown::{Block, LeafRange, Markdown, cells};

mod list;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Code,
    Cell,
    Table,
    /// 完整选中的列表项，记录首尾正文边界以便收起选区和保持排版。
    List(Selection),
    Document,
}

/// 分级全选或结构扩选的选区与发起位置。
#[derive(Clone, Copy)]
pub(in crate::app) struct ScopedSelection {
    doc: DocumentId,
    revision: u64,
    selection: Selection,
    scope: Scope,
    /// 分级全选前的点光标，或结构扩选前实际命中的两个文字位置。
    origin: Selection,
}

impl ScopedSelection {
    fn matches(self, doc: &winc_editor::Document) -> bool {
        (self.doc, self.revision, self.selection) == (doc.id, doc.revision, doc.selection)
            && !doc.has_cursors()
    }
}

/// 在首格或末格按下时记住另一格的范围，拖动期间无需反复切分表格行。
#[derive(Clone, Copy)]
pub(super) struct TableDrag {
    opposite: Selection,
    whole: ScopedSelection,
}

impl MarkdownPreview {
    /// 切换模式时只沿用同一文档、同一版本、同一方向的列表选区。
    /// 反对角拖选与正对角的原文范围相同，不能只凭原文重建再次按 ⇧ 时的锚点。
    pub(super) fn list_scope_for(&self, doc: &winc_editor::Document) -> Option<ScopedSelection> {
        self.scoped_selection
            .filter(|s| matches!(s.scope, Scope::List(_)) && s.matches(doc))
    }

    /// 点击、拖动和键盘扩选共用原始文字位置。离开对角时恢复普通文字选区。
    pub(super) fn extend_selection(
        &mut self,
        doc: &mut winc_editor::Document,
        table: Option<TableDrag>,
        origin: Selection,
        pointer: bool,
    ) -> bool {
        self.scoped_selection = None;
        let selected = if let Some(TableDrag { opposite, whole }) = table {
            if (doc.id, doc.revision) != (whole.doc, whole.revision)
                || !(opposite.from()..=opposite.to()).contains(&origin.head)
            {
                return false;
            }
            ScopedSelection { origin, ..whole }
        } else if let Some(list) = self.list_selection(doc, origin, pointer) {
            list
        } else {
            return false;
        };
        doc.selection = selected.selection;
        self.scoped_selection = Some(selected);
        self.line_end = None;
        true
    }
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

/// 拖选和分级全选共用原文范围，包含分隔行，停在末行换行符之前。
fn table_selection(rope: &ropey::Rope, leaf: &LeafRange) -> Selection {
    let last = rope.byte_to_line(leaf.range.end.saturating_sub(1));
    let end = leaf.range.end.min(rope.char_to_byte(line_end(rope, last)));
    Selection::new(rope.byte_to_char(leaf.range.start), rope.byte_to_char(end))
}

/// 首尾可编辑单元格的内容范围（字符偏移）。只有表头时，末格也在表头。
/// 鼠标按在中间行时不切分首尾两行。
fn table_edges(
    rope: &ropey::Rope,
    table: Selection,
    extending: Option<Selection>,
) -> Option<(Selection, Selection)> {
    let first = rope.char_to_line(table.from());
    let last = rope.char_to_line(table.to());
    if last <= first {
        return None;
    }
    let tail = if last == first + 1 { first } else { last };
    if let Some(range) = extending {
        let line = rope.char_to_line(range.anchor);
        if line != first && line != tail {
            return None;
        }
        // 键盘逐字扩选经过中间行时，不解析首尾两行。
        if !range.is_empty()
            && (rope.char_to_line(range.from()) != first || rope.char_to_line(range.to()) != tail)
        {
            return None;
        }
        // YAML 元数据也可能渲染成表格，但源码中没有 GFM 分隔行。
        let delimiter: std::borrow::Cow<'_, str> = rope.line(first + 1).into();
        if !cells::is_delimiter(cells::unquote(&delimiter)) {
            return None;
        }
    }
    let row = |line| {
        let start = rope.line_to_byte(line).max(rope.char_to_byte(table.from()));
        let end = rope.char_to_byte(line_end(rope, line));
        let physical: std::borrow::Cow<'_, str> = rope.byte_slice(start..end).into();
        let text = if line == first {
            physical.as_ref()
        } else {
            cells::unquote(&physical)
        };
        (end - text.len(), cells::cells(text))
    };
    let content = |base: usize, cell: &cells::Cell| {
        Selection::new(
            rope.byte_to_char(base + cell.content.start),
            rope.byte_to_char(base + cell.content.end),
        )
    };
    let (base, header) = row(first);
    let left = content(base, header.first()?);
    let right = if tail == first {
        content(base, header.last()?)
    } else {
        // 正文超出表头列数的部分在预览中不可见。
        let (base, body) = row(tail);
        content(base, body.iter().take(header.len()).next_back()?)
    };
    Some((left, right))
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
        let table = table_selection(rope, leaf);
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

    /// 鼠标按下时只知道起点。键盘逐字扩选时，两端必须已覆盖首尾单元格的全部内容。
    pub(super) fn live_table_extension(&self, range: Selection) -> Option<TableDrag> {
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id) || md.checked != Some(doc.revision) {
            return None;
        }
        let rope = doc.text().rope()?;
        if range.to() > rope.len_chars() {
            return None;
        }
        let anchor = range.anchor;
        let (leaf, _) = selection_leaf(md.parsed.as_ref()?, rope, range)?;
        if !leaf.table {
            return None;
        }
        let table = table_selection(rope, leaf);
        let (first, last) = table_edges(rope, table, Some(range))?;
        if first == last {
            return None;
        }
        let (opposite, selection) = if (first.from()..=first.to()).contains(&anchor) {
            (last, table)
        } else if (last.from()..=last.to()).contains(&anchor) {
            (first, Selection::new(table.head, table.anchor))
        } else {
            return None;
        };
        // 首尾的加粗、行内代码等标记可能不可见。只在选到对角格后才查询排版。
        let at_edge = |pos, edge, forward| pos == edge || pos == self.live_visible(edge, forward);
        if !range.is_empty()
            && (!(opposite.from()..=opposite.to()).contains(&range.head)
                || !at_edge(range.from(), first.from(), true)
                || !at_edge(range.to(), last.to(), false))
        {
            return None;
        }
        Some(TableDrag {
            opposite,
            whole: ScopedSelection {
                doc: doc.id,
                revision: doc.revision,
                selection,
                scope: Scope::Table,
                origin: Selection::point(anchor),
            },
        })
    }

    /// 再次按住 ⇧ 调整选区时，从上次的文字位置继续，不把隐藏的标记当作光标。
    pub(super) fn resume_live_extension(&mut self) {
        if let Some(selected) = self.live_scoped_selection()
            && matches!(selected.scope, Scope::Table | Scope::List(_))
            && !selected.origin.is_empty()
            && let Some(doc) = self.editor.active_mut()
        {
            doc.selection = selected.origin;
            self.preview.markdown.scoped_selection = None;
        }
    }

    pub(super) fn finish_live_extension(&mut self) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let selection = doc.selection;
        if selection.is_empty() || doc.has_cursors() {
            return;
        }
        let table = self.live_table_extension(selection);
        if let Some(doc) = self.editor.active_mut() {
            let md = &mut self.preview.markdown;
            if md.extend_selection(doc, table, selection, false) {
                self.request_redraw();
            }
        }
    }

    /// 反向扩选的真实终点在列表标记前。排版仍以可见正文为准，避免把记号展开成原文。
    pub(super) fn live_list_layout_head(&self) -> Option<usize> {
        let selected = self.live_scoped_selection()?;
        let Scope::List(visible) = selected.scope else {
            return None;
        };
        Some(if selected.selection.head < selected.selection.anchor {
            visible.from()
        } else {
            visible.to()
        })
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
        let caret = previous.map_or(doc.selection.head, |s| s.origin.anchor);
        let (selection, scope) = match previous.map(|s| s.scope) {
            Some(Scope::Document) => return true,
            Some(Scope::Table | Scope::List(_)) => {
                (Selection::new(0, doc.text().end_pos()), Scope::Document)
            }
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
            origin: Selection::point(caret),
        });
        true
    }

    fn live_scoped_selection(&self) -> Option<ScopedSelection> {
        let selected = self.preview.markdown.scoped_selection?;
        let doc = self.editor.active()?;
        (selected.matches(doc) && self.markdown_live()).then_some(selected)
    }

    fn live_document_selected(&self) -> bool {
        self.markdown_live()
            && self.editor.active().is_some_and(|doc| {
                !doc.selection.is_empty()
                    && doc.selection.from() == 0
                    && doc.selection.to() >= doc.text().end_pos()
            })
    }

    /// 结构选区和文档全选的端点只定义范围，不跟随它滚动页面或表格。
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

    /// Esc 退出结构扩选或分级全选，回到开始全选前的光标。
    pub(in crate::app) fn live_cancel_scoped_selection(&mut self) -> bool {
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
        let caret = selected.origin.anchor.min(rope.len_chars());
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

    /// 左右方向键收起结构选区时，将光标放在可见正文的边界。
    pub(super) fn live_collapse_scoped_selection(&mut self, right: bool) -> bool {
        let caret = (|| {
            let selected = self.live_scoped_selection()?;
            match selected.scope {
                Scope::List(visible) => {
                    return Some(if right { visible.to() } else { visible.from() });
                }
                Scope::Table => {}
                _ => return None,
            }
            let doc = self.editor.active()?;
            let rope = doc.text().rope()?;
            let (first, last) = table_edges(rope, selected.selection, None)?;
            Some(if right { last.to() } else { first.from() })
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
