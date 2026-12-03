//! 中键自动滚动：持续推进、空闲停止、输入取消以及 Markdown 分栏联动。

use std::time::{Duration, Instant};

use super::*;
use winc_editor::PreviewMode;

fn document(name: &str, markdown: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join(if markdown { "scroll.md" } else { "scroll.txt" });
    let text: String = (0..160)
        .map(|i| format!("Paragraph {i}: middle button scrolling preserves the selection.\n\n"))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.window.focused = true;
    app.pointer.cursor_inside = true;
    paint(&mut app);
    if markdown {
        app.set_preview_mode(PreviewMode::Preview);
        settle(&mut app);
    }
    (app, dir)
}

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.wait_for_markdown();
        paint(app);
    }
}

fn press_middle(app: &mut App, area: Rect) -> (f32, f32) {
    let anchor = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    app.on_mouse_move(anchor.0, anchor.1);
    app.on_mouse_down(MouseButton::Middle);
    assert!(app.scroll.middle.is_some());
    anchor
}

fn advance(app: &mut App, elapsed: Duration) {
    let now = Instant::now();
    app.scroll.middle.as_mut().unwrap().at = Some(now);
    app.advance_middle_scroll(now + elapsed);
}

fn source_scroll(app: &App) -> f64 {
    app.editor.active().unwrap().scroll_line
}

