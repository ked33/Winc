//! 排版条件不变时原位续排；只更新完成的块以及受其高度、字符数影响的位置。

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use cpui_render::Frame;
use winc_preview::markdown::Markdown;
use winc_typeset::LaidBlock;

use super::block::{lay_block, live_raw, with_cx};
use super::{BlockEntry, Laid, Near, SHED_BLOCKS};
use crate::app::App;
use crate::app::preview::markdown::LiveLeaf;
use crate::app::preview::markdown::diagnostics::phases::{Counter, Phase, Trace};
use crate::app::preview::markdown::idle::{Batch, INTERACTIVE};

/// 当前块槽位的稳定元数据；重新解析或排版条件变化时随整篇排版替换。
#[derive(Default)]
pub(crate) struct Progress {
    todo: BTreeSet<usize>,
    /// 当前块仍引用图片的槽位；图片返回时不检查纯文字块。
    images: BTreeSet<usize>,
    repeats: Vec<u32>,
    gaps: Vec<f32>,
    /// 按槽位记录折叠后隐藏的块。
    pub(super) hidden: Vec<bool>,
    unresolved: usize,
    /// 安全的离屏候选在建布局时收集，定时唤醒不扫描整篇结构。
    idle_candidates: BTreeSet<usize>,
    /// 代码与小公式在普通文字、容器和表格之后，每次许可只推进一个块。
    idle_deferred: BTreeSet<usize>,
    idle_prepared: bool,
    /// 至多保留一个离屏容器的分帧进度；普通滚动不会反复从头测量。
    idle_work: Option<usize>,
}

