//! 图片后台任务的匿名诊断。与布局会话独立，加载结束不等于整篇文档的图片已显示。
//! 只有启用时才创建任务票据；关闭或重置后，旧任务在阶段边界停止诊断计时。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{
    CPU_PERCENT_MIN_WALL, CpuDelta, CpuSample, Log, SUMMARY_INTERVAL, cpu_sample,
    current_thread_cpu_time, milliseconds, optional_milliseconds,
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
    CommandPrepare,
    NetworkSpawn,
    NetworkWait,
    ReadDecode,
    Render,
}

/// 固定类别，不保留命令行、地址、路径或系统错误原文。
#[derive(Clone, Copy)]
pub(crate) enum DownloadFailure {
    MissingParent,
    CachePrepare,
    Spawn,
    Wait,
    Exit,
    Commit,
}

const FAILURE_NAMES: [&str; 6] = [
    "missing_parent",
    "cache_prepare",
    "spawn",
    "wait",
    "exit",
    "commit",
];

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
            worker_started: current_thread_cpu_time(),
            worker_cpu: None,
            download: None,
            network: None,
            command_prepare: None,
            network_spawn: None,
            network_wait: None,
            read_decode: None,
            render: None,
            cache_hit: None,
            network_attempt: false,
            exit_code: None,
            failure: None,
        }))
    }
}

/// 随后台结果返回；未执行或取消的阶段保持 `None`，不会被记成零耗时。
pub(crate) struct Sample {
    epoch: u64,
    enabled: Arc<AtomicBool>,
    kind: Kind,
    queue: Duration,
    worker_started: Option<Duration>,
    worker_cpu: Option<Duration>,
    download: Option<Duration>,
    network: Option<Duration>,
    command_prepare: Option<Duration>,
    network_spawn: Option<Duration>,
    network_wait: Option<Duration>,
    read_decode: Option<Duration>,
    render: Option<Duration>,
    cache_hit: Option<bool>,
    network_attempt: bool,
    /// 外层 None 表示没有退出结果；内层 None 表示进程没有数字退出码。
    exit_code: Option<Option<i32>>,
    failure: Option<DownloadFailure>,
}

