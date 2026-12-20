//! 多行标签的实际绘制、空间回退和各窗格独立布局。

use super::*;

fn open_tabs(app: &mut App, prefix: &str, count: usize) {
    for i in 0..count {
        let index = app.editor.new_untitled();
        app.editor.documents[index].title = Some(format!("{prefix}-document-{i}.txt"));
    }
}

fn resize(app: &mut App, size: (f32, f32)) {
    app.frame.renderer = Some(offscreen(app, size, SCALE));
    paint(app);
}

#[test]
fn wraps_by_default_and_every_row_is_visible_and_clickable() {
    let mut app = blank_app(false);
    open_tabs(&mut app, "wrap", 8);
    resize(&mut app, (620.0, 640.0));
    assert!(app.tabs.layout.wrapped);
    assert_eq!(app.hits.tabs.len(), app.editor.tab_count());
    assert_eq!(app.tabs.max_scroll(), 0.0);
    assert_eq!(app.tabs.scroll, 0.0);
    assert!(app.tabs.list.is_none());
    assert!(app.layout.editor.y >= app.layout.tabs.bottom());
    for hit in &app.hits.tabs {
        let point = (hit.tab.x + 20.0, hit.tab.y + hit.tab.h / 2.0);
        assert_eq!(app.tab_at(point.0, point.1), Some((hit.index, false)));
        assert!(hit.tab.right() <= app.tabs.view.right() + 1.0);
        assert!(hit.tab.bottom() <= app.tabs.view.bottom());
    }
    let last = app.hits.tabs.last().unwrap().tab;
    assert!(last.y > app.hits.tabs[0].tab.y);
    assert!(app.tabs.new_tab.y + app.tabs.new_tab.h / 2.0 >= last.y + last.h / 2.0);
    let first_position = app.hits.tabs[0].tab;
    app.activate_tab(0);
    paint(&mut app);
    assert_eq!(app.hits.tabs[0].tab, first_position);
}

#[test]
fn falls_back_for_short_windows_and_recovers_without_stale_scroll() {
    let mut app = blank_app(false);
    open_tabs(&mut app, "wrap", 8);
    resize(&mut app, (620.0, 640.0));
    assert!(app.tabs.layout.wrapped);
    resize(&mut app, (620.0, 150.0));
    assert!(!app.tabs.layout.wrapped);
    assert_eq!(app.layout.tabs.h, TOP_BAR);
    assert!(app.tabs.list.is_some());
    resize(&mut app, (620.0, 640.0));
    assert!(app.tabs.layout.wrapped);
    assert_eq!(app.tabs.scroll, 0.0);
    app.config.wrap_tabs = Some(false);
    paint(&mut app);
    assert!(!app.tabs.layout.wrapped);
    assert_eq!(app.layout.tabs.h, TOP_BAR);
    app.config.wrap_tabs = None;
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
}

#[test]
fn split_panes_have_independent_row_counts_and_paint_without_font_reentry() {
    let mut app = blank_app(false);
    open_tabs(&mut app, "left", 5);
    app.run_action(crate::keymap::Action::SplitRight);
    open_tabs(&mut app, "right", 5);
    resize(&mut app, (1080.0, 720.0));
    let focused = app.editor.panes.focused;
    assert_eq!(app.panes.rects.len(), 2);
    for rects in app.panes.rects.clone() {
        assert!(rects.tabs.h > TOP_BAR);
        assert!(rects.editor.y >= rects.tabs.bottom());
        app.with_pane(rects.id, |app| {
            assert!(app.tabs.layout.wrapped);
            assert_eq!(app.layout.tabs.h, app.tabs.layout.height);
            assert_eq!(app.tabs.max_scroll(), 0.0);
        });
    }
    paint(&mut app);
    assert_eq!(app.editor.panes.focused, focused);
}

#[test]
fn long_names_are_elided_before_wrapping_and_leave_room_for_new_tab() {
    let mut app = blank_app(false);
    open_tabs(&mut app, &"long-name-".repeat(30), 4);
    resize(&mut app, (620.0, 640.0));
    assert!(app.tabs.layout.wrapped);
    assert_eq!(app.hits.tabs.len(), 4);
    assert!(app.hits.tabs.iter().all(|hit| hit.elided));
    assert!(app.tabs.new_tab.right() <= app.tabs.view.right() + 1.0);
    let last = app.hits.tabs.last().unwrap().tab;
    assert!(last.right() + TAB_GAP <= app.tabs.new_tab.x + 1.0);
}

