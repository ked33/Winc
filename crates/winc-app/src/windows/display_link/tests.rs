use super::*;

/// 暂停后立即恢复不能让上一轮等待中的合成结果提交到新一轮动画。
#[test]
fn paused_and_restarted_runs_reject_an_old_completion() {
    let mut state = State::new(Duration::from_millis(16));
    assert!(!state.current(state.epoch));
    state.set_running(true);
    let first = state.epoch;
    assert!(state.current(first));
    state.set_running(true);
    assert!(state.current(first));
    state.set_running(false);
    assert!(!state.current(first));
    state.set_running(true);
    assert!(!state.current(first));
    assert!(state.current(state.epoch));
    state.stop = true;
    assert!(!state.current(state.epoch));
}

/// 同步正常时不二次限帧；快速返回或失败时只等待本帧剩余的时间。
#[test]
fn immediate_and_failed_flushes_are_throttled_without_delaying_normal_frames() {
    let state = State::new(Duration::from_millis(16));
    let ms = Duration::from_millis;
    assert_eq!(state.delay_after_flush(true, ms(1)), ms(15));
    assert_eq!(state.delay_after_flush(true, ms(8)), Duration::ZERO);
    assert_eq!(state.delay_after_flush(true, ms(16)), Duration::ZERO);
    assert_eq!(state.delay_after_flush(false, ms(10)), ms(6));
    assert_eq!(state.delay_after_flush(false, ms(20)), Duration::ZERO);
}

/// 切换显示器后立即使用新间隔；无效的零间隔仍有节流，不能忙循环。
#[test]
fn pacing_uses_the_updated_refresh_interval_and_normalizes_zero() {
    let mut state = State::new(Duration::ZERO);
    assert_eq!(state.refresh, DEFAULT_REFRESH);
    assert_eq!(
        state.delay_after_flush(false, Duration::ZERO),
        DEFAULT_REFRESH
    );
    state.refresh = Duration::from_millis(8);
    assert_eq!(
        state.delay_after_flush(true, Duration::from_millis(3)),
        Duration::from_millis(5)
    );
    state.refresh = Duration::from_millis(16);
    assert_eq!(
        state.delay_after_flush(true, Duration::from_millis(3)),
        Duration::from_millis(13)
    );
}

/// 无须启动 DWM 线程即可检查更新 API：同一间隔沿用，切屏和零值回退同步到共享状态。
#[test]
fn refresh_updates_reach_the_worker_state_without_starting_it() {
    let shared = Arc::new((Mutex::new(State::new(DEFAULT_REFRESH)), Condvar::new()));
    let mut link = DisplayLink {
        shared: Arc::clone(&shared),
        running: false,
        refresh: DEFAULT_REFRESH,
        thread: None,
    };
    let fast = Duration::from_millis(8);
    link.set_refresh_interval(fast);
    link.set_refresh_interval(fast);
    {
        let state = shared.0.lock().unwrap();
        assert_eq!(state.refresh, fast);
        assert!(!state.running);
        assert_eq!(state.epoch, 0);
    }
    link.set_refresh_interval(Duration::ZERO);
    let state = shared.0.lock().unwrap();
    assert_eq!(state.refresh, DEFAULT_REFRESH);
    assert!(!state.running);
}
