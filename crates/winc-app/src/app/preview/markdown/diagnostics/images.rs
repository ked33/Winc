//! 图片后台任务的匿名诊断。与布局会话独立，加载结束不等于整篇文档的图片已显示。
//! 只有启用时才创建任务票据；关闭或重置后，旧任务在阶段边界停止诊断计时。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{
    CpuDelta, CpuSample, Log, SUMMARY_INTERVAL, cpu_sample, milliseconds, optional_milliseconds,
};

static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);
static NEXT_ACTIVITY: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Load,
    Draw,
}

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Download,
    Network,
    ReadDecode,
    Render,
}

/// 开始后台任务前创建，只在诊断启用时存在。
pub(crate) struct Ticket {
    epoch: u64,
    enabled: Arc<AtomicBool>,
    queued: Instant,
    kind: Kind,
}

impl Ticket {
    pub(crate) fn start(self) -> Option<Box<Sample>> {
        if !self.enabled.load(Ordering::Relaxed) {
            return None;
        }
        Some(Box::new(Sample {
            epoch: self.epoch,
            enabled: self.enabled,
            kind: self.kind,
            queue: self.queued.elapsed(),
            download: None,
            network: None,
            read_decode: None,
            render: None,
            cache_hit: None,
            network_attempt: false,
        }))
    }
}

/// 随后台结果返回；未执行或取消的阶段保持 `None`，不会被记成零耗时。
pub(crate) struct Sample {
    epoch: u64,
    enabled: Arc<AtomicBool>,
    kind: Kind,
    queue: Duration,
    download: Option<Duration>,
    network: Option<Duration>,
    read_decode: Option<Duration>,
    render: Option<Duration>,
    cache_hit: Option<bool>,
    network_attempt: bool,
}

impl Sample {
    pub(crate) fn clock(&self) -> Option<Instant> {
        self.enabled.load(Ordering::Relaxed).then(Instant::now)
    }

    pub(crate) fn finish_stage(&mut self, stage: Stage, started: Option<Instant>) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let elapsed = started.map(|started| started.elapsed());
        match stage {
            Stage::Download => self.download = elapsed,
            Stage::Network => self.network = elapsed,
            Stage::ReadDecode => self.read_decode = elapsed,
            Stage::Render => self.render = elapsed,
        }
    }

    pub(crate) fn cache_checked(&mut self, hit: bool) {
        if self.enabled.load(Ordering::Relaxed) {
            self.cache_hit = Some(hit);
        }
    }

    pub(crate) fn network_started(&mut self) {
        if self.enabled.load(Ordering::Relaxed) {
            self.network_attempt = true;
        }
    }
}

#[derive(Default)]
struct Timing {
    samples: u64,
    wall: Duration,
    max: Duration,
}

impl Timing {
    fn add(&mut self, elapsed: Option<Duration>) {
        if let Some(elapsed) = elapsed {
            self.samples += 1;
            self.wall += elapsed;
            self.max = self.max.max(elapsed);
        }
    }

    fn fields(&self, name: &str) -> String {
        let (wall, max) = if self.samples == 0 {
            ("unknown".to_owned(), "unknown".to_owned())
        } else {
            (
                format!("{:.3}", milliseconds(self.wall)),
                format!("{:.3}", milliseconds(self.max)),
            )
        };
        format!(
            "{name}_samples={} {name}_wall_ms={wall} {name}_max_ms={max}",
            self.samples
        )
    }
}

struct Activity {
    id: u64,
    image_version: u64,
    started: Instant,
    reported: Instant,
    cpu: CpuSample,
    logical_processors: Option<usize>,
    load_requested: u64,
    draw_requested: u64,
    load_ok: u64,
    load_failed: u64,
    draw_ok: u64,
    draw_failed: u64,
    inflight: u64,
    peak_inflight: u64,
    discarded: u64,
    cache_hits: u64,
    cache_checks: u64,
    network_attempts: u64,
    load_queue: Timing,
    draw_queue: Timing,
    download: Timing,
    network: Timing,
    read_decode: Timing,
    render: Timing,
}

impl Activity {
    fn new(image_version: u64, now: Instant) -> Self {
        Self {
            id: NEXT_ACTIVITY.fetch_add(1, Ordering::Relaxed),
            image_version,
            started: now,
            reported: now,
            cpu: cpu_sample(),
            logical_processors: std::thread::available_parallelism().ok().map(usize::from),
            load_requested: 0,
            draw_requested: 0,
            load_ok: 0,
            load_failed: 0,
            draw_ok: 0,
            draw_failed: 0,
            inflight: 0,
            peak_inflight: 0,
            discarded: 0,
            cache_hits: 0,
            cache_checks: 0,
            network_attempts: 0,
            load_queue: Timing::default(),
            draw_queue: Timing::default(),
            download: Timing::default(),
            network: Timing::default(),
            read_decode: Timing::default(),
            render: Timing::default(),
        }
    }
}

