//! 按需启用的 Markdown 预览诊断。调用方用 `Option<Diagnostics>` 门控入口，关闭时不取时钟、
//! 不累计指标、不分配诊断状态，也不访问日志文件。这里只记录计数和耗时，不记录文档路径、
//! 正文、图片 URL 或解析结果的内存地址。
//!
//! `layout_wall` 和 `frame_wall` 都是所包围调用的经过时间，包含线程被抢占、同步等待等，
//! 不是进程或线程的 CPU 使用时间。Windows 的 `process_cpu` 与 `ui_thread_cpu` 分别来自
//! 进程和当前 UI 线程的内核态与用户态 CPU 时间；`background_cpu` 是同一采样区间的两者差。
//! 只在会话开始和写日志时成对查询，并使用与查询配对的时钟。三种百分比均按本进程可用的
//! 逻辑处理器数归一化，表示机器容量占比，不能当作 Markdown 独占成本或任务管理器瞬时值。
//! CPU 采样区间不足 250 ms 时百分比记为 unknown，保留原始 CPU 时间与采样区间。
//! CPUI 0.4.2 以首次绘制回调进入和最后一次回调退出划分渲染耗时。回调之间的时间计入绘制。
//! 每秒最多追加一条进度汇总，完成和取消另记一条；不逐帧写盘，不主动 `sync_all`。
//! 低频的小行同步追加避免增加常驻线程，但慢磁盘仍可能延迟日志调用。

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::laid::Key;

pub(crate) mod images;
pub(crate) mod phases;
pub(crate) mod window;

const SUMMARY_INTERVAL: Duration = Duration::from_secs(1);
/// 避免系统 CPU 计数粒度放大短区间百分比；原始计数始终保留。
const CPU_PERCENT_MIN_WALL: Duration = Duration::from_millis(250);
const LOG_LIMIT: u64 = 1024 * 1024;
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// CPUI 绘制调用按界面回调边界划分的经过时间。
#[derive(Clone, Copy, Default)]
pub(crate) struct DrawTimings {
    pub(crate) setup_wall: Duration,
    pub(crate) paint_wall: Duration,
    pub(crate) present_wall: Duration,
    pub(crate) painted: bool,
    pub(crate) presented: bool,
}

/// 一次布局调用的结果；计数由调用方已有的布局状态提供，不在这里遍历全文。
#[derive(Default)]
pub(crate) struct LayoutSample {
    pub(crate) resumed: bool,
    pub(crate) rebuilt: bool,
    /// 本帧结束时已完成的槽位总数，包含复用块，不表示本帧新排的块数。
    pub(crate) ready_blocks: usize,
    pub(crate) remaining_blocks: usize,
    pub(crate) work_resets: usize,
    pub(crate) image_events: usize,
    /// 最近一次解析的实际耗时；每帧传同一值时只更新快照，不累计。
    pub(crate) parse_wall: Option<Duration>,
}

/// 仅在 `markdown_diagnostics == Some(true)` 时创建并保留。
pub(crate) struct Diagnostics {
    log: Log,
    session: Option<Session>,
    frame_started: Option<Instant>,
    frame_prepare: Option<Duration>,
    layout_started: Option<Instant>,
    pending_work_resets: u64,
    pending_phases: phases::Totals,
}

struct Session {
    id: u64,
    source: usize,
    key: Key,
    started: Instant,
    reported: Instant,
    total_blocks: usize,
    ready_blocks: usize,
    remaining_blocks: usize,
    layout_calls: u64,
    layout_wall: Duration,
    layout_max: Duration,
    parse_wall: Option<Duration>,
    cpu: Option<CpuSample>,
    logical_processors: Option<usize>,
    resumes: u64,
    rebuilds: u64,
    work_resets: u64,
    image_events: u64,
    frames: u64,
    frame_wall: Duration,
    frame_max: Duration,
    prepare: Wall,
    renderer_setup: Wall,
    paint: Wall,
    present: Wall,
    prepare_calls: u64,
    draw_attempts: u64,
    painted: u64,
    presented: u64,
    setup_failures: u64,
    present_failures: u64,
    phases: phases::Totals,
    complete: bool,
    finished: bool,
}

impl Diagnostics {
    /// 在设置刷新、预览重置或绘制开始处同步开关。关闭时立即释放诊断状态；`Drop` 不写日志。
    pub(crate) fn sync(slot: &mut Option<Self>, enabled: Option<bool>) {
        if enabled == Some(true) {
            slot.get_or_insert_with(|| Self {
                log: Log::new(),
                session: None,
                frame_started: None,
                frame_prepare: None,
                layout_started: None,
                pending_work_resets: 0,
                pending_phases: phases::Totals::default(),
            });
        } else if let Some(mut diagnostics) = slot.take() {
            diagnostics.cancel("disabled");
        }
    }

    /// 切换到预览时记录缓存结果；调用方仅传固定标签，不传文档标识或路径。
    ///
    /// 独立于布局会话，不读取 CPU、不采样耗时；`layout` 表示恢复了排版数据，后续仍须校验
    /// 排版条件。`cached_documents` 为恢复后仍留在后台缓存中的文档数。
    pub(crate) fn preview_cache(
        &mut self,
        outcome: &'static str,
        layout: bool,
        cached_documents: usize,
    ) {
        if self.log.failed || !matches!(outcome, "hit" | "miss" | "disabled") {
            return;
        }
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let line = format!(
            "schema=4 unix_ms={unix_ms} pid={} event=preview_cache outcome={outcome} layout_retained={layout} cached_documents={cached_documents}\n",
            std::process::id(),
        );
        self.log.write_line(&line);
    }

    /// 放在整帧绘制入口；即使本帧不需要重新排版，也能反映排版期间的绘制总成本。
    pub(crate) fn begin_frame(&mut self) {
        self.frame_started = Some(Instant::now());
        self.frame_prepare = None;
        self.pending_phases = phases::Totals::default();
    }

