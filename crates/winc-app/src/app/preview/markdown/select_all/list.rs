//! 把连续同级列表的完整文字选区还原为带记号的原文。

use super::*;
use winc_preview::markdown::enter;

impl MarkdownPreview {
    /// 只匹配同级项的对角。鼠标也可以从上项末尾拖到下项开头，键盘必须选中两端正文。
    pub(super) fn list_selection(
        &self,
        doc: &winc_editor::Document,
        origin: Selection,
        pointer: bool,
    ) -> Option<ScopedSelection> {
        if origin.is_empty() || self.doc != Some(doc.id) || self.checked != Some(doc.revision) {
            return None;
        }
        let parsed = self.parsed.as_ref()?;
        let rope = doc.text().rope()?;
        if origin.to() > rope.len_chars() {
            return None;
        }
        let from = rope.char_to_byte(origin.from());
        let to = rope.char_to_byte(origin.to());
        let first_line = rope.byte_to_line(from);
        let last_line = rope.byte_to_line(to);
        if first_line == last_line {
            return None;
        }
        // 两端分别定位顶层块。每个块里的正文映射都相对于自身的起点。
        let block = |line| parsed.lines.partition_point(|&n| n <= line).checked_sub(1);
        let first_block = block(first_line)?;
        let last_block = block(last_line)?;
        let Range { start, end } =
            parsed.list_selection_body(first_block, last_block, from..to, pointer)?;
        if end > rope.len_bytes() {
            return None;
        }
        // 引用定义等原文可能不生成排版块。只检查相邻块之间的缝隙，不扫描列表正文。
        for pair in parsed.ranges.get(first_block..=last_block)?.windows(2) {
            if pair[0].end < pair[1].start
                && !rope
                    .get_byte_slice(pair[0].end..pair[1].start)?
                    .chars()
                    .all(char::is_whitespace)
            {
                return None;
            }
        }
        // HTML 块也能排成列表。只接受 Markdown 正文，避免扩到同一物理行上的下一块。
        let prose = |pos| {
            let i = parsed
                .leaves
                .partition_point(|leaf| leaf.range.start <= pos);
            parsed
                .leaves
                .get(i.checked_sub(1)?)
                .filter(|leaf| leaf.prose && pos <= leaf.range.end)
        };
        prose(start)?;
        let tail = prose(end)?;
        // 保留选中项的缩进，引用容器的前缀留给外层。行尾补齐隐藏的闭标记，不吃换行。
        let first_line = rope.line_to_byte(rope.byte_to_line(start));
        let prefix: std::borrow::Cow<'_, str> = rope.get_byte_slice(first_line..start)?.into();
        if !enter::has_list_marker(&prefix) {
            return None;
        }
        let (quote, _) = enter::margins(&prefix);
        let source = Selection::new(
            rope.byte_to_char(first_line + quote),
            line_end(rope, rope.byte_to_line(end)).min(rope.byte_to_char(tail.range.end)),
        );
        let visible = Selection::new(rope.byte_to_char(start), rope.byte_to_char(end));
        let selection = if origin.head < origin.anchor {
            Selection::new(source.head, source.anchor)
        } else {
            source
        };
        Some(ScopedSelection {
            doc: doc.id,
            revision: doc.revision,
            selection,
            scope: Scope::List(visible),
            origin,
        })
    }
}