pub(crate) struct ImageDiagnostics {
    log: Log,
    epoch: u64,
    enabled: Arc<AtomicBool>,
    activity: Option<Activity>,
}

impl ImageDiagnostics {
    pub(crate) fn sync(slot: &mut Option<Self>, enabled: Option<bool>) {
        if enabled == Some(true) {
            slot.get_or_insert_with(|| Self {
                log: Log::new(),
                epoch: NEXT_EPOCH.fetch_add(1, Ordering::Relaxed),
                enabled: Arc::new(AtomicBool::new(true)),
                activity: None,
            });
        } else if let Some(mut diagnostics) = slot.take() {
            // true → false 的转换仅收尾一次；关闭之后不再取时钟或写盘。
            diagnostics.cancel("disabled");
        }
    }

    pub(crate) fn reset(&mut self) {
        self.cancel("images-reset");
        self.epoch = NEXT_EPOCH.fetch_add(1, Ordering::Relaxed);
        self.enabled = Arc::new(AtomicBool::new(true));
    }

    fn cancel(&mut self, reason: &'static str) {
        self.enabled.store(false, Ordering::Relaxed);
        if self.activity.is_some() {
            self.report(Instant::now(), "image_cancel", reason);
        }
        self.activity = None;
    }

    pub(crate) fn request(&mut self, kind: Kind, image_version: u64) -> Ticket {
        let now = Instant::now();
        let activity = self
            .activity
            .get_or_insert_with(|| Activity::new(image_version, now));
        match kind {
            Kind::Load => activity.load_requested += 1,
            Kind::Draw => activity.draw_requested += 1,
        }
        activity.inflight += 1;
        activity.peak_inflight = activity.peak_inflight.max(activity.inflight);
        Ticket {
            epoch: self.epoch,
            enabled: Arc::clone(&self.enabled),
            queued: now,
            kind,
        }
    }

    pub(crate) fn finish(&mut self, sample: Option<Box<Sample>>, ok: bool, applied: bool) {
        let Some(sample) = sample
            .filter(|sample| sample.epoch == self.epoch && sample.enabled.load(Ordering::Relaxed))
        else {
            return;
        };
        let Some(activity) = &mut self.activity else {
            return;
        };
        activity.inflight = activity.inflight.saturating_sub(1);
        activity.discarded += u64::from(!applied);
        match (sample.kind, ok) {
            (Kind::Load, true) => activity.load_ok += 1,
            (Kind::Load, false) => activity.load_failed += 1,
            (Kind::Draw, true) => activity.draw_ok += 1,
            (Kind::Draw, false) => activity.draw_failed += 1,
        }
        match sample.kind {
            Kind::Load => activity.load_queue.add(Some(sample.queue)),
            Kind::Draw => activity.draw_queue.add(Some(sample.queue)),
        }
        if let Some(hit) = sample.cache_hit {
            activity.cache_checks += 1;
            activity.cache_hits += u64::from(hit);
        }
        activity.network_attempts += u64::from(sample.network_attempt);
        activity.download.add(sample.download);
        activity.network.add(sample.network);
        activity.read_decode.add(sample.read_decode);
        activity.render.add(sample.render);
    }

    /// 每批结果处理后调用；idle 只代表已跟踪任务清空，稍后绘制仍可能请求像素或新图片。
    pub(crate) fn poll(&mut self) {
        let Some(activity) = &self.activity else {
            return;
        };
        let now = Instant::now();
        if activity.inflight == 0 {
            self.report(now, "image_complete", "tracked-tasks-idle");
            self.activity = None;
        } else if now.duration_since(activity.reported) >= SUMMARY_INTERVAL {
            self.report(now, "image_summary", "-");
            if let Some(activity) = &mut self.activity {
                activity.reported = now;
            }
        }
    }

