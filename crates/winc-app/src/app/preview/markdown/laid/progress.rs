//! 排版条件不变时原位续排；只更新完成的块以及受其高度、字符数影响的位置。

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use winc_preview::markdown::Markdown;
use winc_render::Frame;
use winc_typeset::LaidBlock;

use super::block::{lay_block, live_raw, with_cx};
use super::{Laid, Near, SHED_BLOCKS};
use crate::app::App;
use crate::app::preview::markdown::LiveLeaf;

/// 当前块槽位的稳定元数据；重新解析或排版条件变化时随整篇排版替换。
#[derive(Default)]
pub(crate) struct Progress {
    todo: BTreeSet<usize>,
    /// 当前块仍引用图片的槽位；图片返回时不检查纯文字块。
    images: BTreeSet<usize>,
    repeats: Vec<u32>,
    gaps: Vec<f32>,
    hidden: Vec<bool>,
    unresolved: usize,
}

impl Progress {
    pub(super) fn new(
        blocks: &[(u64, Arc<LaidBlock>)],
        stale: &[bool],
        unresolved: &[bool],
        repeats: Vec<u32>,
        gaps: Vec<f32>,
        hidden: Vec<bool>,
    ) -> Self {
        Self {
            todo: stale
                .iter()
                .enumerate()
                .filter_map(|(i, &waiting)| waiting.then_some(i))
                .collect(),
            images: blocks
                .iter()
                .enumerate()
                .filter_map(|(i, (_, block))| block.has_images().then_some(i))
                .collect(),
            repeats,
            gaps,
            hidden,
            unresolved: unresolved.iter().filter(|&&waiting| waiting).count(),
        }
    }

    pub(super) fn queue(&mut self, i: usize) {
        self.todo.insert(i);
    }

    /// 块提交、草稿替换或恢复绘制项后更新候选；释放绘制项不改变图片依赖。
    pub(super) fn track_images(&mut self, i: usize, block: &LaidBlock) {
        if block.has_images() {
            self.images.insert(i);
        } else {
            self.images.remove(&i);
        }
    }
}

impl Laid {
    /// 待排版块数；诊断无需再次扫描全文标记。
    pub(crate) fn remaining(&self) -> usize {
        self.progress.todo.len()
    }