    /// 放在 prepare 结束处。本帧尚未建立布局会话时先保留样本，在帧结束时一起归入会话。
    pub(crate) fn end_prepare(&mut self) {
        self.end_prepare_at(Instant::now());
    }

    fn end_prepare_at(&mut self, now: Instant) {
        if self.frame_prepare.is_none() {
            self.frame_prepare = self
                .frame_started
                .map(|started| now.saturating_duration_since(started));
        }
    }

    /// 放在排版入口。解析结果或排版条件变化时先终止上一会话，日志只使用匿名会话序号。
    /// 已完成会话仅在 `work_expected` 时采新 CPU 基线，静止帧不查询 CPU。
    pub(crate) fn begin_layout(
        &mut self,
        source: usize,
        key: Key,
        total_blocks: usize,
        work_expected: bool,
    ) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.source != source || session.key != key)
        {
            self.cancel("source-or-key-changed");
        }
        let now = Instant::now();
        if work_expected
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.finished)
        {
            self.session = None;
        }
        self.session.get_or_insert_with(|| {
            Session::new(source, key, total_blocks, self.frame_started.unwrap_or(now))
        });
        self.layout_started = Some(now);
        self.pending_work_resets = 0;
    }

    /// 本次布局内部按实际失效数量记录进度丢弃，供图片更新等局部重置路径使用。
    pub(crate) fn record_work_resets(&mut self, count: usize) {
        self.pending_work_resets = self.pending_work_resets.saturating_add(count as u64);
    }

    /// 本地样本只归当前窗格；延至帧末合并，避免新会话替换丢失本帧的细分耗时。
    pub(crate) fn record_phases(&mut self, trace: phases::Trace) {
        if self.frame_started.is_some() {
            self.pending_phases.merge(trace.totals);
        }
    }

    /// 放在排版返回处；完成记录延至 `end_frame`，以便包含最后一帧的绘制耗时。
    pub(crate) fn end_layout(&mut self, sample: LayoutSample) {
        let Some(started) = self.layout_started.take() else {
            return;
        };
        let elapsed = started.elapsed();
        let work_resets =
            std::mem::take(&mut self.pending_work_resets).saturating_add(sample.work_resets as u64);
        let Some(session) = &mut self.session else {
            return;
        };
        if session.finished {
            if !sample.resumed
                && !sample.rebuilt
                && work_resets == 0
                && sample.image_events == 0
                && sample.remaining_blocks == 0
            {
                return;
            }
            // 同一 source/key 的图片刷新、重新进入视口或主动重排可以开始下一轮；普通静止
            // 帧仍沿用完成标记，避免每次绘制都写一条 complete。
            *session = Session::new(
                session.source,
                session.key,
                session.total_blocks,
                self.frame_started.unwrap_or(started),
            );
            // 这一轮直到布局结束才确认开始，无法补采布局前的进程 CPU；不能用事后基线把
            // 本轮已执行的工作错误记为 0，也不能为了这种情况在每个静止帧查询 CPU。
            session.cpu = None;
        }
        session.layout_calls = session.layout_calls.saturating_add(1);
        session.layout_wall = session.layout_wall.saturating_add(elapsed);
        session.layout_max = session.layout_max.max(elapsed);
        if let Some(parse_wall) = sample.parse_wall {
            session.parse_wall = Some(parse_wall);
        }
        session.resumes = session.resumes.saturating_add(u64::from(sample.resumed));
        session.rebuilds = session.rebuilds.saturating_add(u64::from(sample.rebuilt));
        session.work_resets = session.work_resets.saturating_add(work_resets);
        session.image_events = session
            .image_events
            .saturating_add(sample.image_events as u64);
        session.ready_blocks = sample.ready_blocks;
        session.remaining_blocks = sample.remaining_blocks;
        session.complete = sample.remaining_blocks == 0;
    }

    /// 放在整帧绘制结束处。先停止计时再写日志，汇总追加本身不计入这帧的 `frame_wall`。
    pub(crate) fn end_frame(&mut self, timings: Option<DrawTimings>) {
        self.end_frame_at(Instant::now(), timings);
    }

    fn end_frame_at(&mut self, now: Instant, timings: Option<DrawTimings>) {
        let frame = self
            .frame_started
            .take()
            .map(|started| now.saturating_duration_since(started));
        let prepare = self.frame_prepare.take();
        // 无会话、已完成会话或绘制失败也必须消费样本，不能串到后续图片更新会话。
        let phases = std::mem::take(&mut self.pending_phases);
        let Some(session) = &mut self.session else {
            return;
        };
        if session.finished {
            return;
        }
        session.phases.merge(phases);
        if let Some(elapsed) = frame {
            session.frames = session.frames.saturating_add(1);
            session.frame_wall = session.frame_wall.saturating_add(elapsed);
            session.frame_max = session.frame_max.max(elapsed);
        }
        if let Some(elapsed) = prepare {
            session.prepare_calls = session.prepare_calls.saturating_add(1);
            session.prepare.add(elapsed);
        }
        if let Some(timings) = timings {
            session.draw_attempts = session.draw_attempts.saturating_add(1);
            session.renderer_setup.add(timings.setup_wall);
            if timings.painted {
                session.painted = session.painted.saturating_add(1);
                session.paint.add(timings.paint_wall);
                session.present.add(timings.present_wall);
                if timings.presented {
                    session.presented = session.presented.saturating_add(1);
                } else {
                    session.present_failures = session.present_failures.saturating_add(1);
                }
            } else {
                session.setup_failures = session.setup_failures.saturating_add(1);
            }
        }
        if session.complete {
            self.log.record(session, now, "complete", "-");
            session.finished = true;
        } else if now.saturating_duration_since(session.reported) >= SUMMARY_INTERVAL {
            self.log.record(session, now, "summary", "-");
            session.reported = now;
        }
    }

    /// 切换文档、退出预览、关闭设置或重置排版时显式调用；原因只传固定标签，不传用户内容。
    pub(crate) fn cancel(&mut self, reason: &'static str) {
        self.layout_started = None;
        self.pending_work_resets = 0;
        // 丢弃被打断帧的局部样本；新 draw 的准备仍在本地 Trace，稍后归入新会话。
        self.pending_phases = phases::Totals::default();
        if let Some(session) = self.session.take()
            && !session.finished
        {
            self.log.record(&session, Instant::now(), "cancel", reason);
        }
    }
}

