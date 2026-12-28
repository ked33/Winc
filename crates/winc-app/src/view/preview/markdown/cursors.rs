//! 预览副光标只查询本帧可见的文字，不为每个光标重新遍历所有排版块。

use super::*;
use winc_core::Selection;

pub(super) struct Extras<'a> {
    rope: &'a ropey::Rope,
    selections: &'a [Selection],
    pub(super) revision: u64,
}

impl<'a> Extras<'a> {
    pub(super) fn new(doc: &'a winc_editor::Document) -> Option<Self> {
        if !doc.has_cursors() {
            return None;
        }
        Some(Self {
            rope: doc.text().rope()?,
            selections: doc.extra_selections(),
            revision: doc.revision,
        })
    }

    pub(super) fn byte(&self, pos: usize) -> usize {
        self.rope.char_to_byte(pos.min(self.rope.len_chars()))
    }

    pub(super) fn touching(&self, from: usize, to: usize) -> &[Selection] {
        let chars = |byte: usize| self.rope.byte_to_char(byte.min(self.rope.len_bytes()));
        let (a, b) = (chars(from), chars(to));
        let start = self.selections.partition_point(|s| s.to() < a);
        let rest = &self.selections[start..];
        &rest[..rest.partition_point(|s| s.from() <= b)]
    }

    pub(super) fn overlaps(&self, from: usize, to: usize) -> bool {
        self.touching(from, to)
            .iter()
            .any(|s| !s.is_empty() && self.byte(s.from()) < to && self.byte(s.to()) > from)
    }
}

/// 折行处两段文字共享同一个原文位置，按各个光标自己的方向只画一条竖线。
#[derive(Default)]
pub(super) struct Bars(std::collections::HashMap<usize, (Rect, Rect)>);

impl Bars {
    pub(super) fn note(&mut self, pos: usize, preferred: bool, bar: Rect, clip: Rect) {
        let visible = bar.intersect(clip);
        if visible.w > 0.0 && visible.h > 0.0 && (preferred || !self.0.contains_key(&pos)) {
            self.0.insert(pos, (bar, clip));
        }
    }

    pub(super) fn draw(self, frame: &mut Frame<'_>, color: Color) {
        for (bar, clip) in self.0.into_values() {
            crate::view::editor::caret_stroke(frame, bar, color, clip);
        }
    }
}