impl Sample {
    pub(crate) fn active(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub(crate) fn clock(&self) -> Option<Instant> {
        self.active().then(Instant::now)
    }

    /// 与 `Ticket::start` 在同一工作线程上调用；不含 curl 子进程和解码器辅助线程。
    pub(crate) fn finish_worker(&mut self) {
        self.finish_worker_with(current_thread_cpu_time);
    }

    fn finish_worker_with(&mut self, read: impl FnOnce() -> Option<Duration>) {
        if self.active() {
            self.worker_cpu = self
                .worker_started
                .zip(read())
                .and_then(|(started, finished)| finished.checked_sub(started));
        }
    }

    pub(crate) fn finish_stage(&mut self, stage: Stage, started: Option<Instant>) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let elapsed = started.map(|started| started.elapsed());
        match stage {
            Stage::Download => self.download = elapsed,
            Stage::Network => self.network = elapsed,
            Stage::CommandPrepare => self.command_prepare = elapsed,
            Stage::NetworkSpawn => self.network_spawn = elapsed,
            Stage::NetworkWait => self.network_wait = elapsed,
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

    pub(crate) fn exited(&mut self, code: Option<i32>) {
        if self.active() {
            self.exit_code = Some(code);
        }
    }

    pub(crate) fn download_failed(&mut self, failure: DownloadFailure) {
        if self.active() {
            self.failure = Some(failure);
        }
    }
}

#[derive(Default)]
struct WorkerCpu {
    samples: u64,
    unknown: u64,
    total: Duration,
}

impl WorkerCpu {
    fn add(&mut self, cpu: Option<Duration>) {
        if let Some(cpu) = cpu {
            self.samples += 1;
            self.total += cpu;
        } else {
            self.unknown += 1;
        }
    }

    fn fields(&self, name: &str) -> String {
        let total = optional_milliseconds((self.samples > 0).then_some(self.total));
        format!(
            "{name}_samples={} {name}_unknown={} {name}_partial={} {name}_ms={total}",
            self.samples,
            self.unknown,
            self.samples > 0 && self.unknown > 0
        )
    }
}

/// 最多保留 32 种数字退出码；Windows 的较大退出码也保留，超出的不同值归入 other。
#[derive(Default)]
struct DownloadResults {
    exits: BTreeMap<i32, u64>,
    other: u64,
    no_code: u64,
    failures: [u64; 6],
}

impl DownloadResults {
    fn add(&mut self, sample: &Sample) {
        if let Some(code) = sample.exit_code {
            match code {
                Some(code) => {
                    if let Some(count) = self.exits.get_mut(&code) {
                        *count += 1;
                    } else if self.exits.len() < 32 {
                        self.exits.insert(code, 1);
                    } else {
                        self.other += 1;
                    }
                }
                None => self.no_code += 1,
            }
        }
        if let Some(failure) = sample.failure {
            self.failures[failure as usize] += 1;
        }
    }

    fn fields(&self) -> String {
        let codes: Vec<_> = self
            .exits
            .iter()
            .map(|(code, count)| format!("{code}:{count}"))
            .collect();
        let codes = if codes.is_empty() {
            "none".to_owned()
        } else {
            codes.join(",")
        };
        let failures = FAILURE_NAMES
            .iter()
            .zip(self.failures)
            .map(|(name, count)| format!("download_{name}_failures={count}"))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "curl_exit_codes={codes} curl_exit_other={} curl_exit_no_code={} {failures}",
            self.other, self.no_code
        )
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
    load_worker_cpu: WorkerCpu,
    draw_worker_cpu: WorkerCpu,
    download_results: DownloadResults,
    load_queue: Timing,
    draw_queue: Timing,
    download: Timing,
    network: Timing,
    command_prepare: Timing,
    network_spawn: Timing,
    network_wait: Timing,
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
            load_worker_cpu: WorkerCpu::default(),
            draw_worker_cpu: WorkerCpu::default(),
            download_results: DownloadResults::default(),
            load_queue: Timing::default(),
            draw_queue: Timing::default(),
            download: Timing::default(),
            network: Timing::default(),
            command_prepare: Timing::default(),
            network_spawn: Timing::default(),
            network_wait: Timing::default(),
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
    pub(crate) fn has_inflight(&self) -> bool {
        self.activity
            .as_ref()
            .is_some_and(|activity| activity.inflight > 0)
    }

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
            Kind::Load => {
                activity.load_queue.add(Some(sample.queue));
                activity.load_worker_cpu.add(sample.worker_cpu);
            }
            Kind::Draw => {
                activity.draw_queue.add(Some(sample.queue));
                activity.draw_worker_cpu.add(sample.worker_cpu);
            }
        }
        if let Some(hit) = sample.cache_hit {
            activity.cache_checks += 1;
            activity.cache_hits += u64::from(hit);
        }
        activity.network_attempts += u64::from(sample.network_attempt);
        activity.download_results.add(&sample);
        activity.download.add(sample.download);
        activity.network.add(sample.network);
        activity.command_prepare.add(sample.command_prepare);
        activity.network_spawn.add(sample.network_spawn);
        activity.network_wait.add(sample.network_wait);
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
        let cpu_percent_min_wall = CPU_PERCENT_MIN_WALL.as_millis();
        let line = format!(
            "schema=3 unix_ms={unix_ms} pid={} event={event} reason={reason} image_activity={} image_epoch={} image_version={} wall_ms={:.3} cpu_percent_min_wall_ms={cpu_percent_min_wall} \
             process_cpu_ms={cpu_ms} process_cpu_avg_percent={cpu_percent} logical_processors={processors} process_cpu_sample_wall_ms={cpu_sample_wall} \
             ui_thread_cpu_ms={ui_cpu_ms} ui_thread_cpu_avg_percent={ui_cpu_percent} background_cpu_ms={background_cpu_ms} background_cpu_avg_percent={background_cpu_percent} \
             load_requested={} load_ok={} load_failed={} draw_requested={} draw_ok={} draw_failed={} inflight={} peak_inflight={} discarded={} \
             cache_checks={} cache_hits={} network_attempts={} {} {} {} {} {} {} {} {} {} {} {} {}\n",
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
            a.load_worker_cpu.fields("load_worker_cpu"),
            a.draw_worker_cpu.fields("draw_worker_cpu"),
            a.download_results.fields(),
            a.load_queue.fields("load_queue"),
            a.draw_queue.fields("draw_queue"),
            a.download.fields("download"),
            a.network.fields("network"),
            a.command_prepare.fields("command_prepare"),
            a.network_spawn.fields("network_spawn"),
            a.network_wait.fields("network_wait"),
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

    #[test]
    fn worker_cpu_keeps_unknown_and_cancellation_separate_from_zero() {
        let mut diagnostics = enabled();
        let mut load = diagnostics.request(Kind::Load, 4).start().unwrap();
        load.worker_started = Some(Duration::from_millis(10));
        load.finish_worker_with(|| Some(Duration::from_millis(16)));
        diagnostics.finish(Some(load), true, true);

        let mut missing = diagnostics.request(Kind::Load, 4).start().unwrap();
        missing.worker_started = None;
        missing.finish_worker_with(|| Some(Duration::from_millis(20)));
        diagnostics.finish(Some(missing), false, true);
        let activity = diagnostics.activity.as_ref().unwrap();
        assert_eq!(
            activity.load_worker_cpu.fields("load_worker_cpu"),
            "load_worker_cpu_samples=1 load_worker_cpu_unknown=1 load_worker_cpu_partial=true load_worker_cpu_ms=6.000"
        );
        assert_eq!(
            activity.draw_worker_cpu.fields("draw_worker_cpu"),
            "draw_worker_cpu_samples=0 draw_worker_cpu_unknown=0 draw_worker_cpu_partial=false draw_worker_cpu_ms=unknown"
        );

        let mut draw = diagnostics.request(Kind::Draw, 4).start().unwrap();
        draw.worker_started = Some(Duration::from_millis(20));
        draw.finish_worker_with(|| Some(Duration::from_millis(10)));
        assert!(draw.worker_cpu.is_none(), "倒退的累计 CPU 不能截成零");
        diagnostics.reset();
        draw.finish_worker_with(|| panic!("取消后不能再调用线程 CPU API"));
        assert!(draw.worker_cpu.is_none());
    }

    #[test]
    fn download_results_keep_exit_numbers_and_failure_classes_bounded() {
        let mut diagnostics = enabled();
        for (code, failure) in [
            (Some(Some(60)), Some(DownloadFailure::Exit)),
            (Some(Some(60)), Some(DownloadFailure::Exit)),
            (None, Some(DownloadFailure::Spawn)),
            (None, Some(DownloadFailure::Wait)),
            (Some(Some(0)), Some(DownloadFailure::Commit)),
            (Some(None), Some(DownloadFailure::Exit)),
            (None, Some(DownloadFailure::CachePrepare)),
            (None, Some(DownloadFailure::MissingParent)),
        ] {
            let mut sample = diagnostics.request(Kind::Load, 5).start().unwrap();
            if let Some(code) = code {
                sample.exited(code);
            }
            if let Some(failure) = failure {
                sample.download_failed(failure);
            }
            diagnostics.finish(Some(sample), false, true);
        }
        let results = &diagnostics.activity.as_ref().unwrap().download_results;
        assert_eq!(results.exits.get(&60), Some(&2));
        assert_eq!(results.exits.get(&0), Some(&1));
        assert_eq!(results.no_code, 1);
        assert_eq!(results.failures, [1, 1, 1, 1, 3, 1]);

        for code in 300..340 {
            let mut sample = diagnostics.request(Kind::Load, 5).start().unwrap();
            sample.exited(Some(code));
            diagnostics.finish(Some(sample), false, true);
        }
        let results = &diagnostics.activity.as_ref().unwrap().download_results;
        assert_eq!(results.exits.len(), 32);
        assert_eq!(
            results.exits.get(&300),
            Some(&1),
            "保留 Windows 较大的数字退出码"
        );
        assert_eq!(results.other, 10);

        let mut cancelled = diagnostics.request(Kind::Load, 5).start().unwrap();
        diagnostics.reset();
        cancelled.exited(Some(28));
        cancelled.download_failed(DownloadFailure::Exit);
        assert!(cancelled.exit_code.is_none() && cancelled.failure.is_none());
    }
}
