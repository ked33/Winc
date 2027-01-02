//! 将排版选区映射到原文引用与富文本剪贴板。
use winc_core::Selection;

use super::*;

impl App {
    fn markdown_source_layout(&self) -> Option<&laid::Laid> {
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        let layout = md.layout.as_ref()?;
        (doc.preview_kind() == Some(PreviewKind::Markdown)
            && doc.reading.is_none()
            && md.lines.is_none()
            && md.doc == Some(doc.id)
            && md.checked == Some(doc.revision)
            && layout.source == md.parse_serial)
            .then_some(layout)
    }

    /// 复制引用所用的源码选区。只读预览中的选区独立于文档，未选中文字时取右键
    /// 点中的原文字节位置或预览中的光标。
    pub(in crate::app) fn markdown_reference_selection(
        &self,
        clicked: Option<usize>,
    ) -> Option<Selection> {
        let doc = self.editor.active()?;
        let layout = self.markdown_source_layout()?;
        if self.markdown_live() {
            return Some(doc.selection);
        }
        let rope = doc.text().rope()?;
        let pos = |at| rope.try_byte_to_char(at).ok();
        if let Some(range) = self.markdown_selected_range() {
            // 取最后一个选中的字，避免将下一行的缩进、列表标记或代码围栏算入引用。
            let start = pos(layout.source_at_offset(range.start)?)?;
            let last = pos(layout.source_at_offset(range.end - 1)?)?;
            return (start <= last)
                .then(|| Selection::new(start, (last + 1).min(rope.len_chars())));
        }
        let at = clicked.or_else(|| layout.source_at_offset(self.preview.markdown.selection?.0))?;
        Some(Selection::point(pos(at)?))
    }

    pub(in crate::app) fn markdown_selected_range(&self) -> Option<std::ops::Range<usize>> {
        let (a, b) = self.preview.markdown.selection?;
        let range = a.min(b)..a.max(b);
        (!range.is_empty() && range.end <= self.preview.markdown.layout.as_ref()?.chars())
            .then_some(range)
    }

    pub(crate) fn markdown_selected_html(&self) -> Option<String> {
        let range = self.markdown_selected_range()?;
        let layout = self.preview.markdown.layout.as_ref()?;
        let parsed = self.preview.markdown.parsed.as_ref()?;
        if layout.blocks.len() != parsed.blocks.len() {
            return None;
        }
        let first = layout.block_at_offset(range.start)?;
        let last = layout.block_at_offset(range.end - 1)?;
        if first == last {
            let block_start = layout.starts[first];
            return winc_preview::markdown::to_html::block_selection_to_html(
                &parsed.blocks[first],
                range.start - block_start,
                range.end - block_start,
            );
        }
        let mut selected = Vec::with_capacity(last - first + 1);
        let first_start = layout.starts[first];
        let first_chars = layout.blocks[first].block.chars;
        if let Some(block) = winc_preview::markdown::to_html::slice_block(
            &parsed.blocks[first],
            range.start - first_start,
            first_chars,
        ) {
            selected.push(block);
        }
        for i in (first + 1)..last {
            if layout.blocks[i].block.chars > 0
                || matches!(parsed.blocks[i], winc_preview::markdown::Block::Rule(_))
            {
                selected.push(parsed.blocks[i].clone());
            }
        }
        let last_start = layout.starts[last];
        if let Some(block) = winc_preview::markdown::to_html::slice_block(
            &parsed.blocks[last],
            0,
            range.end - last_start,
        ) {
            selected.push(block);
        }
        winc_preview::markdown::to_html::blocks_to_rich_html(&selected)
    }
}

impl laid::Laid {
    /// 预览中第 `offset` 个字符所在的顶层块。
    fn block_at_offset(&self, offset: usize) -> Option<usize> {
        self.starts
            .partition_point(|&start| start <= offset)
            .checked_sub(1)
    }

    /// 由预览字符偏移查原文字节位置。段末的换行没有独立的排版项，取前一段末尾。
    fn source_at_offset(&self, offset: usize) -> Option<usize> {
        let block = self.block_at_offset(offset)?;
        if self
            .toc
            .binary_search_by_key(&block, |toc| toc.block)
            .is_ok()
        {
            return None;
        }
        let base = self.ranges.get(block)?.start;
        let mut boundary = None;
        for (_, start, _, _, _, span, _, text) in self.spans(block..block + 1) {
            let Some(at) = offset.checked_sub(start) else {
                continue;
            };
            if at < span.advances.len() {
                return Some(base + span.source_of(text, at)?);
            }
            if at == span.advances.len() {
                boundary = span.source_of(text, at).map(|byte| base + byte);
            }
        }
        boundary
    }
}
