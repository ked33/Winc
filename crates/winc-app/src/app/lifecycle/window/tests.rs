//! 窗口隐藏和遮挡时停止安排动画帧，恢复显示后保留重绘机会。

use super::*;

fn app() -> App {
    App::new(Editor::default(), None, Bench::off(), Config::default())
}

#[test]
fn hiding_a_window_cancels_pending_frames_without_losing_redraw() {
    let mut app = app();
    // 无系统窗口的离屏应用仍按可见处理，保持渲染测试的行为。
    assert!(!app.unseen());
    app.frame.next_frame = Some(Instant::now());
    app.frame.dirty = true;

    app.hide_window();

    assert!(app.window.hidden && app.unseen());
    assert!(app.frame.next_frame.is_none());
    assert!(app.frame.dirty);

    app.show_window();

    assert!(!app.window.hidden && !app.unseen());
    assert!(app.frame.next_frame.is_none());
}

#[test]
fn occlusion_cancels_pending_frames_and_restoration_requests_redraw() {
    let mut app = app();
    app.frame.next_frame = Some(Instant::now());
    app.frame.dirty = false;

    app.set_occluded(true);

    assert!(app.unseen());
    assert!(app.frame.next_frame.is_none());
    assert!(!app.frame.dirty);

    app.set_occluded(false);

    assert!(!app.unseen());
    assert!(app.frame.dirty);
    assert!(app.frame.next_frame.is_none());
}

#[test]
fn unoccluding_a_hidden_or_minimized_window_keeps_frames_paused() {
    for hidden in [false, true] {
        let mut app = app();
        app.window.hidden = hidden;
        app.window.minimized = !hidden;
        app.window.occluded = true;
        app.frame.next_frame = Some(Instant::now());

        app.set_occluded(false);

        assert!(app.unseen());
        assert!(app.frame.next_frame.is_none());
        assert!(app.frame.dirty);
    }
}

#[test]
fn unseen_windows_cannot_restart_frame_timers_until_restored() {
    for (hidden, minimized, occluded) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut app = app();
        let started = Instant::now();
        app.frame.frame_interval = Duration::from_millis(10);
        app.panels.sidebar.motion = Some(SidebarMotion {
            from: 0.0,
            clock: Clock::frozen(Duration::ZERO, SIDEBAR_ANIMATION),
        });
        assert!(app.animating());
        app.window.hidden = hidden;
        app.window.minimized = minimized;
        app.window.occluded = occluded;

        app.frame.next_frame = Some(started);
        app.schedule_frame(started);
        assert!(app.frame.next_frame.is_none());
        app.frame.next_frame = Some(started);
        app.retry_frame(started);
        assert!(app.frame.next_frame.is_none());

        // 不创建系统窗口或显示链接，恢复可见后仍可用计时器继续动画及重试。
        app.window.hidden = false;
        app.window.minimized = false;
        app.set_occluded(false);
        let next = Some(started + app.frame.frame_interval);
        app.schedule_frame(started);
        assert_eq!(app.frame.next_frame, next);
        app.frame.next_frame = None;
        app.retry_frame(started);
        assert_eq!(app.frame.next_frame, next);
    }
}
