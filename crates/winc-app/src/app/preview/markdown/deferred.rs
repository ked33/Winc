//! 按需排版期间的全文操作：显式请求补齐，鼠标选区先使用稳定的块内偏移。

use crate::app::{App, Drag};
use std::sync::Arc;

use super::laid::{self, Key};

pub(super) struct DeferredSelection {
    source: usize,
    key: Key,
    anchor: SelectionPoint,
    head: SelectionPoint,
    word: bool,
}

#[derive(Clone)]
struct SelectionPoint {
    block: usize,
    local: usize,
    // 只暂存两个端点的块，图片或折叠改变文字时取消旧偏移。
    laid: Arc<winc_typeset::LaidBlock>,
}

impl App {
    /// 用户需要全文文字时临时恢复分帧精排；完成后继续按设置调度。
    pub(crate) fn request_markdown_full_layout(&mut self) {
        if self.config.markdown_stop_offscreen_layout != Some(true) {
            return;
        }
        if let Some(laid) = &mut self.preview.markdown.layout
            && laid.incomplete()
        {
            self.preview.markdown.catch_up.pending = laid.request_full_layout();
            self.request_redraw();
        }
    }

    fn markdown_local_hit(&self, x: f32, y: f32) -> Option<SelectionPoint> {
        let hit = laid::hit(self, x, y, false)?;
        let laid = self.preview.markdown.layout.as_ref()?;
        if laid.unresolved.get(hit.block).copied().unwrap_or(false)
            || laid.stale.get(hit.block).copied().unwrap_or(false)
        {
            return None;
        }
        Some(SelectionPoint {
            block: hit.block,
            local: hit.offset.checked_sub(laid.starts[hit.block])?,
            laid: Arc::clone(&laid.blocks[hit.block].block),
        })
    }

    pub(super) fn defer_markdown_click(&mut self, x: f32, y: f32) {
        self.preview.markdown.deferred_selection = None;
        if self.config.markdown_stop_offscreen_layout != Some(true) {
            return;
        }
        if let Some(at) = self.markdown_local_hit(x, y) {
            let count = self.click_count(x, y);
            let laid = self.preview.markdown.layout.as_ref().unwrap();
            self.preview.markdown.deferred_selection = Some(DeferredSelection {
                source: laid.source,
                key: laid.key,
                anchor: at.clone(),
                head: at,
                word: count >= 2,
            });
            self.pointer.drag = Drag::MarkdownText;
            // 分栏中的点击仍立即更新源码光标，随后输入应落在用户点中的位置。
            if count == 1
                && !self.pointer.modifiers.shift_key()
                && super::shown_area(self).is_some_and(|a| a != self.layout.markdown_content())
                && let Some(source) = self.current_source_at(x, y)
            {
                self.place_caret_at_source(source);
                if let (Some(laid), Some(doc)) =
                    (self.preview.markdown.layout.as_ref(), self.editor.active())
                {
                    self.preview.markdown.synced = Some((
                        doc.id,
                        doc.scroll_line,
                        laid.height() - self.preview.markdown.area.h,
                    ));
                }
            }
        }
        self.request_markdown_full_layout();
    }

    pub(super) fn defer_markdown_drag(&mut self, x: f32, y: f32) {
        if let Some(at) = self.markdown_local_hit(x, y)
            && let Some(selection) = &mut self.preview.markdown.deferred_selection
        {
            selection.head = at;
            selection.word = false;
        }
        self.request_markdown_full_layout();
    }

    pub(super) fn finish_deferred_markdown_selection(&mut self) {
        let Some(selection) = self.preview.markdown.deferred_selection.take() else {
            return;
        };
        let Some(laid) = &self.preview.markdown.layout else {
            return;
        };
        if !self.markdown_focused() || laid.source != selection.source || laid.key != selection.key
        {
            return;
        }
        let offset = |point: SelectionPoint| {
            let entry = laid.blocks.get(point.block)?;
            (point.local <= entry.block.chars && entry.block.text == point.laid.text)
                .then(|| laid.starts[point.block] + point.local)
        };
        if let Some((anchor, head)) = offset(selection.anchor).zip(offset(selection.head)) {
            self.preview.markdown.selection = if selection.word {
                self.markdown_word(head)
            } else {
                Some((anchor, head))
            };
        }
    }
}