impl Session {
    fn new(source: usize, key: Key, total_blocks: usize, started: Instant) -> Self {
        Self {
            id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
            source,
            key,
            started,
            reported: started,
            total_blocks,
            ready_blocks: 0,
            remaining_blocks: total_blocks,
            layout_calls: 0,
            layout_wall: Duration::ZERO,
            layout_max: Duration::ZERO,
            parse_wall: None,
            cpu: Some(cpu_sample()),
            logical_processors: std::thread::available_parallelism().ok().map(usize::from),
            resumes: 0,
            rebuilds: 0,
            work_resets: 0,
            image_events: 0,
            frames: 0,
            frame_wall: Duration::ZERO,
            frame_max: Duration::ZERO,
            prepare: Wall::default(),
            renderer_setup: Wall::default(),
            paint: Wall::default(),
            present: Wall::default(),
            prepare_calls: 0,
            draw_attempts: 0,
            painted: 0,
            presented: 0,
            setup_failures: 0,
            present_failures: 0,
            phases: phases::Totals::default(),
            complete: false,
            finished: false,
        }
    }
}

#[derive(Default)]
struct Wall {
    total: Duration,
    max: Duration,
}

impl Wall {
    fn add(&mut self, elapsed: Duration) {
        self.total = self.total.saturating_add(elapsed);
        self.max = self.max.max(elapsed);
    }
}

#[derive(Clone, Copy)]
struct CpuSample {
    at: Instant,
    process: Option<Duration>,
    ui_thread: Option<Duration>,
}

#[derive(Default)]
struct CpuDelta {
    wall: Option<Duration>,
    process: Option<Duration>,
    ui_thread: Option<Duration>,
    background: Option<Duration>,
}

impl CpuDelta {
    fn between(started: Option<CpuSample>, current: CpuSample) -> Self {
        let Some(started) = started else {
            return Self::default();
        };
        let Some(wall) = current
            .at
            .checked_duration_since(started.at)
            .filter(|wall| !wall.is_zero())
        else {
            return Self::default();
        };
        let process = current
            .process
            .zip(started.process)
            .and_then(|(current, started)| current.checked_sub(started));
        let ui_thread = current
            .ui_thread
            .zip(started.ui_thread)
            .and_then(|(current, started)| current.checked_sub(started));
        Self {
            wall: Some(wall),
            process,
            ui_thread,
            // 系统采样并非同一条指令；计数异常或粒度误差使 UI 大于进程时标 unknown，
            // 不把负值截成 0 而误报没有后台成本。
            background: process
                .zip(ui_thread)
                .and_then(|(process, ui)| process.checked_sub(ui)),
        }
    }

    fn percent(&self, cpu: Option<Duration>, processors: Option<usize>) -> String {
        cpu.zip(self.wall)
            .zip(processors)
            .filter(|((_, wall), processors)| *wall >= CPU_PERCENT_MIN_WALL && *processors > 0)
            .map_or_else(
                || "unknown".to_owned(),
                |((cpu, wall), processors)| {
                    format!(
                        "{:.3}",
                        cpu.as_secs_f64() / wall.as_secs_f64() / processors as f64 * 100.0
                    )
                },
            )
    }
}

/// 有大小上限、支持临时目录回退的本地诊断日志。
pub(in crate::app) struct Log {
    path: PathBuf,
    fallback: PathBuf,
    failed: bool,
}

impl Log {
    fn new() -> Self {
        Self::for_file(
            winc_config::config_path().as_deref(),
            "markdown-preview.log",
        )
    }

    pub(in crate::app) fn for_file(config: Option<&Path>, name: &str) -> Self {
        let fallback = std::env::temp_dir().join("winc-diagnostics").join(name);
        let path = config
            .and_then(Path::parent)
            .map(|dir| dir.join("logs").join(name))
            .unwrap_or_else(|| fallback.clone());
        Self {
            path,
            fallback,
            failed: false,
        }
    }

