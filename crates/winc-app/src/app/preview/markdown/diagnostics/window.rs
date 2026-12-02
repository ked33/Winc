//! 整个窗口独立的一份帧统计，布局会话完成后仍继续记录。每秒汇总后重置区间计数，
//! 窗格的布局/图片日志则是各会话累计值，两者不能直接相加。入口状态只是快照，不是重绘原因。
//! 不创建定时器或请求重绘；活动结束、隐藏、关闭开关及销毁时补写尚未报告的完整帧。

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{
    CPU_PERCENT_MIN_WALL, CpuDelta, CpuSample, Log, SUMMARY_INTERVAL, Wall, cpu_sample,
    milliseconds, optional_milliseconds,
};

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// 帧入口处观察到的状态；各项可能同时为真，不能视为互斥的重绘原因。
#[derive(Clone, Copy, Default)]
pub(crate) struct Snapshot {
    pub(crate) dirty: bool,
    pub(crate) animating: bool,
    pub(crate) layout_pending: bool,
    pub(crate) tracked_images_pending: bool,
}

impl Snapshot {
    fn busy(self) -> bool {
        self.animating || self.layout_pending || self.tracked_images_pending
    }
}

pub(crate) struct WindowDiagnostics {
    id: u64,
    ui_thread: ThreadId,
    logical_processors: Option<usize>,
    log: Log,
    interval: Option<Interval>,
    frame: Option<Frame>,
    busy: bool,
}

struct Frame {
    started: Instant,
    prepare: Option<Duration>,
    snapshot: Snapshot,
    synchronous: bool,
}

struct Interval {
    started: Instant,
    cpu: Option<CpuSample>,
    stats: Stats,
}

#[derive(Default)]
struct Stats {
    frames: u64,
    frame: Wall,
    prepare: Wall,
    setup: Wall,
    paint: Wall,
    present: Wall,
    draw_attempts: u64,
    painted: u64,
    presented: u64,
    setup_failed: u64,
    present_failed: u64,
    no_renderer: u64,
    dirty: u64,
    animating: u64,
    layout_pending: u64,
    tracked_images_pending: u64,
    synchronous: u64,
}

impl WindowDiagnostics {
    pub(crate) fn sync(slot: &mut Option<Self>, enabled: Option<bool>) {
        if enabled == Some(true) {
            slot.get_or_insert_with(|| Self::new(Log::new()));
        } else if let Some(mut diagnostics) = slot.take() {
            diagnostics.flush("disabled");
        }
    }

    fn new(log: Log) -> Self {
        Self {
            id: NEXT_WINDOW.fetch_add(1, Ordering::Relaxed),
            ui_thread: std::thread::current().id(),
            logical_processors: std::thread::available_parallelism().ok().map(usize::from),
            log,
            interval: None,
            frame: None,
            busy: false,
        }
    }

    pub(crate) fn begin_frame(&mut self, snapshot: Snapshot) {
        self.begin_frame_at(snapshot, Instant::now());
    }

    fn begin_frame_at(&mut self, snapshot: Snapshot, now: Instant) {
        self.interval.get_or_insert_with(|| Interval {
            started: now,
            cpu: (!self.log.failed).then(cpu_sample),
            stats: Stats::default(),
        });
        self.busy |= snapshot.busy();
        self.frame = Some(Frame {
            started: now,
            prepare: None,
            snapshot,
            synchronous: false,
        });
    }

    /// `paint_now` 在共用 prepare 路径之后补充标记，不重新开始计时。
    pub(crate) fn mark_synchronous(&mut self) {
        if let Some(frame) = &mut self.frame {
            frame.synchronous = true;
        }
    }

    pub(crate) fn end_prepare(&mut self) {
        self.end_prepare_at(Instant::now());
    }

    fn end_prepare_at(&mut self, now: Instant) {
        if let Some(frame) = &mut self.frame {
            frame
                .prepare
                .get_or_insert_with(|| now.saturating_duration_since(frame.started));
        }
    }

    pub(crate) fn end_frame(&mut self, timings: Option<cpui_render::DrawTimings>) {
        self.end_frame_at(Instant::now(), timings);
    }

    fn end_frame_at(&mut self, now: Instant, timings: Option<cpui_render::DrawTimings>) {
        let (Some(frame), Some(interval)) = (self.frame.take(), &mut self.interval) else {
            return;
        };
        let stats = &mut interval.stats;
        stats.frames += 1;
        stats
            .frame
            .add(now.saturating_duration_since(frame.started));
        if let Some(prepare) = frame.prepare {
            stats.prepare.add(prepare);
        }
        stats.dirty += u64::from(frame.snapshot.dirty);
        stats.animating += u64::from(frame.snapshot.animating);
        stats.layout_pending += u64::from(frame.snapshot.layout_pending);
        stats.tracked_images_pending += u64::from(frame.snapshot.tracked_images_pending);
        stats.synchronous += u64::from(frame.synchronous);
        if let Some(timings) = timings {
            stats.draw_attempts += 1;
            stats.setup.add(timings.setup_wall);
            if timings.painted {
                stats.painted += 1;
                stats.paint.add(timings.paint_wall);
                stats.present.add(timings.present_wall);
                stats.presented += u64::from(timings.presented);
                stats.present_failed += u64::from(!timings.presented);
            } else {
                stats.setup_failed += 1;
            }
        } else {
            stats.no_renderer += 1;
        }
        if now.saturating_duration_since(interval.started) >= SUMMARY_INTERVAL {
            self.report(now, "window_summary", "interval", false);
        }
    }

