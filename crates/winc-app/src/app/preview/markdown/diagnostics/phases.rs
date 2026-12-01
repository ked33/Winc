//! 仅在诊断开启时构造的分段计时。固定数组在本地聚合，不在块或绘制项循环里取时钟。

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::milliseconds;

/// 同层连续区间互不重叠；`Prepare*` 嵌套在 `PreviewPrepare`，不能与父层相加。
/// `Resume*`、`Minimap*` 也分别嵌套在预览排版与缩略图绘制内。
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
    PrepareEntry,
    PrepareBackground,
    PrepareParse,
    PrepareOutline,
    PrepareGeometry,
    PrepareCaret,
    PreparePlace,
    PrepareNear,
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
    "prepare_entry",
    "prepare_background",
    "prepare_parse",
    "prepare_outline",
    "prepare_geometry",
    "prepare_caret",
    "prepare_place",
    "prepare_near",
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
    PrepareParseChanges,
    PrepareOutlineAligns,
    PrepareLiveLeaves,
    PreparePlaceHolds,
    PreparePrefillSkippedPixels,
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
    "prepare_parse_changes",
    "prepare_outline_aligns",
    "prepare_live_leaves",
    "prepare_place_holds",
    "prepare_prefill_skipped_pixels",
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
    detail_last: Instant,
    pub(super) totals: Totals,
}

impl Trace {
    pub(crate) fn new() -> Self {
        Self::new_at(Instant::now())
    }