#[test]
fn a_tab_switcher_clamped_into_a_small_window_stays_anchored_when_it_shrinks() {
    let mut app = blank_app(false);
    open_tabs(&mut app, "wrap", PICKER_MAX_ROWS + 2);
    resize(&mut app, (640.0, 360.0));
    app.switch_tab(false);
    let top = app.tab_switch_layout().unwrap().card.y;
    assert!(top < app.layout.editor.y + 8.0);
    for _ in 0..3 {
        app.close_tab(app.editor.tab_count() - 1);
        assert_eq!(app.tab_switch_layout().unwrap().card.y, top);
    }
}

#[test]
fn every_wrapped_row_matches_the_first_rows_background_height_and_label_rendering() {
    for dark in [false, true] {
        let mut app = blank_app(dark);
        app.config.ui_animations = Some(false);
        let palette = Arc::make_mut(&mut app.palette);
        palette.frame_bg = Color::hex(0x902010);
        palette.editor_bg = Color::hex(0x204060);
        for _ in 0..12 {
            let index = app.editor.new_untitled();
            app.editor.documents[index].title = Some("row-style.txt".to_owned());
        }
        app.activate_tab(1);
        resize(&mut app, (620.0, 640.0));
        assert!(app.tabs.layout.wrapped);
        let rows = (app.layout.tabs.h / TOP_BAR) as usize;
        assert!(rows >= 3);
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let at = |x: f32, y: f32| {
            image.pixels[(y * SCALE) as usize * image.width as usize + (x * SCALE) as usize]
        };
        let crop = |rect: Rect| {
            let x = (rect.x * SCALE).round() as usize;
            let y = (rect.y * SCALE).round() as usize;
            let w = (rect.w * SCALE).round() as usize;
            let h = (rect.h * SCALE).round() as usize;
            let mut pixels = Vec::with_capacity(w * h);
            for row in y..y + h {
                let start = row * image.width as usize + x;
                pixels.extend_from_slice(&image.pixels[start..start + w]);
            }
            pixels
        };
        let first = app.hits.tabs[0].tab;
        assert_eq!(app.hits.tabs[1].tab.y, first.y);
        let first_pixels = crop(first);
        for row in 0..rows {
            let top = app.layout.tabs.y + row as f32 * TOP_BAR;
            assert!(near(
                at(app.tabs.view.x + 2.0, top + 1.0),
                app.palette.editor_bg
            ));
            let hit = app
                .hits
                .tabs
                .iter()
                .find(|hit| hit.tab.y >= top && hit.tab.y < top + TOP_BAR)
                .unwrap();
            assert_eq!(hit.tab.h, TAB_HEIGHT);
            assert_eq!(hit.tab.y - first.y, row as f32 * TOP_BAR);
            // 相同名称、相同非活动状态的标签应得到相同的文字、图标和内边距像素。
            assert_ne!(Some(hit.index), app.editor.active);
            assert_eq!(hit.tab.w, first.w);
            assert_eq!(
                crop(hit.tab),
                first_pixels,
                "第 {} 行样式与首行不同",
                row + 1
            );
        }
    }
}

#[test]
fn wrapped_background_keeps_full_width_when_svg_preview_narrows_the_editor() {
    let dir = sample_folder("wrapped-svg-row-background");
    let path = dir.join("row.svg");
    std::fs::write(
        &path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"/>"#,
    )
    .unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    let palette = Arc::make_mut(&mut app.palette);
    palette.frame_bg = Color::hex(0x902010);
    palette.editor_bg = Color::hex(0x204060);
    open_tabs(&mut app, "svg-row", 8);
    app.activate_tab(0);
    app.set_preview_mode(winc_editor::PreviewMode::Split);
    resize(&mut app, (1000.0, 780.0));
    assert!(app.tabs.layout.wrapped);
    assert!(app.layout.split.w > 0.0);
    // 避开首行右上角的 10px 圆角遮罩，仍在缩窄后的正文右侧取样。
    let x = app.layout.top_bar.right() - 24.0;
    assert!(x > app.layout.editor.right());
    for row in 0..(app.layout.tabs.h / TOP_BAR) as usize {
        let y = app.layout.tabs.y + row as f32 * TOP_BAR + 1.0;
        assert!(
            near(pixel(&app, (x, y)), app.palette.editor_bg),
            "第 {} 行右侧背景与首行不同",
            row + 1
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