    fn record(&mut self, session: &Session, now: Instant, event: &str, reason: &str) {
        if self.failed {
            return;
        }
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let wall = now.saturating_duration_since(session.started);
        let parse_wall = session.parse_wall.map_or_else(
            || "unknown".to_owned(),
            |wall| format!("{:.3}", milliseconds(wall)),
        );
        let cpu = CpuDelta::between(session.cpu, cpu_sample());
        let cpu_ms = optional_milliseconds(cpu.process);
        let ui_cpu_ms = optional_milliseconds(cpu.ui_thread);
        let background_cpu_ms = optional_milliseconds(cpu.background);
        let cpu_sample_wall = optional_milliseconds(cpu.wall);
        let cpu_percent = cpu.percent(cpu.process, session.logical_processors);
        let ui_cpu_percent = cpu.percent(cpu.ui_thread, session.logical_processors);
        let background_cpu_percent = cpu.percent(cpu.background, session.logical_processors);
        let processors = session
            .logical_processors
            .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
        let cpu_percent_min_wall = CPU_PERCENT_MIN_WALL.as_millis();
        let mut line = format!(
            "schema=4 unix_ms={unix_ms} pid={} session={} event={event} reason={reason} wall_ms={:.3} \
             process_cpu_ms={cpu_ms} process_cpu_avg_percent={cpu_percent} logical_processors={processors} process_cpu_sample_wall_ms={cpu_sample_wall} cpu_percent_min_wall_ms={cpu_percent_min_wall} \
             ui_thread_cpu_ms={ui_cpu_ms} ui_thread_cpu_avg_percent={ui_cpu_percent} background_cpu_ms={background_cpu_ms} background_cpu_avg_percent={background_cpu_percent} \
             parse_wall_ms={parse_wall} layout_calls={} layout_wall_ms={:.3} layout_max_ms={:.3} resumes={} rebuilds={} \
             blocks_total={} blocks_ready={} blocks_remaining={} work_resets={} image_events={} \
             frames={} frame_wall_ms={:.3} frame_max_ms={:.3} \
             prepare_calls={} prepare_wall_ms={:.3} prepare_max_ms={:.3} \
             renderer_setup_wall_ms={:.3} renderer_setup_max_ms={:.3} paint_wall_ms={:.3} paint_max_ms={:.3} present_wall_ms={:.3} present_max_ms={:.3} \
             draw_attempts={} painted={} presented={} setup_failures={} present_failures={} width={:.2} base={:.2} image_version={}",
            std::process::id(),
            session.id,
            milliseconds(wall),
            session.layout_calls,
            milliseconds(session.layout_wall),
            milliseconds(session.layout_max),
            session.resumes,
            session.rebuilds,
            session.total_blocks,
            session.ready_blocks,
            session.remaining_blocks,
            session.work_resets,
            session.image_events,
            session.frames,
            milliseconds(session.frame_wall),
            milliseconds(session.frame_max),
            session.prepare_calls,
            milliseconds(session.prepare.total),
            milliseconds(session.prepare.max),
            milliseconds(session.renderer_setup.total),
            milliseconds(session.renderer_setup.max),
            milliseconds(session.paint.total),
            milliseconds(session.paint.max),
            milliseconds(session.present.total),
            milliseconds(session.present.max),
            session.draw_attempts,
            session.painted,
            session.presented,
            session.setup_failures,
            session.present_failures,
            session.key.width,
            session.key.base,
            session.key.images,
        );
        session.phases.append_to(&mut line);
        line.push('\n');
        self.write_line(&line);
    }

    pub(in crate::app) fn write_line(&mut self, line: &str) {
        if self.failed {
            return;
        }
        if append(&self.path, line).is_ok() {
            return;
        }
        if self.path != self.fallback {
            self.path.clone_from(&self.fallback);
            if append(&self.path, line).is_ok() {
                return;
            }
        }
        // 无权限或磁盘不可写时停用本次诊断的写盘，避免每秒重复失败影响预览。
        self.failed = true;
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn optional_milliseconds(duration: Option<Duration>) -> String {
    duration.map_or_else(
        || "unknown".to_owned(),
        |duration| format!("{:.3}", milliseconds(duration)),
    )
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "只读取当前进程与 UI 线程的内核态和用户态 CPU 累计时间"
)]
fn cpu_sample() -> CpuSample {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes,
    };

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    let (mut thread_creation, mut thread_exit, mut thread_kernel, mut thread_user) =
        (zero, zero, zero, zero);
    let before = Instant::now();
    // SAFETY: 当前进程与当前 UI 线程的伪句柄在调用期间有效且无需关闭；每次的四个输出指针
    // 均指向独立、已初始化且可写的 FILETIME，系统仅在同步调用期间使用。失败时忽略输出值。
    let (process_ok, thread_ok) = unsafe {
        let process = GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        );
        let thread = GetThreadTimes(
            GetCurrentThread(),
            &mut thread_creation,
            &mut thread_exit,
            &mut thread_kernel,
            &mut thread_user,
        );
        (process, thread)
    };
    let after = Instant::now();
    // 两次查询的中点作为这一对 CPU 计数的采样时刻，不借用调用前已经缓存的 frame 时钟。
    let at = before + after.saturating_duration_since(before) / 2;
    CpuSample {
        at,
        process: (process_ok != 0).then(|| cpu_duration(kernel, user)),
        ui_thread: (thread_ok != 0).then(|| cpu_duration(thread_kernel, thread_user)),
    }
}

#[cfg(not(windows))]
fn cpu_sample() -> CpuSample {
    CpuSample {
        at: Instant::now(),
        process: None,
        ui_thread: None,
    }
}

/// 当前工作线程的内核态与用户态累计 CPU 时间；不读取时钟，不包含它启动的子进程。
#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "只读取当前工作线程的内核态和用户态 CPU 累计时间"
)]
pub(super) fn current_thread_cpu_time() -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: 当前线程伪句柄在调用期间有效且无需关闭；四个输出指针指向独立、已初始化且
    // 可写的 FILETIME，系统仅在同步调用期间使用。失败时忽略输出值。
    let ok = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    (ok != 0).then(|| cpu_duration(kernel, user))
}

/// 其他平台没有实现工作线程 CPU 采样，保留为未知值。
#[cfg(not(windows))]
pub(super) fn current_thread_cpu_time() -> Option<Duration> {
    None
}

#[cfg(windows)]
fn cpu_duration(
    kernel: windows_sys::Win32::Foundation::FILETIME,
    user: windows_sys::Win32::Foundation::FILETIME,
) -> Duration {
    let ticks = |time: windows_sys::Win32::Foundation::FILETIME| {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    };
    let ticks = ticks(kernel).saturating_add(ticks(user));
    // FILETIME 单位为 100 ns；拆秒避免运行很久的进程总量乘 100 后溢出。
    Duration::new(ticks / 10_000_000, ((ticks % 10_000_000) * 100) as u32)
}