    /// 正常帧的全部收尾及下一帧安排结束后调用；失败并等待重试的帧不调用。
    pub(crate) fn finish_activity(&mut self, snapshot: Snapshot) {
        if snapshot.busy() {
            self.busy = true;
        } else if !snapshot.dirty && self.busy {
            self.flush("activity-idle");
        }
    }

    /// 只报告尚未写出的完整帧；重复关闭、隐藏或销毁不会再取 CPU 或写盘。
    pub(crate) fn flush(&mut self, reason: &'static str) {
        if self
            .interval
            .as_ref()
            .is_some_and(|interval| interval.stats.frames > 0)
        {
            self.report(Instant::now(), "window_tail", reason, true);
        }
        self.interval = None;
        self.frame = None;
        self.busy = false;
    }

    fn report(&mut self, now: Instant, event: &str, reason: &str, finish: bool) {
        let Some(interval) = &mut self.interval else {
            return;
        };
        if interval.stats.frames == 0 {
            return;
        }
        if self.log.failed {
            interval.stats = Stats::default();
            interval.started = now;
            interval.cpu = None;
            return;
        }
        // 窗口通常在 UI 线程销毁；若在其他线程 Drop，不把该线程误当作 UI 线程计数。
        let sampled = (std::thread::current().id() == self.ui_thread).then(cpu_sample);
        let cpu = sampled.map_or_else(CpuDelta::default, |end| {
            CpuDelta::between(interval.cpu, end)
        });
        let stats = &interval.stats;
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let line = format!(
            "schema=3 unix_ms={unix_ms} pid={} window={} event={event} reason={reason} scope=interval interval_wall_ms={:.3} \
             cpu_percent_min_wall_ms={} process_cpu_ms={} process_cpu_avg_percent={} ui_thread_cpu_ms={} ui_thread_cpu_avg_percent={} background_cpu_ms={} background_cpu_avg_percent={} logical_processors={} process_cpu_sample_wall_ms={} \
             frames={} frame_wall_ms={:.3} frame_max_ms={:.3} prepare_wall_ms={:.3} prepare_max_ms={:.3} renderer_setup_wall_ms={:.3} renderer_setup_max_ms={:.3} paint_wall_ms={:.3} paint_max_ms={:.3} present_wall_ms={:.3} present_max_ms={:.3} \
             draw_attempts={} painted={} presented={} setup_failures={} present_failures={} no_renderer={} state_dirty_frames={} state_animating_frames={} state_layout_pending_frames={} state_tracked_images_pending_frames={} synchronous_frames={}\n",
            std::process::id(),
            self.id,
            milliseconds(now.saturating_duration_since(interval.started)),
            CPU_PERCENT_MIN_WALL.as_millis(),
            optional_milliseconds(cpu.process),
            cpu.percent(cpu.process, self.logical_processors),
            optional_milliseconds(cpu.ui_thread),
            cpu.percent(cpu.ui_thread, self.logical_processors),
            optional_milliseconds(cpu.background),
            cpu.percent(cpu.background, self.logical_processors),
            self.logical_processors
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string()),
            optional_milliseconds(cpu.wall),
            stats.frames,
            milliseconds(stats.frame.total),
            milliseconds(stats.frame.max),
            milliseconds(stats.prepare.total),
            milliseconds(stats.prepare.max),
            milliseconds(stats.setup.total),
            milliseconds(stats.setup.max),
            milliseconds(stats.paint.total),
            milliseconds(stats.paint.max),
            milliseconds(stats.present.total),
            milliseconds(stats.present.max),
            stats.draw_attempts,
            stats.painted,
            stats.presented,
            stats.setup_failed,
            stats.present_failed,
            stats.no_renderer,
            stats.dirty,
            stats.animating,
            stats.layout_pending,
            stats.tracked_images_pending,
            stats.synchronous,
        );
        self.log.write_line(&line);
        interval.stats = Stats::default();
        interval.started = now;
        interval.cpu = if finish { None } else { sampled };
    }
}