impl Progress {
    pub(super) fn new(
        blocks: &[BlockEntry],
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
                .filter_map(|(i, entry)| entry.block.has_images().then_some(i))
                .collect(),
            repeats,
            gaps,
            hidden,
            unresolved: unresolved.iter().filter(|&&waiting| waiting).count(),
            idle_candidates: BTreeSet::new(),
            idle_deferred: BTreeSet::new(),
            idle_prepared: false,
            idle_work: None,
        }
    }

    pub(super) fn prepare_idle(&mut self, parsed: &Markdown, toggled: &HashSet<u64>) {
        if self.idle_prepared {
            return;
        }
        self.idle_prepared = true;
        for &i in &self.todo {
            if self.hidden[i] {
                continue;
            }
            match super::idle::priority(&parsed.blocks[i], self.repeats[i], toggled) {
                Some(super::idle::Priority::Normal) => {
                    self.idle_candidates.insert(i);
                }
                Some(super::idle::Priority::Deferred) => {
                    self.idle_deferred.insert(i);
                }
                None => {}
            }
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
    /// 是否有当前应推进的排版；主动延后的离屏工作不会保持重绘循环。
    pub(crate) fn pending(&self) -> bool {
        if self.toc_pending {
            return true;
        }
        if !self.stop_offscreen || self.full_layout_requested {
            return !self.stale.is_empty();
        }
        self.near.as_ref().is_none_or(|near| {
            self.progress
                .todo
                .range(self.blocks_in(near.rows.0, near.rows.1))
                .next()
                .is_some()
                || near
                    .blocks
                    .iter()
                    .any(|range| self.progress.todo.range(range.clone()).next().is_some())
        }) && !self.progress.todo.is_empty()
    }

    /// 是否存在可安全预排的离屏工作；不把这份队列加入逐帧续排标记。
    pub(crate) fn has_idle_work(&self) -> bool {
        self.stop_offscreen
            && !self.full_layout_requested
            && !self.pending()
            && self.near.is_some()
            && (!self.progress.idle_candidates.is_empty()
                || !self.progress.idle_deferred.is_empty())
    }

    /// 代码和公式留到空闲时处理。
    pub(in crate::app::preview::markdown) fn has_interactive_work(&self) -> bool {
        !self.progress.idle_candidates.is_empty()
    }

    /// 消费一次预排许可，在预算内推进有界批次，未完成的容器片段立即让出。
    pub(crate) fn resume_idle(
        &mut self,
        app: &mut App,
        frame: &mut Frame<'_>,
        parsed: &Markdown,
        live: Option<&LiveLeaf>,
        batch: Batch,
        backwards: bool,
    ) -> bool {
        if !self.has_idle_work() || (batch == INTERACTIVE && !self.has_interactive_work()) {
            return false;
        }
        let Some(near) = self.near.clone() else {
            return false;
        };
        let edge = self.blocks_in(near.rows.0, near.rows.1);
        let deferred = !self.has_interactive_work();
        let candidates = if deferred {
            &self.progress.idle_deferred
        } else {
            &self.progress.idle_candidates
        };
        let resumed = self.progress.idle_work.filter(|i| {
            candidates.contains(i)
                && !edge.contains(i)
                && !near.blocks.iter().any(|range| range.contains(i))
        });
        let before = candidates.range(..edge.start).rev().copied();
        let after = candidates.range(edge.end..).copied();
        let wanted =
            |i: &usize| Some(*i) != resumed && !near.blocks.iter().any(|range| range.contains(i));
        let limit = if deferred { 1 } else { batch.limit };
        let mut selected = Vec::with_capacity(limit);
        selected.extend(resumed);
        let room = limit - selected.len();
        if backwards {
            selected.extend(before.chain(after).filter(wanted).take(room));
        } else {
            selected.extend(after.chain(before).filter(wanted).take(room));
        }
        if selected.is_empty() {
            return false;
        }
        self.progress.idle_work = selected.first().copied();
        self.resume_with_idle(
            app,
            frame,
            parsed,
            live,
            near,
            &[],
            Some((&selected, batch.budget)),
        )
    }

    /// 全文操作不能使用部分文字；请求后仍按每帧预算补齐，再恢复按需排版。
    /// 调用方负责请求重绘，并将返回值写入 `catch_up.pending`。
    pub(crate) fn request_full_layout(&mut self) -> bool {
        self.full_layout_requested |= self.incomplete();
        self.pending()
    }

    /// 保留已完成块和待办槽位，释放未完成工作的临时输出；后台标签仍只保留正常工作集。
    pub(in crate::app::preview::markdown) fn trim_for_cache(&mut self, memo: &mut super::Memo) {
        let mut trimmed = self.pending() || !self.work.is_empty();
        self.work.clear();
        self.progress.idle_work = None;
        self.full_layout_requested = false;
        // 草稿没有准确文字和命中数据，不是已完成块；只保留原高度以稳定恢复位置。
        // stale、unresolved 和 todo 原样保留，恢复时从对应块重新开始，已完成块不入队。
        for (i, &unresolved) in self.unresolved.iter().enumerate() {
            if unresolved {
                let height = self.blocks[i].block.height;
                self.blocks[i].block = Arc::new(LaidBlock::new(
                    height,
                    Vec::new(),
                    Vec::new(),
                    "".into(),
                    0,
                    Box::default(),
                ));
                self.progress.images.remove(&i);
            }
        }
        if let Some(near) = &mut self.near {
            near.blocks.clear();
            // 活动编辑块必须保留：其绘制项含原文，与普通 shed 块的格式化恢复路径不同。
            if let Some((i, ..)) = &self.live {
                near.blocks.push(*i..i + 1);
            }
            for (i, entry) in self.blocks.iter_mut().enumerate() {
                let block = &mut entry.block;
                if !self.unresolved.get(i).copied().unwrap_or(false)
                    && !block.is_shed()
                    && !near.holds(i, self.tops[i], block.height)
                {
                    *block = Arc::new(block.shed());
                    if let Some(toc) = self.virtual_tocs.get_mut(&i) {
                        toc.clear_items();
                    }
                    trimmed = true;
                }
            }
        }
        if trimmed {
            memo.keep_only(self.blocks.iter().map(|entry| &*entry.block.memo));
            self.caret.set(None);
        }
    }

    /// 高度校正后，原先屏外的正文可能进入保留区，不能留下不会再刷新的空白。
    pub(super) fn queue_near_shed(&mut self) {
        let Some(near) = &self.near else { return };
        for i in self.near_blocks(near) {
            if !self.progress.hidden[i]
                && !self.virtual_tocs.contains_key(&i)
                && self.blocks[i].block.is_shed()
            {
                self.stale.resize(self.blocks.len(), false);
                self.stale[i] = true;
                self.progress.queue(i);
            }
        }
    }

    /// 标签恢复时只重排含图片的块：重新读取磁盘、重试失败请求，并更新可能变化的尺寸。
    pub(in crate::app::preview::markdown) fn reload_image_blocks(&mut self, images: &[usize]) {
        for &i in images {
            if i >= self.blocks.len() || self.progress.hidden[i] {
                continue;
            }
            self.stale.resize(self.blocks.len(), false);
            self.stale[i] = true;
            self.progress.queue(i);
        }
    }

    /// 待排版块数；诊断无需再次扫描全文标记。
    pub(crate) fn remaining(&self) -> usize {
        self.progress.todo.len() + usize::from(self.toc_pending)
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
        self.resume_with_idle(app, frame, parsed, live, near, loaded, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn resume_with_idle(
        &mut self,
        app: &mut App,
        frame: &mut Frame<'_>,
        parsed: &Markdown,
        live: Option<&LiveLeaf>,
        near: Near,
        loaded: &[PathBuf],
        idle: Option<(&[usize], std::time::Duration)>,
    ) -> bool {
        // 本地样本不借用 App；关闭诊断时不新增诊断时钟，也不累计下面的阶段与计数。
        let mut trace = app
            .preview
            .markdown
            .diagnostics
            .as_ref()
            .map(|_| Trace::new());
        let key = self.key;
        self.stop_offscreen = app.config.markdown_stop_offscreen_layout == Some(true);
        if self.stop_offscreen {
            self.progress
                .prepare_idle(parsed, &app.preview.markdown.toggled);
        }
        let near = (self.stop_offscreen || self.blocks.len() > SHED_BLOCKS).then_some(near);
        let mut discarded = false;
        let mut memo_refs_changed = false;
        if !loaded.is_empty() {
            // 大块的图片可能尚未进入可见草稿，因此同时检查正在进行的排版。
            let candidates: BTreeSet<_> = self
                .progress
                .images
                .iter()
                .copied()
                .chain(self.work.keys().copied())
                .collect();
            if let Some(trace) = &mut trace {
                trace.add_count(Counter::ImageCandidates, candidates.len());
            }
            for i in candidates {
                if self.progress.hidden[i] {
                    continue;
                }
                if let Some(trace) = &mut trace {
                    trace.add_count(Counter::ImageChecked, 1);
                }
                let affected = self.blocks[i].block.uses_any(loaded)
                    || self
                        .work
                        .get(&i)
                        .is_some_and(|(_, work)| work.uses_any(loaded));
                if affected {
                    if let Some(trace) = &mut trace {
                        trace.add_count(Counter::ImageAffected, 1);
                    }
                    if let Some((_, work)) = self.work.remove(&i) {
                        memo_refs_changed |= !work.memo_keys().is_empty();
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
        if let Some(trace) = &mut trace {
            trace.mark(Phase::ResumeInvalidate);
        }
        // 只检查新保留范围内的块，滚到已释放的内容时加入待办；不扫描全文找候选。
        if let Some(near) = &near {
            for i in self.near_blocks(near) {
                if !self.progress.hidden[i]
                    && !self.virtual_tocs.contains_key(&i)
                    && self.blocks[i].block.is_shed()
                {
                    self.stale.resize(self.blocks.len(), false);
                    self.stale[i] = true;
                    self.progress.queue(i);
                }
            }
        }
        let old_near = std::mem::replace(&mut self.near, near);
        if self.stop_offscreen && !self.full_layout_requested {
            let abandoned: Vec<_> = self
                .work
                .keys()
                .copied()
                .filter(|&i| {
                    Some(i) != self.progress.idle_work
                        && self.near.as_ref().is_some_and(|near| {
                            !near.holds(i, self.tops[i], self.blocks[i].block.height)
                        })
                })
                .collect();
            for i in abandoned {
                if let Some((_, work)) = self.work.remove(&i) {
                    memo_refs_changed |= !work.memo_keys().is_empty();
                    discarded = true;
                }
                if self.unresolved.get(i).copied().unwrap_or(false) {
                    let height = self.blocks[i].block.height;
                    self.blocks[i].block = Arc::new(LaidBlock::new(
                        height,
                        Vec::new(),
                        Vec::new(),
                        "".into(),
                        0,
                        Box::default(),
                    ));
                    self.progress.images.remove(&i);
                }
                if let Some(diagnostics) = &mut app.preview.markdown.diagnostics {
                    diagnostics.record_work_resets(1);
                }
            }
        }
        let leaving = old_near.as_ref().map(|near| self.near_blocks(near));
        let raw = live_raw(
            app,
            parsed,
            live.filter(|live| self.progress.todo.contains(&live.block)),
        );
        let overview_on = app.layout.markdown_minimap.w > 0.0;
        let fit_mode = app.config.minimap_mode.unwrap_or_default() == winc_config::MinimapMode::Fit;
        let mut overview = std::mem::take(&mut app.preview.markdown.minimap);
        let rows = {
            let md = &app.preview.markdown;
            let top = md.scroll() - self.pad;
            (top, top + md.area.h)
        };
        // 前台补排与离屏预排使用同一内容锚点；大块本身变高时不能只按整块比例定位。
        let scroll = app.preview.markdown.scroll();
        let anchor = self
            .stop_offscreen
            .then(|| app.preview.markdown.layout_anchor(self))
            .flatten();
        let mut corrected_scroll = None;
        let visible = self.blocks_in(rows.0, rows.1);
        // 按需补排只是在校正估高；分栏源码没有实际移动时不能重置预览的阅读锚点。
        let split_sync = self
            .stop_offscreen
            .then(|| {
                let doc = app.editor.active()?;
                let old = app.preview.markdown.synced?;
                (doc.preview_mode() == winc_editor::PreviewMode::Split
                    && old.0 == doc.id
                    && crate::layout::drawn_scroll_line(old.1, app.fonts.line_height)
                        == crate::layout::drawn_scroll_line(doc.scroll_line, app.fonts.line_height)
                    && old.2 == self.height + self.pad * 2.0 - app.preview.markdown.area.h)
                    .then_some((doc.id, old.1))
            })
            .flatten();
        let numbers = key
            .headings
            .then(|| app.heading_numbers(parsed, self.source));
        let deadline = app.preview.markdown.catch_up.deadline();
        let mut completed = Vec::new();
        let mut drafted = false;
        let mut text_changed = false;
        let mut height_from = None;
        let mut chars_from = None;
        let wanted = with_cx(app, frame, key, |cx, env| {
            let mut idle_indices = idle
                .into_iter()
                .flat_map(|(indices, _)| indices.iter().copied());
            // 在 prepare 之后取基线。纯图片更新可能不增删任何排版缓存或其引用。
            let memo_len = cx.memo.len();
            if let Some(trace) = &mut trace {
                // 包含 with_cx 构造上下文与 prepare，块排版阶段从此处开始。
                trace.mark(Phase::ResumeSetup);
            }
            // 离屏工作片从上下文准备完成后计时；整帧准备成本仍由调度器的降频计入。
            // 前台续排继续沿用进入上下文之前取得的截止时刻。
            let deadline = idle.map_or(deadline, |(_, budget)| std::time::Instant::now() + budget);
            while !self.progress.todo.is_empty() {
                // 预排许可至少推进一个已经限制成本的单元；准备上下文也计入外层退避，
                // 不能因准备阶段用完预算而永远定时唤醒却没有进度。
                let selected = if idle.is_some() {
                    idle_indices.next()
                } else {
                    self.progress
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
                        .or_else(|| {
                            self.stop_offscreen
                                .then(|| {
                                    self.near.as_ref().and_then(|near| {
                                        self.progress
                                            .todo
                                            .range(self.blocks_in(near.rows.0, near.rows.1))
                                            .next()
                                            .copied()
                                    })
                                })
                                .flatten()
                        })
                        .or_else(|| {
                            (!self.stop_offscreen
                                || self.full_layout_requested
                                || self.near.is_none())
                            .then(|| self.progress.todo.first().copied())
                            .flatten()
                        })
                };
                let Some(i) = selected else { break };
                if idle.is_some() {
                    self.progress.idle_work = Some(i);
                }
                if let Some(trace) = &mut trace {
                    trace.add_count(Counter::BlockAttempts, 1);
                }
                let number = numbers.as_ref().and_then(|n| n.heading(i));
                let block = numbers
                    .as_ref()
                    .and_then(|n| n.contents(i))
                    .unwrap_or(&parsed.blocks[i]);
                let raw = raw.as_ref().filter(|raw| raw.block == i);
                cx.repeat = self.progress.repeats[i];
                if raw.is_none()
                    && !self.work.contains_key(&i)
                    && let Some(work) = if idle.is_some() {
                        winc_typeset::StagedBlock::for_idle(block)
                    } else {
                        winc_typeset::StagedBlock::new(block)
                    }
                {
                    self.work.insert(i, (self.blocks[i].hash, work));
                }
                let done = if let Some((_, work)) = self.work.get_mut(&i) {
                    cx.raw = None;
                    cx.cell = None;
                    work.advance(cx, block, key.width, env, deadline)
                } else {
                    Some(lay_block(cx, block, key.width, env, raw, number))
                };
                let Some(done) = done else {
                    // 保留有界分片的进度。偶发慢片由整帧耗时退避处理，不能因一次
                    // 冷字体测量或线程被抢占就永久放弃该块，导致缩略图一直缺失。
                    break;
                };
                let old = &self.blocks[i].block;
                text_changed |= old.text != done.text;
                memo_refs_changed |= old.memo != done.memo;
                if old.height.to_bits() != done.height.to_bits() {
                    height_from = Some(height_from.map_or(i, |first: usize| first.min(i)));
                    if let Ok(toc) = parsed.toc_blocks.binary_search(&i) {
                        self.toc[toc].height = done.height;
                    }
                }
                if old.chars != done.chars {
                    chars_from = Some(chars_from.map_or(i, |first: usize| first.min(i)));
                }
                self.progress.track_images(i, &done);
                self.blocks[i].block = Arc::new(done);
                if let Some((_, work)) = self.work.remove(&i) {
                    // advance 完成时已把键移入 done；旧块与 work 的重复引用计数也可能减少。
                    memo_refs_changed |=
                        !work.memo_keys().is_empty() || !self.blocks[i].block.memo.is_empty();
                }
                self.stale[i] = false;
                if self.unresolved.get(i).copied().unwrap_or(false) {
                    self.unresolved[i] = false;
                    self.progress.unresolved -= 1;
                }
                self.progress.todo.remove(&i);
                self.progress.idle_candidates.remove(&i);
                self.progress.idle_deferred.remove(&i);
                if self.progress.idle_work == Some(i) {
                    self.progress.idle_work = None;
                }
                completed.push(i);
                if std::time::Instant::now() >= deadline {
                    break;
                }
            }
            if let Some(trace) = &mut trace {
                trace.add_count(Counter::BlocksCompleted, completed.len());
                // 整个循环只取一次结束时钟，包含选块、续排、完整块提交与局部 TOC 更新。
                trace.mark(Phase::ResumeBlocks);
            }
            // 尺寸和字符数分别失效；同尺寸图片更新或恢复绘制项不重算未变的全文索引。
            self.update_positions(height_from, chars_from);
            // 在检查待办和释放绘制项前同步内容锚点与保留范围，不能按旧坐标
            // 回收仍在阅读的块，或把远处内容误判为需要连续补排的窗口内容。
            if !completed.is_empty()
                && let Some(y) = anchor.and_then(|anchor| anchor.scroll(self))
            {
                self.shift_near(y - scroll);
                corrected_scroll = Some(y);
            }
            if let Some(trace) = &mut trace {
                trace.add_count(
                    Counter::HeightSuffix,
                    height_from.map_or(0, |first| self.blocks.len() - first),
                );
                trace.add_count(
                    Counter::CharsSuffix,
                    chars_from.map_or(0, |first| self.blocks.len() - first),
                );
            }
            if !completed.is_empty() {
                // 即使尺寸、字符数相同，换行、字形与原文映射仍可能变化。
                self.caret.set(None);
            }
            if height_from.is_some() {
                // 上方块变矮后，原来屏外的已释放块可能进入视口。把它们加入下一帧，
                // 否则排版条件相同会直接复用布局，留下不会再补齐的空白。
                if let Some(near) = &self.near {
                    for i in self.near_blocks(near) {
                        if !self.progress.hidden[i]
                            && !self.virtual_tocs.contains_key(&i)
                            && self.blocks[i].block.is_shed()
                        {
                            self.stale.resize(self.blocks.len(), false);
                            self.stale[i] = true;
                            self.progress.queue(i);
                        }
                    }
                }
            }
            if let Some(trace) = &mut trace {
                trace.mark(Phase::ResumePositions);
            }
            // 上方块校正后，草稿也应裁剪补偿后的视口，不能沿用校正前的内容坐标。
            let delta = corrected_scroll.map_or(0.0, |y| y - scroll);
            let draft_rows = (rows.0 + delta, rows.1 + delta);
            for (&i, (_, work)) in &self.work {
                if idle.is_none() && self.unresolved.get(i).copied().unwrap_or(false) {
                    let old = &self.blocks[i].block;
                    let top = self.tops[i];
                    let draft = work.preview(old.height, draft_rows.0 - top, draft_rows.1 - top);
                    drafted |= !old.items.is_empty() || !draft.items.is_empty();
                    memo_refs_changed |= old.memo != draft.memo;
                    self.progress.track_images(i, &draft);
                    self.blocks[i].block = Arc::new(draft);
                    if let Some(trace) = &mut trace {
                        trace.add_count(Counter::DraftBlocks, 1);
                    }
                }
            }
            if let Some(trace) = &mut trace {
                trace.mark(Phase::ResumeDrafts);
            }
            // 完整块在释放绘制项之前更新摘要；同高度更新仅替换本帧完成的槽位。
            if !completed.is_empty() && overview_on {
                let rebuilt =
                    overview.update(self, parsed, &completed, height_from, cx.frame, fit_mode);
                if let Some(trace) = &mut trace {
                    trace.add_count(Counter::MinimapUpdates, 1);
                    trace.add_count(Counter::MinimapRebuilds, usize::from(rebuilt));
                }
            }
            if let Some(trace) = &mut trace {
                trace.mark(Phase::ResumeMinimap);
            }
            // 已离开保留范围的旧块，以及本帧在屏外刚完成的块，沿用原有释放策略。
            for i in leaving
                .into_iter()
                .flatten()
                .chain(completed.iter().copied())
            {
                let block = &self.blocks[i].block;
                if self.near.as_ref().is_some_and(|near| {
                    !near.holds(i, self.tops[i], block.height)
                        && !self.progress.hidden[i]
                        && live.is_none_or(|live| live.block != i)
                        && !self.stale.get(i).copied().unwrap_or(false)
                        && !block.is_shed()
                }) {
                    memo_refs_changed |= !block.memo.is_empty();
                    self.blocks[i].block = Arc::new(block.shed());
                    discarded = true;
                    if let Some(trace) = &mut trace {
                        trace.add_count(Counter::ShedBlocks, 1);
                    }
                }
            }
            if let Some(trace) = &mut trace {
                trace.mark(Phase::ResumeShed);
            }
            // 保留原有清理规则；缓存与引用均未变化时，清理结果也不会变，避免全文扫描。
            if (discarded || !completed.is_empty())
                && (memo_refs_changed || cx.memo.len() != memo_len)
            {
                let used = self
                    .blocks
                    .iter()
                    .map(|entry| &*entry.block.memo)
                    .chain(self.work.values().map(|(_, work)| work.memo_keys()));
                if self.near.is_some() {
                    cx.memo.keep_only(used);
                } else {
                    cx.memo.sweep(used);
                }
                if let Some(trace) = &mut trace {
                    trace.add_count(Counter::MemoCleanups, 1);
                }
            }
            if let Some(trace) = &mut trace {
                trace.mark(Phase::ResumeMemo);
            }
            std::mem::take(&mut cx.wanted)
        });
        app.preview.markdown.minimap = overview;
        if let Some(y) = corrected_scroll {
            app.preview.markdown.set_scroll(y);
            app.trace_find_reflow("estimate_correction", scroll, y);
        }
        if height_from.is_some()
            && let Some((id, line)) = split_sync
        {
            app.preview.markdown.synced = Some((
                id,
                line,
                self.height + self.pad * 2.0 - app.preview.markdown.area.h,
            ));
        }
        if text_changed {
            app.preview.markdown.find_doc = None;
            app.preview.markdown.selection = None;
        }
        if let Some(trace) = &mut trace {
            // 请求函数可能发现已有槽位直接返回；这里统计调用次数，不代表新启动的后台任务。
            trace.add_count(Counter::ImageRequests, wanted.len());
        }
        for (path, url) in wanted {
            app.request_markdown_image(&path, &url);
        }
        if self.progress.todo.is_empty() {
            self.stale.clear();
        }
        if self.progress.unresolved == 0 {
            self.unresolved.clear();
            self.full_layout_requested = false;
        }
        app.preview.markdown.catch_up.pending = self.pending();
        if let Some(mut trace) = trace {
            trace.mark(Phase::ResumeFinalize);
            if let Some(diagnostics) = &mut app.preview.markdown.diagnostics {
                diagnostics.record_phases(trace);
            }
        }
        !completed.is_empty() || drafted
    }

    pub(super) fn update_positions(
        &mut self,
        height_from: Option<usize>,
        chars_from: Option<usize>,
    ) {
        if let Some(first) = height_from {
            let mut y = if first == 0 {
                0.0
            } else {
                self.tops[first - 1] + self.blocks[first - 1].block.height
            };
            // 维持全量排版的浮点加法顺序，不能统一给旧坐标加高度差。
            for i in first..self.blocks.len() {
                y += self.progress.gaps[i];
                self.tops[i] = y;
                y += self.blocks[i].block.height;
            }
            self.height = y;
        }
        if let Some(first) = chars_from {
            let mut chars = if first == 0 {
                0
            } else {
                self.starts[first - 1] + self.blocks[first - 1].block.chars
            };
            for i in first..self.blocks.len() {
                self.starts[i] = chars;
                chars += self.blocks[i].block.chars;
            }
            self.chars = chars;
        }
    }
}
