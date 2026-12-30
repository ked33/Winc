//! 首行与后续标签行的 2px 留白，以及同一顶栏内窗口按钮的可用空间。

use super::*;

#[test]
fn compact_tab_rows_keep_two_pixel_padding_and_four_pixel_gaps() {
    let mut app = blank_app(false);
    app.config.ui_animations = Some(false);
    for _ in 0..12 {
        app.new_file();
    }
    app.frame.renderer = Some(offscreen(&app, (620.0, 640.0), SCALE));
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    assert!(app.layout.tabs.h >= 2.0 * TOP_BAR);
    let first = app.hits.tabs[0].tab;
    let next_row = app
        .hits
        .tabs
        .iter()
        .find(|hit| hit.tab.y > first.y)
        .unwrap()
        .tab;
    assert_eq!(next_row.y - first.bottom(), 4.0);
    for hit in &app.hits.tabs {
        let row = ((hit.tab.y - app.layout.tabs.y) / TOP_BAR).floor();
        let top = app.layout.tabs.y + row * TOP_BAR;
        assert_eq!(hit.tab.y - top, 2.0);
        assert_eq!(top + TOP_BAR - hit.tab.bottom(), 2.0);
        assert_eq!(hit.tab.h, TAB_HEIGHT);
    }
    for pair in app.tabs.layout.slots.windows(2) {
        if pair[0].y != pair[1].y {
            assert_eq!(pair[1].y - pair[0].y, 30.0);
        }
    }
    // 每行的按钮也必须完整落在该行中，不侵入上下两行的标签。
    let row = ((app.tabs.new_tab.y - app.layout.tabs.y) / TOP_BAR).floor();
    let top = app.layout.tabs.y + row * TOP_BAR;
    assert!(app.tabs.new_tab.y >= top);
    assert!(app.tabs.new_tab.bottom() <= top + TOP_BAR);
}

#[test]
fn the_first_compact_row_keeps_window_controls_inside_the_title_bar() {
    let mut app = blank_app(false);
    app.window.controls = true;
    app.config.ui_show_window_controls = Some(true);
    app.new_file();
    paint(&mut app);
    assert_eq!(app.layout.top_bar.h, 30.0);
    assert_eq!(app.layout.tabs.h, 30.0);
    assert_eq!(app.layout.editor.y, app.layout.top_bar.bottom());
    let tab = app.hits.tabs[0].tab;
    assert_eq!(tab.y - app.layout.tabs.y, 2.0);
    assert_eq!(app.layout.tabs.bottom() - tab.bottom(), 2.0);
    assert_eq!(app.window_control_rects().count(), 3);
    for (button, _) in app.window_control_rects() {
        assert!(button.y >= app.layout.top_bar.y);
        assert!(button.bottom() <= app.layout.top_bar.bottom());
    }
}

#[test]
fn hiding_window_controls_reclaims_wrapped_rows_and_clears_hit_areas() {
    let mut app = blank_app(false);
    app.window.controls = true;
    app.config.ui_animations = Some(false);
    app.config.ui_show_window_controls = Some(true);
    for _ in 0..12 {
        app.new_file();
    }
    app.frame.renderer = Some(offscreen(&app, (620.0, 640.0), SCALE));
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    let narrow = app.tabs.layout.width;
    let (button, control) = app.window_control_rects().next().unwrap();
    let (x, y) = (button.x + button.w / 2.0, button.y + button.h / 2.0);
    assert_eq!(app.hover_at(x, y), Hover::WindowControl(control));

    app.settings_toggle(Setting::ShowWindowControls);
    assert_eq!(app.tabs.layout.width, narrow + 90.0);
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    assert!(app.tabs.view.contains(x, y));
    assert_eq!(app.window_control_at(x, y), None);
    assert_eq!(app.window_control_areas().count(), 0);

    // 桌面把按钮移到左端时，隐藏的按钮也不能挤占侧栏开关和标签的位置。
    app.set_window_controls(WindowControls {
        left: WindowControl::ALL.to_vec(),
        right: Vec::new(),
    });
    assert_eq!(app.left_controls_end(), 0.0);
    assert_eq!(app.layout.controls_left.w, 0.0);
    app.settings_toggle(Setting::ShowWindowControls);
    assert!(app.left_controls_end() > 0.0);
    assert_eq!(app.window_control_rects().count(), 3);
    app.window.fullscreen = true;
    app.relayout();
    assert_eq!(app.left_controls_end(), 0.0);
    assert_eq!(app.window_control_areas().count(), 0);
}