impl Drop for WindowDiagnostics {
    fn drop(&mut self) {
        self.flush("destroyed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Output {
        dir: PathBuf,
        path: PathBuf,
    }

    impl Output {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "winc-window-diagnostics-{}-{stamp}-{}",
                std::process::id(),
                NEXT_WINDOW.fetch_add(1, Ordering::Relaxed),
            ));
            std::fs::create_dir(&dir).unwrap();
            Self {
                path: dir.join("preview.log"),
                dir,
            }
        }

        fn diagnostics(&self) -> WindowDiagnostics {
            WindowDiagnostics::new(Log {
                path: self.path.clone(),
                fallback: self.path.clone(),
                failed: false,
            })
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.path).unwrap()
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn drawn() -> cpui_render::DrawTimings {
        cpui_render::DrawTimings {
            setup_wall: Duration::from_millis(2),
            paint_wall: Duration::from_millis(5),
            present_wall: Duration::from_millis(3),
            painted: true,
            presented: true,
        }
    }

    #[test]
    fn window_intervals_continue_without_layout_work_and_flush_the_last_short_interval() {
        let output = Output::new();
        let mut diagnostics = output.diagnostics();
        let at = Instant::now();
        for offset in [0, 1000] {
            let frame = at + Duration::from_millis(offset);
            diagnostics.begin_frame_at(
                Snapshot {
                    dirty: true,
                    tracked_images_pending: true,
                    ..Snapshot::default()
                },
                frame,
            );
            diagnostics.end_prepare_at(frame + Duration::from_millis(4));
            diagnostics.end_frame_at(frame + Duration::from_millis(20), Some(drawn()));
            if offset == 0 {
                assert!(!output.path.exists());
            }
        }
        let first = output.text();
        assert_eq!(first.lines().count(), 1);
        assert!(first.contains("event=window_summary "));
        assert!(first.contains("scope=interval "));
        assert!(first.contains("frames=2 frame_wall_ms=40.000 "));
        assert!(
            first.contains("state_layout_pending_frames=0 state_tracked_images_pending_frames=2 ")
        );
        assert!(first.contains("prepare_wall_ms=8.000 "));

        let frame = at + Duration::from_millis(1100);
        diagnostics.begin_frame_at(Snapshot::default(), frame);
        diagnostics.mark_synchronous();
        diagnostics.end_prepare_at(frame + Duration::from_millis(1));
        diagnostics.end_frame_at(frame + Duration::from_millis(10), Some(drawn()));
        assert_eq!(output.text(), first, "不足一秒不写新的周期汇总");
        diagnostics.finish_activity(Snapshot::default());
        let text = output.text();
        assert_eq!(text.lines().count(), 2);
        let last = text.lines().last().unwrap();
        assert!(last.contains("event=window_tail reason=activity-idle "));
        assert!(
            last.contains("frames=1 frame_wall_ms=10.000 "),
            "区间计数不能再次包含上次汇总"
        );
        assert!(last.contains("synchronous_frames=1"));
        diagnostics.finish_activity(Snapshot::default());
        drop(diagnostics);
        assert_eq!(output.text(), text, "尾段与Drop不得重复报告");
    }

    #[test]
    fn disabling_and_destroying_flush_once_and_failure_frames_stay_distinct() {
        let output = Output::new();
        let mut diagnostics = output.diagnostics();
        let at = Instant::now();
        for (offset, timings) in [
            (0, None),
            (
                20,
                Some(cpui_render::DrawTimings {
                    setup_wall: Duration::from_millis(4),
                    ..cpui_render::DrawTimings::default()
                }),
            ),
            (
                40,
                Some(cpui_render::DrawTimings {
                    presented: false,
                    ..drawn()
                }),
            ),
        ] {
            let frame = at + Duration::from_millis(offset);
            diagnostics.begin_frame_at(Snapshot::default(), frame);
            diagnostics.end_frame_at(frame + Duration::from_millis(10), timings);
        }
        let mut slot = Some(diagnostics);
        WindowDiagnostics::sync(&mut slot, Some(false));
        assert!(slot.is_none());
        let text = output.text();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("event=window_tail reason=disabled "));
        assert!(text.contains("draw_attempts=2 painted=1 presented=0 setup_failures=1 present_failures=1 no_renderer=1 "));
        for enabled in [None, Some(false)] {
            WindowDiagnostics::sync(&mut slot, enabled);
            assert!(slot.is_none());
        }
        assert_eq!(output.text(), text);

        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame_at(Snapshot::default(), at);
        diagnostics.end_frame_at(at + Duration::from_millis(10), Some(drawn()));
        drop(diagnostics);
        assert_eq!(output.text().lines().count(), 2);
        assert!(
            output
                .text()
                .lines()
                .last()
                .unwrap()
                .contains("reason=destroyed ")
        );
    }

    #[test]
    fn failed_logs_skip_cpu_sampling_and_never_create_a_file() {
        let output = Output::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.log.failed = true;
        let at = Instant::now();
        diagnostics.begin_frame_at(Snapshot::default(), at);
        assert!(diagnostics.interval.as_ref().unwrap().cpu.is_none());
        diagnostics.end_frame_at(at + SUMMARY_INTERVAL, Some(drawn()));
        assert!(diagnostics.interval.as_ref().unwrap().cpu.is_none());
        drop(diagnostics);
        assert!(!output.path.exists());
    }
}