    fn report(&mut self, now: Instant, event: &str, reason: &str) {
        if self.log.failed {
            return;
        }
        let Some(a) = &self.activity else { return };
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let cpu = CpuDelta::between(Some(a.cpu), cpu_sample());
        let cpu_ms = optional_milliseconds(cpu.process);
        let ui_cpu_ms = optional_milliseconds(cpu.ui_thread);
        let background_cpu_ms = optional_milliseconds(cpu.background);
        let cpu_sample_wall = optional_milliseconds(cpu.wall);
        let cpu_percent = cpu.percent(cpu.process, a.logical_processors);
        let ui_cpu_percent = cpu.percent(cpu.ui_thread, a.logical_processors);
        let background_cpu_percent = cpu.percent(cpu.background, a.logical_processors);
        let processors = a
            .logical_processors
            .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
        let line = format!(
            "schema=2 unix_ms={unix_ms} pid={} event={event} reason={reason} image_activity={} image_epoch={} image_version={} wall_ms={:.3} \
             process_cpu_ms={cpu_ms} process_cpu_avg_percent={cpu_percent} logical_processors={processors} process_cpu_sample_wall_ms={cpu_sample_wall} \
             ui_thread_cpu_ms={ui_cpu_ms} ui_thread_cpu_avg_percent={ui_cpu_percent} background_cpu_ms={background_cpu_ms} background_cpu_avg_percent={background_cpu_percent} \
             load_requested={} load_ok={} load_failed={} draw_requested={} draw_ok={} draw_failed={} inflight={} peak_inflight={} discarded={} \
             cache_checks={} cache_hits={} network_attempts={} {} {} {} {} {} {}\n",
            std::process::id(),
            a.id,
            self.epoch,
            a.image_version,
            milliseconds(now.duration_since(a.started)),
            a.load_requested,
            a.load_ok,
            a.load_failed,
            a.draw_requested,
            a.draw_ok,
            a.draw_failed,
            a.inflight,
            a.peak_inflight,
            a.discarded,
            a.cache_checks,
            a.cache_hits,
            a.network_attempts,
            a.load_queue.fields("load_queue"),
            a.draw_queue.fields("draw_queue"),
            a.download.fields("download"),
            a.network.fields("network"),
            a.read_decode.fields("read_decode"),
            a.render.fields("render"),
        );
        self.log.write_line(&line);
    }
}

impl Drop for ImageDiagnostics {
    fn drop(&mut self) {
        self.enabled.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> ImageDiagnostics {
        let mut slot = None;
        ImageDiagnostics::sync(&mut slot, Some(true));
        let mut diagnostics = slot.unwrap();
        // 单元测试只观察状态，不触及用户日志。
        diagnostics.log.failed = true;
        diagnostics
    }

    #[test]
    fn old_tickets_stop_at_stage_boundaries_and_cannot_enter_new_activity() {
        let mut diagnostics = enabled();
        let ticket = diagnostics.request(Kind::Load, 1);
        let mut sample = ticket.start().unwrap();
        let started = sample.clock();
        diagnostics.reset();
        assert!(sample.clock().is_none());
        sample.finish_stage(Stage::ReadDecode, started);
        assert!(sample.read_decode.is_none());
        let next = diagnostics.request(Kind::Draw, 2);
        diagnostics.finish(Some(sample), true, true);
        let activity = diagnostics.activity.as_ref().unwrap();
        assert_eq!(activity.inflight, 1);
        assert_eq!(activity.load_ok, 0);
        diagnostics.finish(next.start(), false, false);
        let activity = diagnostics.activity.as_ref().unwrap();
        assert_eq!(activity.inflight, 0);
        assert_eq!(activity.draw_failed, 1);
        assert_eq!(activity.discarded, 1);
    }

    #[test]
    fn disabling_revokes_queued_work_and_does_not_reuse_its_epoch() {
        let mut slot = Some(enabled());
        let old = slot.as_mut().unwrap().request(Kind::Load, 1);
        let epoch = old.epoch;
        ImageDiagnostics::sync(&mut slot, Some(false));
        assert!(slot.is_none());
        assert!(old.start().is_none());
        ImageDiagnostics::sync(&mut slot, Some(true));
        assert_ne!(slot.as_ref().unwrap().epoch, epoch);
        assert!(slot.as_ref().unwrap().activity.is_none());
    }

    #[test]
    fn load_and_draw_results_keep_missing_stage_times_unknown() {
        let mut diagnostics = enabled();
        let mut load = diagnostics.request(Kind::Load, 3).start().unwrap();
        load.cache_checked(true);
        load.download = Some(Duration::from_millis(3));
        load.read_decode = Some(Duration::from_millis(7));
        diagnostics.finish(Some(load), true, true);
        let draw = diagnostics.request(Kind::Draw, 3).start();
        diagnostics.finish(draw, false, true);
        let activity = diagnostics.activity.as_ref().unwrap();
        assert_eq!(
            (activity.load_ok, activity.draw_failed, activity.inflight),
            (1, 1, 0)
        );
        assert_eq!(
            (
                activity.cache_checks,
                activity.cache_hits,
                activity.network_attempts
            ),
            (1, 1, 0)
        );
        assert_eq!(activity.download.samples, 1);
        assert_eq!(activity.read_decode.wall, Duration::from_millis(7));
        assert_eq!(
            activity.network.fields("network"),
            "network_samples=0 network_wall_ms=unknown network_max_ms=unknown"
        );
        assert_eq!(
            activity.render.fields("render"),
            "render_samples=0 render_wall_ms=unknown render_max_ms=unknown"
        );
    }
}
