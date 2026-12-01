//! 按需启用的 Markdown 预览诊断。调用方用 `Option<Diagnostics>` 门控入口，关闭时不取时钟、
//! 不累计指标、不分配诊断状态，也不访问日志文件。这里只记录计数和耗时，不记录文档路径、
//! 正文、图片 URL 或解析结果的内存地址。
//!
//! `layout_wall` 和 `frame_wall` 都是所包围调用的经过时间，包含线程被抢占、同步等待等，
//! 不是进程或线程的 CPU 使用时间。Windows 的 `process_cpu` 单独来自整个进程的内核态与
//! 用户态 CPU 时间，包括后台解析和其他工作；只在会话开始和写日志时查询，按本进程可用的
//! 逻辑处理器数归一化，表示采样区间平均占用，不能当作 Markdown 独占成本或任务管理器瞬时值。
//! 每秒最多追加一条进度汇总，完成和取消另记一条；不逐帧写盘，不主动 `sync_all`。
//! 低频的小行同步追加避免增加常驻线程，但慢磁盘仍可能延迟日志调用。

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::laid::Key;

const SUMMARY_INTERVAL: Duration = Duration::from_secs(1);
const LOG_LIMIT: u64 = 1024 * 1024;
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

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
    layout_started: Option<Instant>,
    pending_work_resets: u64,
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
    cpu_started: Instant,
    process_cpu: Option<Duration>,
    logical_processors: Option<usize>,
    resumes: u64,
    rebuilds: u64,
    work_resets: u64,
    image_events: u64,
    frames: u64,
    frame_wall: Duration,
    frame_max: Duration,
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
                layout_started: None,
                pending_work_resets: 0,
            });
        } else if let Some(mut diagnostics) = slot.take() {
            diagnostics.cancel("disabled");
        }
    }

    /// 放在整帧绘制入口；即使本帧不需要重新排版，也能反映排版期间的绘制总成本。
    pub(crate) fn begin_frame(&mut self) {
        self.frame_started = Some(Instant::now());
    }

    /// 放在排版入口。解析结果或排版条件变化时先终止上一会话，日志只使用匿名会话序号。
    pub(crate) fn begin_layout(&mut self, source: usize, key: Key, total_blocks: usize) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.source != source || session.key != key)
        {
            self.cancel("source-or-key-changed");
        }
        let now = Instant::now();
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
            session.process_cpu = None;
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
    pub(crate) fn end_frame(&mut self) {
        self.end_frame_at(Instant::now());
    }

    fn end_frame_at(&mut self, now: Instant) {
        let frame = self
            .frame_started
            .take()
            .map(|started| now.saturating_duration_since(started));
        let Some(session) = &mut self.session else {
            return;
        };
        if session.finished {
            return;
        }
        if let Some(elapsed) = frame {
            session.frames = session.frames.saturating_add(1);
            session.frame_wall = session.frame_wall.saturating_add(elapsed);
            session.frame_max = session.frame_max.max(elapsed);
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
        if let Some(session) = self.session.take()
            && !session.finished
        {
            self.log.record(&session, Instant::now(), "cancel", reason);
        }
    }
}

impl Session {
    fn new(source: usize, key: Key, total_blocks: usize, started: Instant) -> Self {
        let cpu_started = Instant::now();
        let process_cpu = process_cpu_time();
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
            cpu_started,
            process_cpu,
            logical_processors: std::thread::available_parallelism().ok().map(usize::from),
            resumes: 0,
            rebuilds: 0,
            work_resets: 0,
            image_events: 0,
            frames: 0,
            frame_wall: Duration::ZERO,
            frame_max: Duration::ZERO,
            complete: false,
            finished: false,
        }
    }
}

struct Log {
    path: PathBuf,
    fallback: PathBuf,
    failed: bool,
}