    /// 文字、宽度、配色、活动原文叶段及折叠状态未变时续排；新图片只失效引用它的块。
    /// 返回是否提交了完整块或可见草稿，供调用方保留定位语义。
    pub(crate) fn resume(
        &mut self,
        app: &mut App,
        frame: &mut Frame<'_>,
        parsed: &Markdown,
        live: Option<&LiveLeaf>,
        near: Near,
        loaded: &[PathBuf],
    ) -> bool {
        let key = self.key;
        let near = (self.blocks.len() > SHED_BLOCKS).then_some(near);
        let mut discarded = false;
        if !loaded.is_empty() {
            // 大块的图片可能尚未进入可见草稿，因此同时检查正在进行的排版。
            let candidates: BTreeSet<_> = self
                .progress
                .images
                .iter()
                .copied()
                .chain(self.work.keys().copied())
                .collect();
            for i in candidates {
                if self.progress.hidden[i] {
                    continue;
                }
                let affected = self.blocks[i].1.uses_any(loaded)
                    || self
                        .work
                        .get(&i)
                        .is_some_and(|(_, work)| work.uses_any(loaded));
                if affected {
                    if self.work.remove(&i).is_some() {
                        discarded = true;
                        if let Some(diagnostics) = &mut app.preview.markdown.diagnostics {
                            diagnostics.record_work_resets(1);
                        }
                    }
                    self.stale.resize(self.blocks.len(), false);
                    self.stale[i] = true;
                    self.progress.queue(i);
                }
            }
        }
        // 只检查新保留范围内的块，滚到已释放的内容时加入待办；不扫描全文找候选。
        if let Some(near) = &near {
            for i in self.near_blocks(near) {
                if !self.progress.hidden[i] && self.blocks[i].1.is_shed() {
                    self.stale.resize(self.blocks.len(), false);
                    self.stale[i] = true;
                    self.progress.queue(i);
                }
            }
        }
        let old_near = std::mem::replace(&mut self.near, near);
        let leaving = old_near.as_ref().map(|near| self.near_blocks(near));
        let raw = live_raw(
            app,
            parsed,
            live.filter(|live| self.progress.todo.contains(&live.block)),
        );
        let overview_on = app.layout.markdown_minimap.w > 0.0;
        let mut overview = std::mem::take(&mut app.preview.markdown.minimap);
        let rows = {
            let md = &app.preview.markdown;
            let top = crate::layout::drawn_scroll(md.scroll()) - self.pad;
            (top, top + md.area.h)
        };
        let visible = self.blocks_in(rows.0, rows.1);
        let deadline = app.preview.markdown.catch_up.deadline();
        let mut completed = Vec::new();
        let mut drafted = false;
        let mut text_changed = false;
        let wanted = with_cx(app, frame, key, |cx, env| {
            while !self.progress.todo.is_empty() {
                let selected = self
                    .progress
                    .todo
                    .range(visible.clone())
                    .next()
                    .copied()
                    .or_else(|| {
                        self.near.as_ref().and_then(|near| {
                            near.blocks.iter().find_map(|range| {
                                self.progress.todo.range(range.clone()).next().copied()
                            })
                        })
                    })
                    .or_else(|| self.progress.todo.first().copied());
                let Some(i) = selected else { break };
                let block = &parsed.blocks[i];
                let raw = raw.as_ref().filter(|raw| raw.block == i);
                cx.repeat = self.progress.repeats[i];
                if raw.is_none()
                    && !self.work.contains_key(&i)
                    && let Some(work) = winc_typeset::StagedBlock::new(block)
                {
                    self.work.insert(i, (self.blocks[i].0, work));
                }
                let done = if let Some((_, work)) = self.work.get_mut(&i) {
                    cx.raw = None;
                    cx.cell = None;
                    work.advance(cx, block, key.width, env, deadline)
                } else {
                    Some(lay_block(cx, block, key.width, env, raw))
                };
                let Some(done) = done else { break };
                text_changed |= self.blocks[i].1.text != done.text;
                self.progress.track_images(i, &done);
                self.blocks[i].1 = Arc::new(done);
                self.work.remove(&i);
                self.stale[i] = false;
                if self.unresolved.get(i).copied().unwrap_or(false) {
                    self.unresolved[i] = false;
                    self.progress.unresolved -= 1;
                }
                self.progress.todo.remove(&i);
                completed.push(i);
                if std::time::Instant::now() >= deadline {
                    break;
                }
            }
            // 几何只在整块提交时变化。只续排表格测宽或目录叶段时保留原有全文索引。
            if let Some(&first) = completed.iter().min() {
                self.update_positions(first);
                self.caret.set(None);
                for (toc, &i) in self.toc.iter_mut().zip(&parsed.toc_blocks) {
                    toc.1 = self.blocks[i].1.height;
                }
                // 上方块变矮后，原来屏外的已释放块可能进入视口。把它们加入下一帧，
                // 否则排版条件相同会直接复用布局，留下不会再补齐的空白。
                if let Some(near) = &self.near {
                    for i in self.near_blocks(near) {
                        if !self.progress.hidden[i] && self.blocks[i].1.is_shed() {
                            self.stale.resize(self.blocks.len(), false);
                            self.stale[i] = true;
                            self.progress.queue(i);
                        }
                    }
                }
            }
            for (&i, (_, work)) in &self.work {
                if self.unresolved.get(i).copied().unwrap_or(false) {
                    let old = &self.blocks[i].1;
                    let top = self.tops[i];
                    let draft = work.preview(old.height, rows.0 - top, rows.1 - top);
                    drafted |= !old.items.is_empty() || !draft.items.is_empty();
                    self.progress.track_images(i, &draft);
                    self.blocks[i].1 = Arc::new(draft);
                }
            }
            // 无完整块提交时不重建概览；长表格的测宽帧尤其不应重复整理全文。
            if !completed.is_empty() && overview_on {
                overview.begin(key, self.blocks.len());
                for (i, (hash, block)) in self.blocks.iter().enumerate() {
                    if self.resolved(i) {
                        overview.add(
                            i,
                            *hash,
                            self.tops[i],
                            block,
                            crate::app::preview::markdown::minimap::Kind::of(&parsed.blocks[i]),
                            cx.frame,
                        );
                    }
                }
                overview.finish();
            }
            // 已离开保留范围的旧块，以及本帧在屏外刚完成的块，沿用原有释放策略。
            for i in leaving
                .into_iter()
                .flatten()
                .chain(completed.iter().copied())
            {
                let block = &self.blocks[i].1;
                if self.near.as_ref().is_some_and(|near| {
                    !near.holds(i, self.tops[i], block.height)
                        && !self.progress.hidden[i]
                        && live.is_none_or(|live| live.block != i)
                        && !self.stale.get(i).copied().unwrap_or(false)
                        && !block.is_shed()
                }) {
                    self.blocks[i].1 = Arc::new(block.shed());
                    discarded = true;
                }
            }
            // 无引用移除、仅给正在进行的块新增键时，不需要再建立全文键集合并收缩三张表。
            if discarded || !completed.is_empty() {
                let used = self
                    .blocks
                    .iter()
                    .map(|(_, block)| &*block.memo)
                    .chain(self.work.values().map(|(_, work)| work.memo_keys()));
                if self.near.is_some() {
                    cx.memo.keep_only(used);
                } else {
                    cx.memo.sweep(used);
                }
            }
            std::mem::take(&mut cx.wanted)
        });
        app.preview.markdown.minimap = overview;
        if text_changed {
            app.preview.markdown.find_doc = None;
            app.preview.markdown.selection = None;
        }
        for (path, url) in wanted {
            app.request_markdown_image(&path, &url);
        }
        if self.progress.todo.is_empty() {
            self.stale.clear();
        }
        if self.progress.unresolved == 0 {
            self.unresolved.clear();
        }
        app.preview.markdown.catch_up.pending = self.pending();
        !completed.is_empty() || drafted
    }

    fn update_positions(&mut self, first: usize) {
        let (mut y, mut chars) = if first == 0 {
            (0.0, 0)
        } else {
            let previous = first - 1;
            (
                self.tops[previous] + self.blocks[previous].1.height,
                self.starts[previous] + self.blocks[previous].1.chars,
            )
        };
        for i in first..self.blocks.len() {
            self.starts[i] = chars;
            y += self.progress.gaps[i];
            self.tops[i] = y;
            y += self.blocks[i].1.height;
            chars += self.blocks[i].1.chars;
        }
        self.height = y;
        self.chars = chars;
    }
}