    pub(super) fn new_at(now: Instant) -> Self {
        Self {
            last: now,
            detail_last: now,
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
        self.detail_last = now;
        self.record(phase, elapsed);
    }

    /// 记录父区间内连续的子段，保留父游标；不额外分配一份 Trace 或聚合数组。
    pub(crate) fn mark_detail(&mut self, phase: Phase) {
        self.mark_detail_at(phase, Instant::now());
    }

    pub(super) fn mark_detail_at(&mut self, phase: Phase, now: Instant) {
        let elapsed = now.saturating_duration_since(self.detail_last);
        self.detail_last = now;
        self.record(phase, elapsed);
    }

    /// 末子段和父区间共用一个结束时刻，随后两游标同时进入下一父区间。
    pub(crate) fn finish_detail(&mut self, detail: Phase, parent: Phase) {
        self.finish_detail_at(detail, parent, Instant::now());
    }

    pub(super) fn finish_detail_at(&mut self, detail: Phase, parent: Phase, now: Instant) {
        self.mark_detail_at(detail, now);
        self.mark_at(parent, now);
    }

    fn record(&mut self, phase: Phase, elapsed: Duration) {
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

    const PREPARE_DETAILS: [(Phase, &str); 8] = [
        (Phase::PrepareEntry, "prepare_entry"),
        (Phase::PrepareBackground, "prepare_background"),
        (Phase::PrepareParse, "prepare_parse"),
        (Phase::PrepareOutline, "prepare_outline"),
        (Phase::PrepareGeometry, "prepare_geometry"),
        (Phase::PrepareCaret, "prepare_caret"),
        (Phase::PreparePlace, "prepare_place"),
        (Phase::PrepareNear, "prepare_near"),
    ];

    fn prepare_at(trace: &mut Trace, start: Instant, millis: [u64; 8]) -> Instant {
        let mut at = start;
        for (i, ((phase, _), millis)) in PREPARE_DETAILS.into_iter().zip(millis).enumerate() {
            at += Duration::from_millis(millis);
            if i + 1 == PREPARE_DETAILS.len() {
                trace.finish_detail_at(phase, Phase::PreviewPrepare, at);
            } else {
                trace.mark_detail_at(phase, at);
            }
        }
        at
    }

    #[test]
    fn eight_prepare_details_partition_the_parent_and_preserve_zero_samples() {
        let at = Instant::now();
        let mut trace = Trace::new_at(at);
        let millis = [1, 2, 0, 3, 4, 5, 6, 10];
        let end = prepare_at(&mut trace, at, millis);
        assert_eq!(end.duration_since(at), Duration::from_millis(31));
        let parent = trace.totals.phases[Phase::PreviewPrepare as usize];
        assert_eq!(parent.samples, 1);
        assert_eq!(parent.wall, Duration::from_millis(31));
        assert_eq!(parent.max, parent.wall);
        let mut sum = Duration::ZERO;
        for ((phase, _), millis) in PREPARE_DETAILS.into_iter().zip(millis) {
            let sample = trace.totals.phases[phase as usize];
            assert_eq!(sample.samples, 1);
            assert_eq!(sample.wall, Duration::from_millis(millis));
            assert_eq!(sample.max, sample.wall);
            sum += sample.wall;
        }
        assert_eq!(sum, parent.wall);
        trace.mark_at(Phase::PreviewResolve, end + Duration::from_millis(4));
        let resolve = trace.totals.phases[Phase::PreviewResolve as usize];
        assert_eq!(
            (resolve.samples, resolve.wall),
            (1, Duration::from_millis(4))
        );

        let mut line = String::new();
        trace.totals.append_to(&mut line);
        for ((_, name), millis) in PREPARE_DETAILS.into_iter().zip(millis) {
            assert!(line.contains(&format!(
                " {name}_samples=1 {name}_wall_ms={millis}.000 {name}_max_ms={millis}.000"
            )));
        }
        assert!(line.contains(
            " preview_prepare_samples=1 preview_prepare_wall_ms=31.000 preview_prepare_max_ms=31.000"
        ));
        assert!(line.contains(
            " preview_body_samples=0 preview_body_wall_ms=0.000 preview_body_max_ms=0.000"
        ));
    }

    #[test]
    fn ordinary_marks_reset_detail_cursor_between_repeated_parent_intervals() {
        let at = Instant::now();
        let mut trace = Trace::new_at(at);
        trace.mark_at(Phase::PreviewBody, at + Duration::from_millis(5));
        let first = prepare_at(&mut trace, at + Duration::from_millis(5), [1; 8]);
        trace.mark_at(Phase::PreviewResolve, first + Duration::from_millis(3));
        let second = prepare_at(&mut trace, first + Duration::from_millis(3), [2; 8]);
        trace.mark_at(Phase::PreviewResolve, second + Duration::from_millis(4));

        let parent = trace.totals.phases[Phase::PreviewPrepare as usize];
        assert_eq!(parent.samples, 2);
        assert_eq!(parent.wall, Duration::from_millis(24));
        assert_eq!(parent.max, Duration::from_millis(16));
        for (phase, _) in PREPARE_DETAILS {
            let detail = trace.totals.phases[phase as usize];
            assert_eq!(detail.samples, 2);
            assert_eq!(detail.wall, Duration::from_millis(3));
            assert_eq!(detail.max, Duration::from_millis(2));
        }
        let resolve = trace.totals.phases[Phase::PreviewResolve as usize];
        assert_eq!(resolve.samples, 2);
        assert_eq!(resolve.wall, Duration::from_millis(7));
        assert_eq!(resolve.max, Duration::from_millis(4));
    }

    #[test]
    fn merged_prepare_maxima_remain_per_call_and_counters_serialize_by_name() {
        let at = Instant::now();
        let mut totals = Totals::default();
        for (millis, counts) in [
            ([7, 1, 0, 0, 0, 0, 0, 0], [1, 2, 3, 4, 100]),
            ([1, 7, 0, 0, 0, 0, 0, 0], [2, 3, 4, 5, 200]),
        ] {
            let mut trace = Trace::new_at(at);
            prepare_at(&mut trace, at, millis);
            for (counter, count) in [
                Counter::PrepareParseChanges,
                Counter::PrepareOutlineAligns,
                Counter::PrepareLiveLeaves,
                Counter::PreparePlaceHolds,
                Counter::PreparePrefillSkippedPixels,
            ]
            .into_iter()
            .zip(counts)
            {
                trace.add_count(counter, count);
            }
            totals.merge(trace.totals);
        }
        let parent = totals.phases[Phase::PreviewPrepare as usize];
        assert_eq!(parent.samples, 2);
        assert_eq!(parent.wall, Duration::from_millis(16));
        assert_eq!(parent.max, Duration::from_millis(8));
        let wall: Duration = PREPARE_DETAILS
            .iter()
            .map(|(phase, _)| totals.phases[*phase as usize].wall)
            .sum();
        let maxima: Duration = PREPARE_DETAILS
            .iter()
            .map(|(phase, _)| totals.phases[*phase as usize].max)
            .sum();
        assert_eq!(wall, parent.wall);
        assert_eq!(maxima, Duration::from_millis(14));
        assert!(
            maxima > parent.max,
            "不同调用里的子段峰值不能相加当作父峰值"
        );
        let mut line = String::new();
        totals.append_to(&mut line);
        for expected in [
            "prepare_parse_changes=3",
            "prepare_outline_aligns=5",
            "prepare_live_leaves=7",
            "prepare_place_holds=9",
            "prepare_prefill_skipped_pixels=300",
        ] {
            assert!(line.split_whitespace().any(|field| field == expected));
        }
        assert!(line.contains(
            " prepare_background_samples=2 prepare_background_wall_ms=8.000 prepare_background_max_ms=7.000"
        ));
        assert!(line.contains(
            " prepare_parse_samples=2 prepare_parse_wall_ms=0.000 prepare_parse_max_ms=0.000"
        ));
    }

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
