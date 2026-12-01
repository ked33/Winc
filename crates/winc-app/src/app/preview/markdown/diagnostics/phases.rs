//! 仅在诊断开启时构造的分段计时。固定数组在本地聚合，不在块或绘制项循环里取时钟。

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::milliseconds;

/// 各调用内部互不重叠的连续区间；`Resume*`、`Minimap*` 嵌套在预览绘制内，不能跨层相加。
#[derive(Clone, Copy)]
pub(crate) enum Phase {
    ResumeInvalidate,
    ResumeSetup,
    ResumeBlocks,
    ResumePositions,
    ResumeDrafts,
    ResumeMinimap,
    ResumeShed,
    ResumeMemo,
    ResumeFinalize,
    PreviewPrepare,
    PreviewResolve,
    PreviewRestore,
    PreviewBody,
    PreviewControls,
    PreviewImages,
    PreviewDecorations,
    PreviewLinks,
    PreviewToc,
    PreviewMinimap,
    PreviewScrollbar,
    MinimapFitPrepare,
    MinimapFitBlit,
    MinimapFixedDraw,
}

const PHASE_NAMES: [&str; Phase::MinimapFixedDraw as usize + 1] = [
    "resume_invalidate",
    "resume_setup",
    "resume_blocks",
    "resume_positions",
    "resume_drafts",
    "resume_minimap",
    "resume_shed",
    "resume_memo",
    "resume_finalize",
    "preview_prepare",
    "preview_resolve",
    "preview_restore",
    "preview_body",
    "preview_controls",
    "preview_images",
    "preview_decorations",
    "preview_links",
    "preview_toc",
    "preview_minimap",
    "preview_scrollbar",
    "minimap_fit_prepare",
    "minimap_fit_blit",
    "minimap_fixed_draw",
];

/// 从现有集合长度或循环取得的工作量；仅诊断开启时累计，不增加全文遍历。
#[derive(Clone, Copy)]
pub(crate) enum Counter {
    ImageCandidates,
    ImageChecked,
    ImageAffected,
    BlockAttempts,
    BlocksCompleted,
    HeightSuffix,
    CharsSuffix,
    DraftBlocks,
    MinimapUpdates,
    MinimapRebuilds,
    ShedBlocks,
    MemoCleanups,
    ImageRequests,
    TocEnabled,
    FitReuses,
    FitDeferred,
    FitRebuilds,
    FitFullBuilds,
    FitPartialBuilds,
    FitRows,
    FixedDraws,
}

const COUNTER_NAMES: [&str; Counter::FixedDraws as usize + 1] = [
    "resume_image_candidates",
    "resume_image_checked",
    "resume_image_affected",
    "resume_block_attempts",
    "resume_blocks_completed",
    "resume_height_suffix",
    "resume_chars_suffix",
    "resume_draft_blocks",
    "resume_minimap_updates",
    "resume_minimap_rebuilds",
    "resume_shed_blocks",
    "resume_memo_cleanups",
    "resume_image_requests",
    "preview_toc_enabled",
    "minimap_fit_reuses",
    "minimap_fit_deferred",
    "minimap_fit_rebuilds",
    "minimap_fit_full_builds",
    "minimap_fit_partial_builds",
    "minimap_fit_rows",
    "minimap_fixed_draws",
];

#[derive(Clone, Copy, Default)]
struct Metric {
    samples: u64,
    wall: Duration,
    max: Duration,
}

/// 一个调用、一帧或一个会话的聚合；最大值始终按单次阶段计算。
#[derive(Default)]
pub(super) struct Totals {
    phases: [Metric; PHASE_NAMES.len()],
    counters: [u64; COUNTER_NAMES.len()],
}

impl Totals {
    pub(super) fn merge(&mut self, other: Self) {
        for (target, sample) in self.phases.iter_mut().zip(other.phases) {
            target.samples = target.samples.saturating_add(sample.samples);
            target.wall = target.wall.saturating_add(sample.wall);
            target.max = target.max.max(sample.max);
        }
        for (target, sample) in self.counters.iter_mut().zip(other.counters) {
            *target = target.saturating_add(sample);
        }
    }