#[test]
fn default_middle_scroll_preserves_selection_and_continues_without_mouse_moves() {
    let (mut app, dir) = document("middle-scroll-held", false);
    assert_eq!(app.config.middle_button_autoscroll, None);
    app.editor.active_mut().unwrap().selection = Selection::new(2, 16);
    let before = app.editor.active().unwrap().selections();
    let revision = app.editor.active().unwrap().revision;
    let area = app.layout.text;
    let anchor = press_middle(&mut app, area);
    assert_eq!(app.pointer.drag, Drag::None);
    assert!(!app.middle_scroll_running());

    app.on_mouse_move(anchor.0, anchor.1 + 90.0);
    assert!(app.middle_scroll_running());
    let now = Instant::now();
    app.scroll.middle.as_mut().unwrap().at = Some(now);
    app.advance_middle_scroll(now + Duration::from_millis(16));
    let first = source_scroll(&app);
    assert!(first > 0.0);
    // 不再发送鼠标移动事件，下一帧仍沿同一方向前进。
    app.advance_middle_scroll(now + Duration::from_millis(32));
    assert!(source_scroll(&app) > first);
    assert_eq!(app.editor.active().unwrap().selections(), before);
    assert_eq!(app.editor.active().unwrap().revision, revision);

    // 回到锚点附近只暂停；时间推进不再标记正文需要重绘。
    app.on_mouse_move(anchor.0, anchor.1 + 1.0);
    let paused = source_scroll(&app);
    assert!(!app.middle_scroll_running());
    app.frame.dirty = false;
    advance(&mut app, Duration::from_millis(50));
    assert_eq!(source_scroll(&app), paused);
    assert!(!app.frame.dirty);
    app.on_mouse_move(anchor.0, anchor.1 - 90.0);
    assert!(app.middle_scroll_running());
    advance(&mut app, Duration::from_millis(16));
    assert!(source_scroll(&app) < paused);

    app.on_mouse_up(MouseButton::Middle);
    assert!(app.scroll.middle.is_none());
    assert!(app.scroll.middle_cursor.is_none());
    assert!(!app.middle_scroll_running());
    let stopped = source_scroll(&app);
    app.advance_middle_scroll(Instant::now() + Duration::from_secs(1));
    assert_eq!(source_scroll(&app), stopped);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn boundaries_stop_frames_and_reversing_resumes_scrolling() {
    let (mut app, dir) = document("middle-scroll-boundaries", false);
    let max = app.max_scroll_line();
    assert!(max > 20.0);
    for (edge, outward) in [(0.0, -90.0), (max, 90.0)] {
        app.set_active_scroll(edge);
        let area = app.layout.text;
        let anchor = press_middle(&mut app, area);
        app.on_mouse_move(anchor.0, anchor.1 + outward);
        assert!(!app.middle_scroll_running());
        app.frame.dirty = false;
        advance(&mut app, Duration::from_millis(32));
        assert_eq!(source_scroll(&app), edge);
        assert!(!app.frame.dirty);

        app.on_mouse_move(anchor.0, anchor.1 - outward);
        assert!(app.middle_scroll_running());
        advance(&mut app, Duration::from_millis(16));
        assert_ne!(source_scroll(&app), edge);
        app.on_mouse_up(MouseButton::Middle);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_long_frame_pause_does_not_jump_over_a_screen() {
    let (mut app, dir) = document("middle-scroll-paused-frame", false);
    let area = app.layout.text;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 + 90.0);
    advance(&mut app, Duration::from_secs(10));
    let pixels = source_scroll(&app) * f64::from(app.fonts.line_height);
    assert!(
        pixels > 0.0 && pixels < 60.0,
        "停顿恢复后移动了 {pixels} 像素"
    );
    app.on_mouse_up(MouseButton::Middle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unscrollable_document_does_not_fall_back_to_column_selection() {
    let dir = sample_folder("middle-scroll-short");
    let path = dir.join("short.txt");
    std::fs::write(&path, "one short line\nsecond line\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    assert_eq!(app.max_scroll_line(), 0.0);
    let before = app.editor.active().unwrap().selections();
    let area = app.layout.text;
    app.on_mouse_move(area.x + 40.0, area.y + 10.0);
    app.on_mouse_down(MouseButton::Middle);
    app.on_mouse_move(area.x + 80.0, area.y + 50.0);
    app.on_mouse_up(MouseButton::Middle);
    assert!(app.scroll.middle.is_none());
    assert_eq!(app.pointer.drag, Drag::None);
    assert_eq!(app.editor.active().unwrap().selections(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn window_exit_and_focus_loss_cancel_middle_scroll() {
    let (mut app, dir) = document("middle-scroll-cancel", false);
    let area = app.layout.text;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 + 90.0);
    assert!(app.middle_scroll_running());
    app.cursor_left();
    assert!(app.scroll.middle.is_none());
    assert!(!app.middle_scroll_running());

    app.pointer.cursor_inside = true;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 + 90.0);
    app.focus_changed(false);
    assert!(app.scroll.middle.is_none());
    assert!(!app.middle_scroll_running());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_middle_scroll_restores_column_selection() {
    let (mut app, dir) = document("middle-scroll-disabled", false);
    app.config.middle_button_autoscroll = Some(false);
    let t = app.layout.text;
    let x = t.x + app.text_pad() + 2.0 * app.metrics.cell;
    let y = t.y + app.fonts.line_height / 2.0;
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Middle);
    assert!(app.scroll.middle.is_none());
    assert!(matches!(app.pointer.drag, Drag::Columns { .. }));
    app.on_mouse_move(x + 4.0 * app.metrics.cell, y + 2.0 * app.fonts.line_height);
    app.on_mouse_up(MouseButton::Middle);
    let selections = app.editor.active().unwrap().selections().0;
    assert!(selections.len() >= 2);
    assert!(selections.iter().any(|selection| !selection.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_middle_scroll_preserves_text_and_stops_when_mode_changes() {
    let (mut app, dir) = document("middle-scroll-preview", true);
    let selection = app.editor.active().unwrap().selections();
    let revision = app.editor.active().unwrap().revision;
    let area = app.preview.markdown.area;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 + 90.0);
    assert!(app.middle_scroll_running());
    let before = app.preview.markdown.scroll();
    advance(&mut app, Duration::from_millis(32));
    assert!(app.preview.markdown.scroll() > before);
    assert_eq!(app.editor.active().unwrap().selections(), selection);
    assert_eq!(app.editor.active().unwrap().revision, revision);

    app.set_preview_mode(PreviewMode::Source);
    app.advance_middle_scroll(Instant::now());
    assert!(app.scroll.middle.is_none());
    assert!(!app.middle_scroll_running());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_middle_scroll_keeps_source_and_preview_in_sync_in_both_directions() {
    let (mut app, dir) = document("middle-scroll-split", true);
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let area = app.preview.markdown.area;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 + 120.0);
    let preview_before = app.preview.markdown.scroll();
    let source_before = source_scroll(&app);
    // 推进多帧，跨越段间空白，避免只在同一映射行内滚动。
    for _ in 0..20 {
        advance(&mut app, Duration::from_millis(32));
    }
    app.on_mouse_up(MouseButton::Middle);
    assert!(app.preview.markdown.scroll() > preview_before);
    assert!(source_scroll(&app) > source_before);
    paint(&mut app);

    let preview_before = app.preview.markdown.scroll();
    let source_before = source_scroll(&app);
    let area = app.layout.text;
    let anchor = press_middle(&mut app, area);
    app.on_mouse_move(anchor.0, anchor.1 - 120.0);
    for _ in 0..20 {
        advance(&mut app, Duration::from_millis(32));
    }
    app.on_mouse_up(MouseButton::Middle);
    paint(&mut app);
    assert!(source_scroll(&app) < source_before);
    assert!(app.preview.markdown.scroll() < preview_before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sensitivity_scales_speed_but_keeps_the_dead_zone() {
    let (mut app, dir) = document("middle-scroll-sensitivity", false);
    let mut default_travel = 0.0;
    for percent in [100, 10, 300] {
        app.config.middle_button_scroll_sensitivity = Some(percent);
        // 滚轮距离故意设为另一个倍率，中键速度仍只由自己的灵敏度决定。
        app.config.wheel_scroll_distance = Some(300 - percent / 2);
        app.set_active_scroll(0.0);
        let area = app.layout.text;
        let anchor = press_middle(&mut app, area);
        app.on_mouse_move(anchor.0, anchor.1 + 5.0);
        assert!(!app.middle_scroll_running());
        app.on_mouse_move(anchor.0, anchor.1 + 90.0);
        advance(&mut app, Duration::from_millis(16));
        let travel = source_scroll(&app);
        if percent == 100 {
            default_travel = travel;
        }
        assert!((travel - default_travel * f64::from(percent) / 100.0).abs() < 1e-6);
        app.on_mouse_up(MouseButton::Middle);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_overlay_does_not_fall_through_to_middle_column_selection() {
    let (mut app, dir) = document("middle-scroll-overlay", false);
    let area = app.layout.text;
    app.hits.merge_card = Some(area);
    let before = app.editor.active().unwrap().selections();
    app.on_mouse_move(area.x + 40.0, area.y + 30.0);
    app.on_mouse_down(MouseButton::Middle);
    assert!(app.scroll.middle.is_none());
    assert_eq!(app.pointer.drag, Drag::None);
    assert_eq!(app.editor.active().unwrap().selections(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reloading_configuration_and_switching_tabs_cancel_an_armed_session() {
    let (mut app, dir) = document("middle-scroll-configuration", false);
    let area = app.layout.text;
    press_middle(&mut app, area);
    let mut config = app.config.clone();
    config.middle_button_autoscroll = Some(false);
    app.adopt_config(config);
    assert!(app.scroll.middle.is_none());
    assert!(app.scroll.middle_cursor.is_none());

    app.config.middle_button_autoscroll = None;
    press_middle(&mut app, area);
    let path = dir.join("another.txt");
    std::fs::write(&path, "another document\n").unwrap();
    app.open_path(&path);
    app.advance_middle_scroll(Instant::now());
    assert!(app.scroll.middle.is_none());
    assert!(!app.middle_scroll_running());
    let _ = std::fs::remove_dir_all(&dir);
}
