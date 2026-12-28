//! 按屏幕刷新的节奏绘制动画。
//!
//! 桌面窗口管理器（DWM）每次屏幕刷新合成一次画面。后台线程用 `DwmFlush` 等到下一次合成，然后
//! 请求重绘：这一帧在之后的合成中显示，相邻两帧的间隔跟随屏幕刷新。不使用计时器：计时器与刷新
//! 不同步，部分刷新周期绘制两帧，部分周期没有新帧。线程平时等待，有动画时才运行。

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Graphics::Dwm::DwmFlush;

#[cfg(test)]
mod tests;

/// 调用方尚未取得有效刷新间隔时按 60 Hz 节流，不能让零间隔退化为忙循环。
const DEFAULT_REFRESH: Duration = Duration::from_nanos(16_666_667);

fn refresh_interval(refresh: Duration) -> Duration {
    if refresh.is_zero() {
        DEFAULT_REFRESH
    } else {
        refresh
    }
}

/// 后台线程与界面线程共享的状态。
struct State {
    /// 是否运行：有动画时为 `true`。
    running: bool,
    /// 是否结束线程。
    stop: bool,
    /// 当前屏幕的刷新间隔；切换屏幕后由界面线程更新。
    refresh: Duration,
    /// 每次启停递增；暂停后立即恢复也不能沿用暂停之前的合成结果。
    epoch: u64,
}

impl State {
    fn new(refresh: Duration) -> Self {
        Self {
            running: false,
            stop: false,
            refresh: refresh_interval(refresh),
            epoch: 0,
        }
    }

    fn set_running(&mut self, running: bool) {
        if self.running != running {
            self.running = running;
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    fn current(&self, epoch: u64) -> bool {
        self.running && !self.stop && self.epoch == epoch
    }

    /// 合成失败或返回过快时等待满一个刷新间隔；正常刷新不再额外等待。
    fn delay_after_flush(&self, flushed: bool, since: Duration) -> Duration {
        if !flushed || since < self.refresh / 2 {
            self.refresh.saturating_sub(since)
        } else {
            Duration::ZERO
        }
    }
}

/// 显示链接：屏幕每次刷新时唤醒界面；平时暂停，有动画时才运行。
pub struct DisplayLink {
    /// 共享状态和唤醒后台线程的条件变量。
    shared: Arc<(Mutex<State>, Condvar)>,
    /// 是否正在运行（界面线程一侧的记录，避免重复加锁）。
    running: bool,
    /// 界面线程最近写入的刷新间隔，相同时不重复加锁或唤醒线程。
    refresh: Duration,
    /// 后台线程；丢弃时等它结束。
    thread: Option<JoinHandle<()>>,
}

impl DisplayLink {
    /// 创建一个处于暂停状态的显示链接，每次刷新调用 `tick`。`refresh` 返回窗口所在屏幕的刷新
    /// 间隔，在后台线程上调用。
    ///
    /// 无法启动后台线程时返回 `None`，由调用方按计时器安排动画帧。
    pub fn new(refresh: Duration, tick: impl Fn() + Send + 'static) -> Option<DisplayLink> {
        let refresh = refresh_interval(refresh);
        let shared = Arc::new((Mutex::new(State::new(refresh)), Condvar::new()));
        let state = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("winc-display-link".into())
            .spawn(move || run(&state, &tick))
            .ok()?;
        Some(DisplayLink {
            shared,
            running: false,
            refresh,
            thread: Some(thread),
        })
    }

    /// 设置显示链接是否运行：有动画时运行，没有动画时暂停，避免无谓地唤醒界面。
    pub fn set_running(&mut self, running: bool) {
        if running == self.running {
            return;
        }
        self.running = running;
        let (lock, signal) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.set_running(running);
            signal.notify_one();
        }
    }

    /// 更新屏幕的刷新间隔；正在防空转等待时立即按新间隔重新计算，暂停时不唤醒线程。
    ///
    /// 零间隔按 60 Hz 处理。
    pub fn set_refresh_interval(&mut self, refresh: Duration) {
        let refresh = refresh_interval(refresh);
        if refresh == self.refresh {
            return;
        }
        self.refresh = refresh;
        let (lock, signal) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.refresh = refresh;
            if state.running {
                signal.notify_one();
            }
        }
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        let (lock, signal) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.stop = true;
            signal.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 后台线程：运行时每等到一次合成调用一次 `tick`，暂停时等待。
///
/// 没有待合成的内容时 `DwmFlush` 可能立即返回；两次唤醒的间隔短于半个刷新间隔时，等待至满
/// 一个刷新间隔，避免空转。条件变量使暂停、退出和刷新率变化能中断这段等待。
#[allow(unsafe_code)] // DwmFlush
fn run(shared: &(Mutex<State>, Condvar), tick: &dyn Fn()) {
    let (lock, signal) = shared;
    let mut last = Instant::now();
    loop {
        let epoch = {
            let Ok(mut state) = lock.lock() else {
                return;
            };
            while !state.running && !state.stop {
                let Ok(next) = signal.wait(state) else {
                    return;
                };
                state = next;
            }
            if state.stop {
                return;
            }
            state.epoch
        };
        // SAFETY: `DwmFlush` 没有参数，只阻塞调用线程直到下一次合成。
        let flushed = unsafe { DwmFlush() } >= 0;
        let Ok(mut state) = lock.lock() else {
            return;
        };
        // 暂停或退出可能发生在 DwmFlush 阻塞期间；旧的合成结果不能继续请求重绘。
        if !state.current(epoch) {
            continue;
        }
        let mut delay = state.delay_after_flush(flushed, last.elapsed());
        while !delay.is_zero() && state.current(epoch) {
            let Ok((next, _)) = signal.wait_timeout(state, delay) else {
                return;
            };
            state = next;
            // 包括虚假唤醒：仍等到当前刷新间隔结束，不提前提交，也不重置已经等过的时间。
            delay = state.refresh.saturating_sub(last.elapsed());
        }
        if !state.current(epoch) {
            continue;
        }
        last = Instant::now();
        // 回调只请求重绘，不执行绘制。持锁到请求提交，保证暂停返回后不会再发出旧的一帧。
        tick();
    }
}