    /// 只在原有汇总写盘时格式化，不逐帧创建字符串。
    pub(super) fn append_to(&self, line: &mut String) {
        for (name, metric) in PHASE_NAMES.iter().zip(&self.phases) {
            let _ = write!(
                line,
                " {name}_samples={} {name}_wall_ms={:.3} {name}_max_ms={:.3}",
                metric.samples,
                milliseconds(metric.wall),
                milliseconds(metric.max),
            );
        }
        for (name, count) in COUNTER_NAMES.iter().zip(self.counters) {
            let _ = write!(line, " {name}={count}");
        }
    }
}

/// 调用方必须在诊断 `Option::map` 内创建，且每个 `mark` 都由同一开关门控。
pub(crate) struct Trace {
    last: Instant,
    pub(super) totals: Totals,
}

impl Trace {
    pub(crate) fn new() -> Self {
        Self::new_at(Instant::now())
    }

    pub(super) fn new_at(now: Instant) -> Self {
        Self {
            last: now,
            totals: Totals::default(),
        }
    }

    /// 结算上一个边界至此处的区间。每个固定边界只读一次时钟。
    pub(crate) fn mark(&mut self, phase: Phase) {
        self.mark_at(phase, Instant::now());
    }

    pub(super) fn mark_at(&mut self, phase: Phase, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        let metric = &mut self.totals.phases[phase as usize];
        metric.samples = metric.samples.saturating_add(1);
        metric.wall = metric.wall.saturating_add(elapsed);
        metric.max = metric.max.max(elapsed);
    }

    pub(crate) fn add_count(&mut self, counter: Counter, count: usize) {
        let value = &mut self.totals.counters[counter as usize];
        *value = value.saturating_add(count as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregation_keeps_per_call_max_and_distinguishes_unsampled_from_zero() {
        let at = Instant::now();
        let mut totals = Totals::default();
        for millis in [2, 5] {
            let mut trace = Trace::new_at(at);
            trace.mark_at(Phase::ResumeBlocks, at + Duration::from_millis(millis));
            trace.mark_at(Phase::ResumeMemo, at + Duration::from_millis(millis));
            trace.add_count(Counter::BlockAttempts, 3);
            totals.merge(trace.totals);
        }
        let mut line = String::new();
        totals.append_to(&mut line);
        assert!(line.contains(
            " resume_blocks_samples=2 resume_blocks_wall_ms=7.000 resume_blocks_max_ms=5.000"
        ));
        assert!(
            line.contains(
                " resume_memo_samples=2 resume_memo_wall_ms=0.000 resume_memo_max_ms=0.000"
            )
        );
        assert!(
            line.contains(
                " preview_toc_samples=0 preview_toc_wall_ms=0.000 preview_toc_max_ms=0.000"
            )
        );
        assert!(line.contains(" resume_block_attempts=6 "));
    }

    #[test]
    fn fit_work_counters_keep_build_kinds_and_recomputed_rows_separate() {
        let at = Instant::now();
        let mut totals = Totals::default();
        for (full, partial, rows, deferred) in [
            (1, 0, 800, false),
            (0, 1, 12, false),
            (0, 1, 30, false),
            (0, 0, 0, false),
            (0, 0, 0, true),
        ] {
            let mut trace = Trace::new_at(at);
            trace.add_count(Counter::FitFullBuilds, full);
            trace.add_count(Counter::FitPartialBuilds, partial);
            trace.add_count(Counter::FitRows, rows);
            trace.add_count(Counter::FitRebuilds, full + partial);
            trace.add_count(
                Counter::FitReuses,
                usize::from(full + partial == 0 && !deferred),
            );
            trace.add_count(Counter::FitDeferred, usize::from(deferred));
            totals.merge(trace.totals);
        }
        let mut line = String::new();
        totals.append_to(&mut line);
        for expected in [
            "minimap_fit_full_builds=1",
            "minimap_fit_partial_builds=2",
            "minimap_fit_rows=842",
            "minimap_fit_rebuilds=3",
            "minimap_fit_reuses=1",
            "minimap_fit_deferred=1",
        ] {
            assert!(line.split_whitespace().any(|field| field == expected));
        }
    }
}