/// 每次只打开、追加一个短行后关闭，避免多个窗口长期持有句柄阻碍 Windows 上的轮换。
/// 当前文件限制在 1 MiB，额外保留一份上一轮日志；轮换失败时改为截断当前文件。
#[allow(
    clippy::disallowed_methods,
    reason = "只访问本机：诊断日志位于本机配置或临时目录"
)]
fn append(path: &Path, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut truncate = false;
    if std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.len().saturating_add(line.len() as u64) > LOG_LIMIT)
    {
        let previous = path.with_extension("log.1");
        let _ = std::fs::remove_file(&previous);
        truncate = std::fs::rename(path, previous).is_err();
    }
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!truncate)
        .truncate(truncate)
        .open(path)?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    static NEXT_TEST: AtomicU64 = AtomicU64::new(1);

    struct TestLog {
        dir: PathBuf,
        path: PathBuf,
    }

    impl TestLog {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "winc-markdown-diagnostics-test-{}-{stamp}-{}",
                std::process::id(),
                NEXT_TEST.fetch_add(1, Ordering::Relaxed),
            ));
            // 创建失败直接终止，不复用任何已有目录，更不调用 Log::new/config_path。
            std::fs::create_dir(&dir).unwrap();
            Self {
                path: dir.join("markdown-preview.log"),
                dir,
            }
        }

        fn log(&self) -> Log {
            Log {
                path: self.path.clone(),
                fallback: self.path.clone(),
                failed: false,
            }
        }

        fn diagnostics(&self) -> Diagnostics {
            Diagnostics {
                log: self.log(),
                session: None,
                frame_started: None,
                frame_prepare: None,
                layout_started: None,
                pending_work_resets: 0,
                pending_phases: phases::Totals::default(),
            }
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.path).unwrap()
        }
    }

    impl Drop for TestLog {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn key() -> Key {
        Key {
            width: 640.0,
            base: 16.0,
            text: cpui_render::Color::hex(0x202020),
            background: cpui_render::Color::hex(0xffffff),
            images: 0,
            numbers: false,
            code_wrap: true,
            tall: f32::INFINITY,
            bleed: (0.0, 0.0),
            headings: false,
        }
    }

    fn phase_trace(phase: phases::Phase, millis: u64) -> phases::Trace {
        let at = Instant::now();
        let mut trace = phases::Trace::new_at(at);
        trace.mark_at(phase, at + Duration::from_millis(millis));
        trace
    }

    fn prepare_trace(millis: u64) -> phases::Trace {
        use phases::Phase;

        let at = Instant::now();
        let mut trace = phases::Trace::new_at(at);
        trace.mark_detail_at(Phase::PrepareEntry, at + Duration::from_millis(millis));
        trace.mark_detail_at(Phase::PrepareParse, at + Duration::from_millis(millis * 3));
        trace.finish_detail_at(
            Phase::PrepareNear,
            Phase::PreviewPrepare,
            at + Duration::from_millis(millis * 6),
        );
        trace
    }

    fn assert_prepare_phases(line: &str, millis: u64) {
        for (name, factor) in [
            ("preview_prepare", 6),
            ("prepare_entry", 1),
            ("prepare_parse", 2),
            ("prepare_near", 3),
        ] {
            let wall = millis * factor;
            assert!(
                line.contains(&format!(
                    "{name}_samples=1 {name}_wall_ms={wall}.000 {name}_max_ms={wall}.000 "
                )),
                "{name} 未保留当前会话的单次父子阶段样本：{line}"
            );
        }
    }

    #[test]
    fn preview_cache_events_are_standalone_and_preserve_layout_totals() {
        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.preview_cache("miss", false, 0);
        diagnostics.preview_cache("disabled", false, 0);
        assert!(diagnostics.session.is_none());
        assert!(diagnostics.frame_started.is_none());
        assert!(diagnostics.layout_started.is_none());

        diagnostics.begin_frame();
        diagnostics.frame_prepare = Some(Duration::from_millis(4));
        diagnostics.begin_layout(7, key(), 1, true);
        let session = diagnostics.session.as_ref().unwrap().id;
        let frame = diagnostics.frame_started;
        let layout = diagnostics.layout_started;
        diagnostics.record_work_resets(2);
        diagnostics.record_phases(phase_trace(phases::Phase::PreviewBody, 3));
        diagnostics.preview_cache("hit", true, 2);
        diagnostics.preview_cache("hit", false, 1);
        assert_eq!(diagnostics.session.as_ref().unwrap().id, session);
        assert_eq!(diagnostics.frame_started, frame);
        assert_eq!(diagnostics.layout_started, layout);
        assert_eq!(diagnostics.pending_work_resets, 2);
        diagnostics.end_layout(LayoutSample {
            ready_blocks: 1,
            ..LayoutSample::default()
        });
        diagnostics.end_frame(None);

        let text = output.text();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 5);
        for (line, fields) in lines.iter().zip([
            "outcome=miss layout_retained=false cached_documents=0",
            "outcome=disabled layout_retained=false cached_documents=0",
            "outcome=hit layout_retained=true cached_documents=2",
            "outcome=hit layout_retained=false cached_documents=1",
        ]) {
            assert!(line.starts_with("schema=4 unix_ms="));
            assert!(line.contains(&format!("pid={} event=preview_cache ", std::process::id())));
            assert!(line.ends_with(fields));
            assert_eq!(line.split_whitespace().count(), 7);
            assert!(!line.contains("session="));
            assert!(!line.contains("cpu_"));
        }
        let complete = lines[4];
        assert!(complete.contains("event=complete "));
        assert!(complete.contains("layout_calls=1 "));
        assert!(complete.contains("work_resets=2 "));
        assert!(complete.contains("prepare_calls=1 prepare_wall_ms=4.000 "));
        assert!(complete.contains("preview_body_samples=1 preview_body_wall_ms=3.000 "));
    }

    #[test]
    fn source_change_discards_old_phases_but_keeps_new_local_draw_and_prepare() {
        use phases::Phase;

        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame();
        diagnostics.frame_prepare = Some(Duration::from_millis(4));
        diagnostics.begin_layout(1, key(), 1, true);
        diagnostics.end_layout(LayoutSample {
            remaining_blocks: 1,
            ..LayoutSample::default()
        });
        diagnostics.record_phases(phase_trace(Phase::PreviewBody, 50));
        diagnostics.record_phases(prepare_trace(50));
        // 新 draw 的 prelude 在本地，直到 begin_layout 确定 source 后才提交。
        let prelude = prepare_trace(2);
        diagnostics.begin_layout(2, key(), 1, true);
        diagnostics.record_phases(phase_trace(Phase::ResumeBlocks, 3));
        diagnostics.end_layout(LayoutSample {
            rebuilt: true,
            ready_blocks: 1,
            ..LayoutSample::default()
        });
        diagnostics.record_phases(prelude);
        diagnostics.end_frame(None);

        let text = output.text();
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().unwrap().contains("event=cancel "));
        let completed = text.lines().last().unwrap();
        assert!(completed.contains("event=complete "));
        assert!(completed.contains("prepare_calls=1 prepare_wall_ms=4.000 "));
        assert_prepare_phases(completed, 2);
        assert!(completed.contains("resume_blocks_samples=1 resume_blocks_wall_ms=3.000 "));
        assert!(completed.contains("preview_body_samples=0 preview_body_wall_ms=0.000 "));
    }

    #[test]
    fn idle_phases_do_not_leak_and_unexpected_work_keeps_current_frame_phases() {
        use phases::Phase;

        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 1, true);
        diagnostics.end_layout(LayoutSample::default());
        diagnostics.end_frame(None);
        let first = output.text();

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 1, false);
        diagnostics.end_layout(LayoutSample::default());
        diagnostics.record_phases(phase_trace(Phase::PreviewBody, 50));
        diagnostics.record_phases(prepare_trace(50));
        diagnostics.end_frame(None);
        assert_eq!(output.text(), first, "完成后的普通绘制不新增日志");

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 1, false);
        diagnostics.record_phases(phase_trace(Phase::ResumeBlocks, 3));
        diagnostics.record_phases(prepare_trace(1));
        // 直到返回时才确认有新工作，Session 会被替换，当前帧样本仍须保留。
        diagnostics.end_layout(LayoutSample {
            resumed: true,
            ..LayoutSample::default()
        });
        diagnostics.record_phases(phase_trace(Phase::PreviewBody, 2));
        diagnostics.end_frame(None);
        let text = output.text();
        assert_eq!(text.lines().count(), 2);
        let completed = text.lines().last().unwrap();
        assert_prepare_phases(completed, 1);
        assert!(completed.contains("resume_blocks_samples=1 resume_blocks_wall_ms=3.000 "));
        assert!(completed.contains("preview_body_samples=1 preview_body_wall_ms=2.000 "));
        diagnostics.end_frame(None);
        assert_eq!(output.text(), text, "重复结束帧不能重复合并或写盘");
    }

    #[test]
    fn orphaned_and_abandoned_frame_phases_are_consumed() {
        use phases::Phase;

        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.record_phases(phase_trace(Phase::PreviewToc, 50));
        diagnostics.record_phases(prepare_trace(50));
        diagnostics.begin_frame();
        diagnostics.record_phases(phase_trace(Phase::PreviewBody, 50));
        diagnostics.record_phases(prepare_trace(60));
        diagnostics.end_frame(None); // 尚未建立布局会话。
        diagnostics.begin_frame();
        diagnostics.record_phases(phase_trace(Phase::PreviewLinks, 50));
        diagnostics.record_phases(prepare_trace(70));
        diagnostics.begin_frame(); // 上帧被打断，没有 end_frame。
        diagnostics.begin_layout(7, key(), 1, true);
        diagnostics.end_layout(LayoutSample::default());
        diagnostics.record_phases(phase_trace(Phase::PreviewResolve, 2));
        diagnostics.record_phases(prepare_trace(2));
        diagnostics.end_frame(None);

        let text = output.text();
        assert_eq!(text.lines().count(), 1);
        assert_prepare_phases(&text, 2);
        assert!(text.contains("preview_toc_samples=0 "));
        assert!(text.contains("preview_body_samples=0 "));
        assert!(text.contains("preview_links_samples=0 "));
        assert!(text.contains("preview_resolve_samples=1 preview_resolve_wall_ms=2.000 "));
    }

    #[test]
    fn interleaved_panes_keep_local_phases_when_exchanged() {
        use phases::{Counter, Phase};

        let outputs = [TestLog::new(), TestLog::new()];
        let mut panes = [outputs[0].diagnostics(), outputs[1].diagnostics()];
        for (i, diagnostics) in panes.iter_mut().enumerate() {
            diagnostics.begin_frame();
            diagnostics.begin_layout(i, key(), 1, true);
            diagnostics.end_layout(LayoutSample::default());
            let mut trace = phase_trace(Phase::PreviewToc, (i + 1) as u64);
            trace.add_count(Counter::TocEnabled, i + 1);
            diagnostics.record_phases(trace);
            diagnostics.record_phases(prepare_trace((i + 1) as u64));
        }
        panes.swap(0, 1);
        for diagnostics in &mut panes {
            diagnostics.end_frame(None);
        }
        for (i, output) in outputs.iter().enumerate() {
            let text = output.text();
            assert_eq!(text.lines().count(), 1);
            assert_prepare_phases(&text, (i + 1) as u64);
            assert!(text.contains(&format!(
                "preview_toc_samples=1 preview_toc_wall_ms={}.000 ",
                i + 1
            )));
            let expected = format!("preview_toc_enabled={}", i + 1);
            assert!(text.split_whitespace().any(|field| field == expected));
        }
    }

    #[test]
    fn paired_cpu_samples_split_ui_and_background_and_reject_missing_counters() {
        let at = Instant::now();
        let start = CpuSample {
            at,
            process: Some(Duration::from_secs(10)),
            ui_thread: Some(Duration::from_secs(2)),
        };
        let end = CpuSample {
            at: at + Duration::from_secs(1),
            process: Some(Duration::from_millis(10_600)),
            ui_thread: Some(Duration::from_millis(2_200)),
        };
        let delta = CpuDelta::between(Some(start), end);
        assert_eq!(delta.process, Some(Duration::from_millis(600)));
        assert_eq!(delta.ui_thread, Some(Duration::from_millis(200)));
        assert_eq!(delta.background, Some(Duration::from_millis(400)));
        assert_eq!(delta.percent(delta.process, Some(4)), "15.000");
        assert_eq!(delta.percent(delta.ui_thread, Some(4)), "5.000");
        assert_eq!(delta.percent(delta.background, Some(4)), "10.000");
        assert_eq!(delta.percent(delta.process, None), "unknown");

        for start in [None, Some(end)] {
            let missing = CpuDelta::between(start, end);
            assert!(missing.process.is_none());
            assert!(missing.ui_thread.is_none());
            assert!(missing.background.is_none());
            assert_eq!(missing.percent(missing.process, Some(4)), "unknown");
        }
        let missing_ui = CpuDelta::between(
            Some(start),
            CpuSample {
                ui_thread: None,
                ..end
            },
        );
        assert!(missing_ui.process.is_some());
        assert!(missing_ui.ui_thread.is_none());
        assert!(missing_ui.background.is_none());
        let too_much_ui = CpuDelta::between(
            Some(start),
            CpuSample {
                ui_thread: Some(Duration::from_secs(3)),
                ..end
            },
        );
        assert!(
            too_much_ui.background.is_none(),
            "采样计数异常不能误报零后台开销"
        );
        let regressed = CpuDelta::between(
            Some(start),
            CpuSample {
                process: Some(Duration::from_secs(9)),
                ..end
            },
        );
        assert!(regressed.process.is_none());
        assert!(regressed.background.is_none());
    }

    #[test]
    fn cpu_percent_requires_at_least_250_ms_and_preserves_raw_counters() {
        let at = Instant::now();
        let start = CpuSample {
            at,
            process: Some(Duration::ZERO),
            ui_thread: Some(Duration::ZERO),
        };
        let short = CpuDelta::between(
            Some(start),
            CpuSample {
                at: at + Duration::from_millis(4),
                process: Some(Duration::from_micros(15_625)),
                ui_thread: Some(Duration::from_micros(15_625)),
            },
        );
        assert_eq!(short.wall, Some(Duration::from_millis(4)));
        assert_eq!(short.process, Some(Duration::from_micros(15_625)));
        assert_eq!(short.ui_thread, Some(Duration::from_micros(15_625)));
        for cpu in [short.process, short.ui_thread, short.background] {
            assert_eq!(short.percent(cpu, Some(4)), "unknown");
        }
        for (micros, expected) in [(249_999, "unknown"), (250_000, "25.000")] {
            let delta = CpuDelta::between(
                Some(start),
                CpuSample {
                    at: at + Duration::from_micros(micros),
                    process: Some(Duration::from_millis(250)),
                    ui_thread: Some(Duration::from_millis(250)),
                },
            );
            assert_eq!(delta.percent(delta.process, Some(4)), expected);
            assert_eq!(delta.percent(delta.ui_thread, Some(4)), expected);
            assert_eq!(delta.process, Some(Duration::from_millis(250)));
        }
    }

    #[test]
    fn frame_stages_include_prepare_and_distinguish_setup_and_present_failures() {
        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        let at = Instant::now();
        for (offset, prepare, timings) in [
            (
                0,
                3,
                DrawTimings {
                    setup_wall: Duration::from_millis(1),
                    paint_wall: Duration::from_millis(4),
                    present_wall: Duration::from_millis(2),
                    painted: true,
                    presented: true,
                },
            ),
            (
                20,
                5,
                DrawTimings {
                    setup_wall: Duration::from_millis(6),
                    ..DrawTimings::default()
                },
            ),
            (
                40,
                2,
                DrawTimings {
                    setup_wall: Duration::from_millis(2),
                    paint_wall: Duration::from_millis(8),
                    present_wall: Duration::from_millis(7),
                    painted: true,
                    presented: false,
                },
            ),
        ] {
            let frame = at + Duration::from_millis(offset);
            diagnostics.frame_started = Some(frame);
            diagnostics.frame_prepare = None;
            diagnostics.end_prepare_at(frame + Duration::from_millis(prepare));
            // 重复调用不能扩大已经结束的 prepare；首帧 prepare 结束时尚无布局会话。
            diagnostics.end_prepare_at(frame + Duration::from_millis(prepare + 1));
            diagnostics.begin_layout(7, key(), 100, true);
            diagnostics.end_layout(LayoutSample {
                remaining_blocks: 100,
                ..LayoutSample::default()
            });
            diagnostics.end_frame_at(frame + Duration::from_millis(20), Some(timings));
        }
        let session = diagnostics.session.as_ref().unwrap();
        assert_eq!(session.prepare_calls, 3);
        assert_eq!(session.prepare.total, Duration::from_millis(10));
        assert_eq!(session.prepare.max, Duration::from_millis(5));
        assert_eq!(session.renderer_setup.total, Duration::from_millis(9));
        assert_eq!(session.renderer_setup.max, Duration::from_millis(6));
        assert_eq!(session.paint.total, Duration::from_millis(12));
        assert_eq!(session.paint.max, Duration::from_millis(8));
        assert_eq!(session.present.total, Duration::from_millis(9));
        assert_eq!(session.present.max, Duration::from_millis(7));
        assert_eq!(
            (session.draw_attempts, session.painted, session.presented),
            (3, 2, 1)
        );
        assert_eq!((session.setup_failures, session.present_failures), (1, 1));
        diagnostics.end_frame_at(at + SUMMARY_INTERVAL, None);
        let text = output.text();
        assert!(text.contains("schema=4 "));
        assert!(text.contains("cpu_percent_min_wall_ms=250 "));
        assert!(text.contains("prepare_calls=3 prepare_wall_ms=10.000 prepare_max_ms=5.000 "));
        assert!(text.contains(
            "draw_attempts=3 painted=2 presented=1 setup_failures=1 present_failures=1 "
        ));
    }

    #[test]
    fn expected_new_work_samples_before_layout_and_unexpected_work_stays_unknown() {
        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_layout(7, key(), 0, true);
        diagnostics.end_layout(LayoutSample::default());
        diagnostics.end_frame(None);
        let first = diagnostics.session.as_ref().unwrap().id;
        diagnostics.begin_layout(7, key(), 0, false);
        diagnostics.end_layout(LayoutSample::default());
        assert_eq!(diagnostics.session.as_ref().unwrap().id, first);
        diagnostics.begin_layout(7, key(), 0, true);
        let new = diagnostics.session.as_ref().unwrap();
        assert_ne!(new.id, first);
        assert!(new.cpu.is_some(), "预先已知的图片更新等工作必须先采CPU基线");
        diagnostics.end_layout(LayoutSample::default());
        diagnostics.end_frame(None);
        diagnostics.begin_layout(7, key(), 0, false);
        diagnostics.end_layout(LayoutSample {
            rebuilt: true,
            ..LayoutSample::default()
        });
        assert!(
            diagnostics.session.as_ref().unwrap().cpu.is_none(),
            "事后才发现的新工作不能用后补基线误报零CPU"
        );
    }

    #[test]
    fn summaries_are_periodic_completion_is_once_and_parse_cost_is_latest() {
        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100, true);
        let started = diagnostics.session.as_ref().unwrap().started;
        diagnostics.end_layout(LayoutSample {
            rebuilt: true,
            ready_blocks: 20,
            remaining_blocks: 80,
            parse_wall: Some(Duration::from_millis(12)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_millis(999), None);
        assert!(!output.path.exists(), "一秒内不应逐帧写盘");

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100, true);
        diagnostics.record_work_resets(2);
        diagnostics.end_layout(LayoutSample {
            resumed: true,
            ready_blocks: 60,
            remaining_blocks: 40,
            work_resets: 3,
            parse_wall: Some(Duration::from_millis(12)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + SUMMARY_INTERVAL, None);
        let summary = output.text();
        assert_eq!(summary.lines().count(), 1);
        assert!(summary.contains("event=summary "));
        assert!(
            summary.contains("parse_wall_ms=12.000 "),
            "解析耗时不能按帧累加"
        );
        assert!(summary.contains("work_resets=5 "));
        diagnostics.end_frame_at(started + Duration::from_millis(1500), None);
        assert_eq!(output.text(), summary, "距上次汇总不足一秒不再写入");

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100, true);
        diagnostics.end_layout(LayoutSample {
            resumed: true,
            ready_blocks: 100,
            parse_wall: Some(Duration::from_millis(7)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_millis(1600), None);
        let completed = output.text();
        assert_eq!(completed.lines().count(), 2);
        let last = completed.lines().last().unwrap();
        assert!(last.contains("event=complete "));
        assert!(last.contains("parse_wall_ms=7.000 "));
        assert!(last.contains("blocks_ready=100 blocks_remaining=0 "));

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100, false);
        diagnostics.end_layout(LayoutSample {
            ready_blocks: 100,
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_secs(3), None);
        diagnostics.cancel("finished-preview");
        assert_eq!(
            output.text(),
            completed,
            "完成后的静止帧与取消均不得重复写入"
        );
    }

    #[test]
    fn disabled_sync_does_not_create_state_and_cancels_only_once() {
        let mut slot = None;
        for enabled in [None, Some(false)] {
            Diagnostics::sync(&mut slot, enabled);
            assert!(slot.is_none());
        }

        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame();
        diagnostics.begin_layout(9, key(), 20, true);
        diagnostics.end_layout(LayoutSample {
            ready_blocks: 3,
            remaining_blocks: 17,
            ..LayoutSample::default()
        });
        slot = Some(diagnostics);
        Diagnostics::sync(&mut slot, Some(false));
        assert!(slot.is_none());
        let cancelled = output.text();
        assert_eq!(cancelled.lines().count(), 1);
        assert!(cancelled.contains("event=cancel reason=disabled "));
        for enabled in [Some(false), None, Some(false)] {
            Diagnostics::sync(&mut slot, enabled);
            assert!(slot.is_none());
        }
        assert_eq!(output.text(), cancelled, "关闭后不得再写任何诊断行");
    }

    #[test]
    fn log_rotates_at_one_mib_and_retains_only_one_previous_file() {
        let output = TestLog::new();
        let mut log = output.log();
        let session = Session::new(11, key(), 100, Instant::now());
        let previous = output.path.with_extension("log.1");
        for fill in *b"xy" {
            std::fs::write(&output.path, vec![fill; LOG_LIMIT as usize]).unwrap();
            log.record(&session, Instant::now(), "summary", "-");
            assert!(!log.failed);
            assert_eq!(std::fs::metadata(&previous).unwrap().len(), LOG_LIMIT);
            assert_eq!(std::fs::read(&previous).unwrap()[0], fill);
            assert!(std::fs::metadata(&output.path).unwrap().len() <= LOG_LIMIT);
            assert_eq!(output.text().lines().count(), 1);
            assert_eq!(std::fs::read_dir(&output.dir).unwrap().count(), 2);
        }
    }
}
