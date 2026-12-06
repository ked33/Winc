//! 预览缩略图：复用排版项的真实几何和颜色；固定模式查询窗口，全文模式复用聚合位图。

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

use cpui_render::{Color, Frame, Rect};
use winc_typeset::LaidBlock;

use super::laid::Key;
use crate::app::{App, Drag, Hover, ScrollTarget};

mod fallback;
mod fit;
mod incremental;
mod mapping;
mod outline;
pub(crate) use fit::UpdatePolicy;
pub(crate) use mapping::Mapping;

const BLOCKS_MAX: usize = 4096;
pub(crate) const MARKS_MAX: usize = 65536;
const BLOCK_MARKS: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Code,
    Table,
    Image,
}

impl Kind {
    pub(crate) fn of(block: &winc_preview::markdown::Block) -> Self {
        use winc_preview::markdown::Block;
        match block {
            Block::Code { .. } => Self::Code,
            Block::Table(..) => Self::Table,
            Block::Paragraph(inline) if !inline.images.is_empty() => Self::Image,
            _ => Self::Text,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mark {
    pub(crate) rect: Rect,
    pub(crate) color: Color,
    pub(crate) kind: Kind,
    pub(crate) outline: bool,
}

struct Cached {
    block: Weak<LaidBlock>,
    height: f32,
    marks: Arc<[Mark]>,
    generation: u64,
}

/// 摘要与场景各至多保留 `MARKS_MAX` 项；临时摘要也有上限，不随文档长度增长。
#[derive(Default)]
pub(crate) struct Minimap {
    key: Option<Key>,
    cached: HashMap<u64, Cached>,
    marks: usize,
    blocks: usize,
    swept: bool,
    generation: u64,
    scene: Vec<Mark>,
    scene_stamp: Option<u64>,
    /// Fit 的场景按块顺序保存，以有限的归属索引支持局部替换。
    origins: Vec<incremental::Origin>,
    incremental: bool,
    /// 冷开启沿用原有可见草稿；下一次完整块提交时回到只含完整块的场景。
    cold_drafts: bool,
    /// 按 y 排序后的最大底边索引，跨整个大块的竖线不会迫使每帧扫描全部文字。
    bottoms: Vec<f32>,
    fit: RefCell<fit::Cache>,
    pub(crate) revision: u64,
}

impl Minimap {
    /// 标签恢复只更换图片任务代次；原有场景在图片块重新提交前仍描述同一份几何。
    pub(super) fn rebind_images(&mut self, version: u64) {
        if let Some(key) = &mut self.key {
            key.images = version;
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    pub(crate) fn begin(&mut self, key: Key, blocks: usize) {
        self.begin_mode(key, blocks, false);
    }

    pub(crate) fn begin_mode(&mut self, key: Key, blocks: usize, fit_mode: bool) {
        // 显式整篇重排或切换模式后，首张变化的位图不沿用上一轮的刷新间隔。
        self.fit.get_mut().reset_cadence();
        if self.revision != 0 && self.scene_stamp.is_none() {
            self.scene_stamp = Some(self.stamp());
        }
        if self.key != Some(key) {
            self.cached.clear();
            self.marks = 0;
            self.key = Some(key);
        }
        self.blocks = blocks;
        self.swept = false;
        self.scene.clear();
        self.bottoms.clear();
        self.origins.clear();
        self.cold_drafts = false;
        // 每个标记只需 8 字节归属信息，最多 MARKS_MAX 项；极端块数退回原路径。
        self.incremental = fit_mode && u32::try_from(blocks).is_ok();
        if self.incremental {
            // Fit 不查询固定模式的底边树，用归属索引替换它，不同时保留两套索引容量。
            self.bottoms = Vec::new();
        } else {
            self.origins = Vec::new();
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// 均分全篇预算。即使块数超过预算，也均匀抽块，不能把文档后半截全部丢掉。
    fn quota(&self, index: usize) -> usize {
        if self.blocks == 0 {
            return 0;
        }
        let before = index as u128 * MARKS_MAX as u128 / self.blocks as u128;
        let after = (index as u128 + 1) * MARKS_MAX as u128 / self.blocks as u128;
        ((after - before) as usize).min(BLOCK_MARKS)
    }

    /// 在 shed 释放绘制项之前提取摘要，并立即写入有界场景。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add(
        &mut self,
        index: usize,
        hash: u64,
        top: f32,
        block: &Arc<LaidBlock>,
        kind: Kind,
        frame: &mut Frame<'_>,
    ) {
        let quota = self.quota(index);
        if quota == 0 || block.height <= 0.0 {
            return;
        }
        let marks = self.summarize(index, hash, block, kind, frame);
        let count = marks.len().min(quota);
        for i in 0..count {
            let mut mark = marks[outline::sample(i, count, marks.len())];
            if self.incremental {
                self.origins.push(incremental::Origin {
                    block: index as u32,
                    local_y: mark.rect.y,
                });
            }
            mark.rect.y += top;
            self.scene.push(mark);
        }
    }

    fn summarize(
        &mut self,
        index: usize,
        hash: u64,
        block: &Arc<LaidBlock>,
        kind: Kind,
        frame: &mut Frame<'_>,
    ) -> Arc<[Mark]> {
        let quota = self.quota(index);
        if quota == 0 || block.height <= 0.0 {
            return Arc::from([]);
        }
        if let Some(kept) = self.cached.get_mut(&hash)
            && kept.height == block.height
            && (block.is_shed() || block.virtualized || kept.block.ptr_eq(&Arc::downgrade(block)))
        {
            kept.generation = self.generation;
            Arc::clone(&kept.marks)
        } else {
            let Some(key) = self.key else {
                return Arc::from([]);
            };
            let marks = if block.is_shed() || block.virtualized {
                fallback::summarize(block, kind, key, quota)
            } else {
                outline::summarize(block, kind, key, quota, |font, c| frame.advance(font, c))
            };
            if let Some(old) = self.cached.remove(&hash) {
                self.marks -= old.marks.len();
            }
            if !self.swept
                && (self.cached.len() >= BLOCKS_MAX || self.marks + marks.len() > MARKS_MAX)
            {
                self.cached
                    .retain(|_, cached| cached.generation == self.generation);
                self.marks = self.cached.values().map(|cached| cached.marks.len()).sum();
                self.swept = true;
            }
            if self.cached.len() < BLOCKS_MAX && self.marks + marks.len() <= MARKS_MAX {
                self.marks += marks.len();
                self.cached.insert(
                    hash,
                    Cached {
                        block: Arc::downgrade(block),
                        height: block.height,
                        marks: Arc::clone(&marks),
                        generation: self.generation,
                    },
                );
            }
            marks
        }
    }

    pub(crate) fn finish(&mut self) {
        if !self.incremental {
            // Fixed 的同高度标记可能半透明重叠，保留原排序及绘制顺序。
            self.scene
                .sort_unstable_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
            let leaves = self.scene.len().next_power_of_two();
            self.bottoms.clear();
            self.bottoms.resize(leaves * 2, f32::NEG_INFINITY);
            for (index, mark) in self.scene.iter().enumerate() {
                self.bottoms[leaves + index] = mark.rect.bottom();
            }
            for node in (1..leaves).rev() {
                self.bottoms[node] = self.bottoms[node * 2].max(self.bottoms[node * 2 + 1]);
            }
        }
        self.cached
            .retain(|_, cached| cached.generation == self.generation);
        self.marks = self.cached.values().map(|cached| cached.marks.len()).sum();
        // 光标移动也可能触发原文块重排；轮廓未变化时不让全文图片缓存跟着失效。
        let stamp = self.stamp();
        if self.revision == 0 || self.scene_stamp != Some(stamp) {
            self.revision = self.revision.wrapping_add(1);
            self.scene_stamp = Some(stamp);
        }
    }

    fn stamp(&self) -> u64 {
        let mut stamp = std::collections::hash_map::DefaultHasher::new();
        self.scene.len().hash(&mut stamp);
        for mark in &self.scene {
            let rect = mark.rect;
            let color = mark.color;
            [
                rect.x, rect.y, rect.w, rect.h, color.r, color.g, color.b, color.a,
            ]
            .map(f32::to_bits)
            .hash(&mut stamp);
            (mark.kind as u8, mark.outline).hash(&mut stamp);
        }
        stamp.finish()
    }

    /// 正文宽度没变时可直接用现有布局初始化，不解析或重新排版。
    pub(crate) fn ensure(
        &mut self,
        laid: &super::laid::Laid,
        parsed: &winc_preview::markdown::Markdown,
        frame: &mut Frame<'_>,
        fit_mode: bool,
    ) {
        let incremental = fit_mode && u32::try_from(laid.blocks.len()).is_ok();
        if self.revision != 0 && self.incremental == incremental {
            return;
        }
        self.build(
            laid,
            parsed,
            frame,
            fit_mode,
            self.revision == 0 || self.cold_drafts,
        );
    }

    fn rebuild(
        &mut self,
        laid: &super::laid::Laid,
        parsed: &winc_preview::markdown::Markdown,
        frame: &mut Frame<'_>,
        fit_mode: bool,
    ) {
        self.build(laid, parsed, frame, fit_mode, false);
    }

    fn build(
        &mut self,
        laid: &super::laid::Laid,
        parsed: &winc_preview::markdown::Markdown,
        frame: &mut Frame<'_>,
        fit_mode: bool,
        include_drafts: bool,
    ) {
        self.begin_mode(laid.key, laid.blocks.len(), fit_mode);
        for (index, ((entry, &top), source)) in laid
            .blocks
            .iter()
            .zip(&laid.tops)
            .zip(&parsed.blocks)
            .enumerate()
        {
            let resolved = laid.resolved(index);
            if resolved || include_drafts {
                let before = self.scene.len();
                self.add(
                    index,
                    entry.hash,
                    top,
                    &entry.block,
                    Kind::of(source),
                    frame,
                );
                self.cold_drafts |= !resolved && self.scene.len() > before;
            }
        }
        self.finish();
    }

    #[cfg(test)]
    pub(crate) fn scene(&self) -> &[Mark] {
        &self.scene
    }

    pub(crate) fn visible(&self, first: f32, last: f32) -> impl Iterator<Item = &Mark> {
        let end = self.scene.partition_point(|mark| mark.rect.y < last);
        let leaves = self.bottoms.len() / 2;
        let mut visible = Visible {
            map: self,
            first,
            end,
            // 65,536 叶子的树至多 17 层；固定栈避免滚动时分配。
            pending: [(0, 0, 0); 32],
            len: usize::from(leaves > 0),
        };
        visible.pending[0] = (1, 0, leaves);
        visible
    }

    /// 全文模式把摘要聚合到一张有界图片；滚动和光标闪烁只复用它。
    #[cfg(test)]
    pub(crate) fn fit_image(
        &self,
        area: Rect,
        mapping: &Mapping,
        pad: f32,
        pixel_scale: f32,
    ) -> Ref<'_, fit::Image> {
        self.fit_image_with_policy(area, mapping, pad, pixel_scale, UpdatePolicy::default())
    }

    pub(crate) fn fit_image_with_policy(
        &self,
        area: Rect,
        mapping: &Mapping,
        pad: f32,
        pixel_scale: f32,
        policy: UpdatePolicy,
    ) -> Ref<'_, fit::Image> {
        let width = self.key.map_or(1.0, |key| key.width);
        let mut cache = self.fit.borrow_mut();
        cache.prepare_at(
            &self.scene,
            self.revision,
            fit::Geometry {
                area,
                scale_x: mapping
                    .width_scale
                    .min((area.w - 8.0).max(1.0) / width.max(1.0)),
                scale_y: mapping.scale,
                pad,
                pixel_scale,
            },
            policy,
            std::time::Instant::now(),
        );
        drop(cache);
        Ref::map(self.fit.borrow(), |cache| &cache.image)
    }

    #[cfg(test)]
    pub(crate) fn fit_revision(&self) -> u64 {
        self.fit.borrow().builds
    }

    /// 已有位图工作量快照；关闭诊断时绘制入口不读取它。
    pub(crate) fn fit_work(&self) -> fit::Work {
        self.fit.borrow().work
    }
}

struct Visible<'a> {
    map: &'a Minimap,
    first: f32,
    end: usize,
    pending: [(usize, usize, usize); 32],
    len: usize,
}

impl<'a> Iterator for Visible<'a> {
    type Item = &'a Mark;

    fn next(&mut self) -> Option<Self::Item> {
        while self.len > 0 {
            self.len -= 1;
            let (node, from, to) = self.pending[self.len];
            if from >= self.end || self.map.bottoms[node] <= self.first {
                continue;
            }
            if to - from == 1 {
                return self.map.scene.get(from);
            }
            let middle = from + (to - from) / 2;
            self.pending[self.len] = (node * 2 + 1, middle, to);
            self.pending[self.len + 1] = (node * 2, from, middle);
            self.len += 2;
        }
        None
    }
}

impl App {
    /// 鼠标悬停或正在拖动概览时保持视口指示高亮。
    pub(crate) fn markdown_minimap_active(&self) -> bool {
        self.pointer.hover == Hover::MarkdownMinimap
            || matches!(self.pointer.drag, Drag::MarkdownMinimap { .. })
    }

    pub(crate) fn markdown_minimap_mapping(&self) -> Option<Mapping> {
        let area = self.layout.markdown_minimap;
        let laid = self.preview.markdown.layout.as_ref()?;
        if area.w <= 0.0 || area.h <= 0.0 {
            return None;
        }
        Some(Mapping::new(
            area,
            self.preview.markdown.height,
            self.layout.markdown_content().h,
            self.preview.markdown.scroll(),
            laid.key.base,
            self.config.minimap_mode.unwrap_or_default(),
        ))
    }

    pub(crate) fn markdown_minimap_view(&self) -> Option<Rect> {
        self.markdown_minimap_mapping().map(|map| map.slider)
    }

    pub(crate) fn press_markdown_minimap(&mut self, y: f32) {
        self.settle_glide_of(ScrollTarget::Markdown);
        let Some(slider) = self.markdown_minimap_view() else {
            return;
        };
        let grab = if (slider.y..slider.bottom()).contains(&y) {
            y - slider.y
        } else {
            slider.h / 2.0
        };
        self.pointer.drag = Drag::MarkdownMinimap { grab };
        self.drag_markdown_minimap(y, grab);
    }

    pub(crate) fn drag_markdown_minimap(&mut self, y: f32, grab: f32) {
        let Some(map) = self.markdown_minimap_mapping() else {
            return;
        };
        // 手动滚动消费旧的光标跟随；后续输入仍正常跟随编辑位置。
        if self.markdown_live() {
            self.live_editing();
            self.preview.markdown.followed = self
                .live_caret_source()
                .zip(self.editor.active())
                .map(|(source, doc)| (doc.id, source, doc.revision));
        }
        self.scroll_markdown_to(map.scroll_at(y, grab));
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_cover_the_tail_even_when_there_are_more_blocks_than_marks() {
        for blocks in [1, 900, 4097, MARKS_MAX, MARKS_MAX * 3] {
            let map = Minimap {
                blocks,
                ..Default::default()
            };
            let total: usize = (0..blocks).map(|i| map.quota(i)).sum();
            assert!(total <= MARKS_MAX);
            assert!(map.quota(blocks - 1) > 0);
            assert!((blocks / 2..blocks).any(|i| map.quota(i) > 0));
        }
    }

    #[test]
    fn visible_query_includes_images_that_cross_the_window_top() {
        let mark = |y, h| Mark {
            rect: Rect::new(0.0, y, 20.0, h),
            color: Color::hex(0xffffff),
            kind: Kind::Image,
            outline: true,
        };
        let mut map = Minimap {
            scene: vec![
                mark(10.0, 300.0),
                mark(100.0, 10.0),
                mark(210.0, 10.0),
                mark(400.0, 10.0),
            ],
            ..Default::default()
        };
        map.finish();
        let found: Vec<_> = map.visible(200.0, 250.0).map(|m| m.rect.y).collect();
        assert_eq!(found, [10.0, 210.0]);
        assert_eq!(map.visible(500.0, 600.0).count(), 0);
    }

    #[test]
    fn huge_spanning_border_does_not_hide_the_last_row_or_overflow_the_query_stack() {
        let mut map = Minimap {
            scene: (0..MARKS_MAX)
                .map(|index| Mark {
                    rect: Rect::new(
                        0.0,
                        index as f32 * 24.0,
                        1.0,
                        if index == 0 {
                            MARKS_MAX as f32 * 24.0
                        } else {
                            12.0
                        },
                    ),
                    color: Color::hex(0xffffff),
                    kind: Kind::Text,
                    outline: false,
                })
                .collect(),
            ..Default::default()
        };
        map.finish();
        let last = (MARKS_MAX - 1) as f32 * 24.0;
        assert_eq!(map.visible(last, last + 12.0).count(), 2);
        assert_eq!(map.visible(-100.0, -1.0).count(), 0);
        assert_eq!(map.visible(0.0, last + 12.0).count(), MARKS_MAX);
    }

    #[test]
    fn identical_content_after_relayout_keeps_the_cached_fit_image() {
        let mut map = Minimap {
            scene: vec![Mark {
                rect: Rect::new(0.0, 10.0, 40.0, 12.0),
                color: Color::hex(0xffffff),
                kind: Kind::Text,
                outline: false,
            }],
            ..Default::default()
        };
        map.finish();
        let mapping = Mapping::new(
            Rect::new(0.0, 0.0, 72.0, 600.0),
            2000.0,
            600.0,
            0.0,
            15.0,
            winc_config::MinimapMode::Fit,
        );
        drop(map.fit_image(Rect::new(0.0, 0.0, 72.0, 600.0), &mapping, 32.0, 1.0));
        let scene_revision = map.revision;
        map.finish();
        assert_eq!(map.revision, scene_revision);
        drop(map.fit_image(Rect::new(0.0, 0.0, 72.0, 600.0), &mapping, 32.0, 1.0));
        assert_eq!(map.fit_revision(), 1);
        map.scene[0].color = Color::hex(0xff8800);
        map.finish();
        drop(map.fit_image(Rect::new(0.0, 0.0, 72.0, 600.0), &mapping, 32.0, 1.0));
        assert_eq!(map.fit_revision(), 2, "轮廓颜色变化必须重建");
    }
}
