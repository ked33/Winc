//! 可编辑预览里先全选当前代码块的内容，选中整块后再全选文档。

use std::ops::Range;

use super::*;
use winc_core::Selection;
use winc_preview::markdown::Block;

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
    /// 当前选区的两端都须位于同一代码叶子；跨块选择和多光标仍按文档全选处理。
    fn live_code_at_selection(&self) -> Option<(&str, Selection)> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let parsed = self.preview.markdown.parsed.as_ref()?;
        let byte = |pos: usize| rope.char_to_byte(pos.min(rope.len_chars()));
        let caret = byte(doc.selection.head);
        let i = parsed
            .leaves
            .partition_point(|leaf| leaf.range.start <= caret)
            .checked_sub(1)?;
        let leaf = &parsed.leaves[i];
        if !leaf.code
            || byte(doc.selection.from()) < leaf.range.start
            || byte(doc.selection.to()) > leaf.range.end
            || (caret == leaf.range.end && caret > 0 && rope.byte(caret - 1) == b'\n')
        {
            return None;
        }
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

    pub(in crate::app) fn live_select_code(&mut self) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.extra_selections().is_empty()
            || (doc.selection.from() == 0 && doc.selection.to() >= doc.text().end_pos())
        {
            return false;
        }
        let current = (doc.id, doc.revision, doc.selection);
        if !self.refresh_live_parse(true) {
            return false;
        }
        let Some((_, code)) = self.live_code_at_selection() else {
            return false;
        };
        let key = (current.0, current.1, code);
        if current.2.range() == code.range()
            && (!code.is_empty() || self.preview.markdown.code_selection == Some(key))
        {
            return false;
        }
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.select(code.anchor, code.head);
        self.preview.markdown.code_selection = Some(key);
        true
    }

    /// 整块全选的复制与代码框的复制按钮一样使用代码文字，剔除续行的引用标记和列表缩进。
    pub(in crate::app) fn live_selected_code(&self) -> Option<&str> {
        let key = self.preview.markdown.code_selection?;
        let doc = self.editor.active()?;
        if key != (doc.id, doc.revision, doc.selection)
            || doc.has_cursors()
            || !self.markdown_live()
        {
            return None;
        }
        if doc.selection.is_empty() {
            return Some("");
        }
        self.live_code_at_selection().map(|(text, _)| text)
    }
}