impl Log {
    fn new() -> Self {
        let fallback = std::env::temp_dir()
            .join("winc-diagnostics")
            .join("markdown-preview.log");
        // config_path 已包含便携版 data 目录选择；仓库没有单独的公开 paths API。
        let path = winc_config::config_path()
            .and_then(|path| {
                path.parent()
                    .map(|dir| dir.join("logs").join("markdown-preview.log"))
            })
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
        let process_cpu = session
            .process_cpu
            .zip(process_cpu_time())
            .and_then(|(started, current)| current.checked_sub(started));
        let cpu_sample_wall = now.saturating_duration_since(session.cpu_started);
        let cpu_percent = process_cpu
            .zip(session.logical_processors)
            .filter(|_| !cpu_sample_wall.is_zero())
            .map(|(cpu, processors)| {
                cpu.as_secs_f64() / cpu_sample_wall.as_secs_f64() / processors as f64 * 100.0
            });
        let cpu_ms = process_cpu.map_or_else(
            || "unknown".to_owned(),
            |cpu| format!("{:.3}", milliseconds(cpu)),
        );
        let cpu_percent =
            cpu_percent.map_or_else(|| "unknown".to_owned(), |value| format!("{value:.3}"));
        let processors = session
            .logical_processors
            .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
        let line = format!(
            "unix_ms={unix_ms} pid={} session={} event={event} reason={reason} wall_ms={:.3} \
             process_cpu_ms={cpu_ms} process_cpu_avg_percent={cpu_percent} logical_processors={processors} process_cpu_sample_wall_ms={:.3} \
             parse_wall_ms={parse_wall} layout_calls={} layout_wall_ms={:.3} layout_max_ms={:.3} resumes={} rebuilds={} \
             blocks_total={} blocks_ready={} blocks_remaining={} work_resets={} image_events={} \
             frames={} frame_wall_ms={:.3} frame_max_ms={:.3} width={:.2} base={:.2} image_version={}\n",
            std::process::id(),
            session.id,
            milliseconds(wall),
            milliseconds(cpu_sample_wall),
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
            session.key.width,
            session.key.base,
            session.key.images,
        );
        if append(&self.path, &line).is_ok() {
            return;
        }
        if self.path != self.fallback {
            self.path.clone_from(&self.fallback);
            if append(&self.path, &line).is_ok() {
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

#[cfg(windows)]
#[allow(unsafe_code, reason = "只读取当前进程的内核态和用户态 CPU 累计时间")]
fn process_cpu_time() -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: 当前进程伪句柄在调用期间有效且无需关闭；四个输出指针均指向独立、已初始化且
    // 可写的 FILETIME，系统只在同步调用期间使用。失败时不读取输出值。
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let ticks = ticks(kernel).saturating_add(ticks(user));
    // FILETIME 的单位是 100 ns；先拆秒，避免把运行很久的进程总量直接乘 100 而溢出。
    Some(Duration::new(
        ticks / 10_000_000,
        ((ticks % 10_000_000) * 100) as u32,
    ))
}

#[cfg(not(windows))]
fn process_cpu_time() -> Option<Duration> {
    None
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
                layout_started: None,
                pending_work_resets: 0,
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
            text: winc_render::Color::hex(0x202020),
            background: winc_render::Color::hex(0xffffff),
            images: 0,
            numbers: false,
            tall: f32::INFINITY,
            bleed: (0.0, 0.0),
        }
    }

    #[test]
    fn summaries_are_periodic_completion_is_once_and_parse_cost_is_latest() {
        let output = TestLog::new();
        let mut diagnostics = output.diagnostics();
        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100);
        let started = diagnostics.session.as_ref().unwrap().started;
        diagnostics.end_layout(LayoutSample {
            rebuilt: true,
            ready_blocks: 20,
            remaining_blocks: 80,
            parse_wall: Some(Duration::from_millis(12)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_millis(999));
        assert!(!output.path.exists(), "一秒内不应逐帧写盘");

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100);
        diagnostics.record_work_resets(2);
        diagnostics.end_layout(LayoutSample {
            resumed: true,
            ready_blocks: 60,
            remaining_blocks: 40,
            work_resets: 3,
            parse_wall: Some(Duration::from_millis(12)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + SUMMARY_INTERVAL);
        let summary = output.text();
        assert_eq!(summary.lines().count(), 1);
        assert!(summary.contains("event=summary "));
        assert!(
            summary.contains("parse_wall_ms=12.000 "),
            "解析耗时不能按帧累加"
        );
        assert!(summary.contains("work_resets=5 "));
        diagnostics.end_frame_at(started + Duration::from_millis(1500));
        assert_eq!(output.text(), summary, "距上次汇总不足一秒不再写入");

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100);
        diagnostics.end_layout(LayoutSample {
            resumed: true,
            ready_blocks: 100,
            parse_wall: Some(Duration::from_millis(7)),
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_millis(1600));
        let completed = output.text();
        assert_eq!(completed.lines().count(), 2);
        let last = completed.lines().last().unwrap();
        assert!(last.contains("event=complete "));
        assert!(last.contains("parse_wall_ms=7.000 "));
        assert!(last.contains("blocks_ready=100 blocks_remaining=0 "));

        diagnostics.begin_frame();
        diagnostics.begin_layout(7, key(), 100);
        diagnostics.end_layout(LayoutSample {
            ready_blocks: 100,
            ..LayoutSample::default()
        });
        diagnostics.end_frame_at(started + Duration::from_secs(3));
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
        diagnostics.begin_layout(9, key(), 20);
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
        for fill in [b'x', b'y'] {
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
