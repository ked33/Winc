//! 标签之间的预览阅读位置：保存内容锚点，释放排版和图片后仍回到相同文字。

use std::collections::HashMap;
use std::ops::Range;

use super::laid::{Key, Laid, LiveKey, NEAR_BLOCKS, Near};
use super::{App, DocumentId, MarkdownPreview};

mod anchor;
use anchor::Anchor;

#[derive(Clone, Copy)]
struct Saved {
    anchor: Anchor,
    revision: u64,
    editing: bool,
}

/// 每个打开的标签只保留一个内容锚点；当前锚点跨异步图片加载保留，直到用户操作。
#[derive(Default)]
pub(super) struct Places {
    saved: HashMap<DocumentId, Saved>,
    hold: Option<Saved>,
    applied: bool,
    full: bool,
    /// 同一解析版本只定位一次块，避免合并或脚注回退在每帧扫描全部范围。
    block: std::cell::Cell<Option<(usize, Option<usize>)>>,
}

impl MarkdownPreview {
    pub(super) fn leave_place(&mut self) {
        let Some(id) = self.doc.filter(|_| self.places.full) else {
            return;
        };
        let place = self.places.hold.or_else(|| {
            let laid = self.layout.as_ref()?;
            Some(Saved {
                anchor: Anchor::capture(laid, self.scroll())?,
                revision: laid.live.as_ref().map(|key| key.2).or(self.checked)?,
                editing: self.editing == Some(id),
            })
        });
        if let Some(mut place) = place {
            place.editing = self.editing == Some(id);
            self.places.saved.insert(id, place);
        }
    }

    pub(super) fn enter_place(&mut self) {
        self.places.hold = self.doc.and_then(|id| self.places.saved.get(&id)).copied();
        self.places.applied = false;
        self.places.block.set(None);
        self.places.full = false;
        if let Some(place) = self.places.hold {
            self.editing = self.doc.filter(|_| place.editing);
        }
        self.followed = None;
    }

    pub(super) fn forget_place(&mut self, id: DocumentId) {
        self.places.saved.remove(&id);
        if self.doc == Some(id) {
            self.cancel_place();
            self.places.full = false;
        }
    }

    /// 仅真实滚动、编辑和显式跳转取消；绘制时临时换入滚动动画位置不取消。
    pub(crate) fn cancel_place(&mut self) {
        self.places.hold = None;
        self.places.applied = false;
        self.places.block.set(None);
    }

    /// 即使旧像素位置远离目标，也保留锚点附近的排版，首帧即可定位到其文字。
    pub(crate) fn place_blocks(&self) -> Option<Range<usize>> {
        let saved = self.places.hold?;
        let parsed = self.parsed.as_ref()?;
        let block = match self.places.block.get() {
            Some((serial, block)) if serial == self.parse_serial => block,
            _ => {
                let block = saved.anchor.block(&parsed.ranges);
                self.places.block.set(Some((self.parse_serial, block)));
                block
            }
        }?;
        Some(block.saturating_sub(NEAR_BLOCKS)..block.saturating_add(NEAR_BLOCKS + 1))
    }

    pub(crate) fn holds_place(&self) -> bool {
        self.places.hold.is_some()
    }
}

impl App {
    /// 排版前准备阅读锚点：完整预览独立恢复，分栏仍由源码侧同步，EPUB 沿用书签恢复。
    pub(crate) fn prepare_markdown_place(&mut self, full: bool, key: Key, live: Option<&LiveKey>) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let md = &mut self.preview.markdown;
        md.places.full = full && doc.unsupported != Some(winc_editor::Unsupported::Epub);
        if !md.places.full
            || md.align.is_some_and(|(id, _)| id == doc.id)
            || md.pending_find.is_some_and(|(id, ..)| id == doc.id)
        {
            md.cancel_place();
            return;
        }
        let moved = md.followed.is_some_and(|(id, head, revision)| {
            id == doc.id
                && (revision != doc.revision
                    || doc.text().rope().is_some_and(|rope| {
                        head != rope.char_to_byte(doc.selection.head.min(rope.len_chars()))
                    }))
        });
        if moved {
            md.cancel_place();
            return;
        }
        if let Some(saved) = &mut md.places.hold {
            if saved.revision != doc.revision {
                // 标签在后台被编辑时，沿用文档已有的短期改动范围，不复制 Rope 或全文查找。
                let Some(edit) = doc.byte_edit_since(saved.revision) else {
                    md.cancel_place();
                    return;
                };
                saved.anchor.remap(edit.old, edit.new);
                saved.revision = doc.revision;
                md.places.applied = false;
                md.places.block.set(None);
            }
            return;
        }
        let Some(laid) = md.layout.as_ref().filter(|laid| {
            laid.source == md.parse_serial
                && laid.live.as_ref() == live
                && (laid.key != key || !md.loaded.is_empty() || laid.pending())
        }) else {
            return;
        };
        if let Some(anchor) = Anchor::capture(laid, md.scroll()) {
            md.places.hold = Some(Saved {
                anchor,
                revision: doc.revision,
                editing: md.editing == Some(doc.id),
            });
            md.places.applied = false;
            md.places.block.set(None);
        }
    }

    /// 排版完成后按内容恢复；未变化的普通帧不扫描文字，也不修改滚动位置。
    pub(crate) fn restore_markdown_place(&mut self, laid: &Laid, changed: bool) -> bool {
        let md = &mut self.preview.markdown;
        let Some(saved) = md.places.hold else {
            return false;
        };
        if md.checked != Some(saved.revision) || (!changed && md.places.applied) {
            return false;
        }
        let Some(y) = saved.anchor.scroll(laid) else {
            return false;
        };
        // 恢复本身不取消锚点，后续图片加载和分帧排版仍需跟随同一内容。
        md.set_scroll(y.clamp(0.0, md.max_scroll()));
        md.places.applied = true;
        true
    }

    /// 定位后只在新视口超出原保留范围时补排该窗口。
    pub(crate) fn refresh_markdown_window(
        &mut self,
        frame: &mut cpui_render::Frame<'_>,
        laid: &mut Laid,
        parsed: &winc_preview::markdown::Markdown,
        live: Option<&super::LiveLeaf>,
    ) -> bool {
        let md = &self.preview.markdown;
        let Some(near) = &laid.near else {
            return false;
        };
        let view = md.scroll() - laid.pad;
        let wanted = Near {
            rows: (view - md.area.h * 2.0, view + md.area.h * 3.0),
            blocks: near.blocks.clone(),
        };
        if near.covers(&wanted, md.area.h) {
            return false;
        }
        let anchor = laid
            .stop_offscreen
            .then(|| Anchor::capture(laid, md.scroll()))
            .flatten();
        laid.refresh_near(self, frame, parsed, live, wanted);
        if let Some(y) = anchor.and_then(|anchor| anchor.scroll(laid)) {
            self.preview.markdown.set_scroll(y);
        }
        true
    }
}
