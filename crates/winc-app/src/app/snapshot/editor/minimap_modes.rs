//! 源码缩略图的全篇映射、缓存失效、窗格隔离与滑块交互。

use super::*;
use winc_config::MinimapMode;
use winc_editor::panes::PaneId;

fn minimap_app(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("map.txt");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.minimap = Some(true);
    app.config.smooth_scrolling = Some(false);
    app.relayout();
    (app, dir)
}

fn stats(app: &App, pane: PaneId) -> Option<(usize, bool)> {
    app.caches.minimap.borrow().fit_stats(pane)
}

/// 每次至少绘制一帧，让变更后的缓存键参与比较；到完成即停，不依赖构建耗时。
fn finish(app: &mut App, panes: &[PaneId]) {
    for _ in 0..256 {
        paint(app);
        if panes
            .iter()
            .all(|&pane| stats(app, pane).is_some_and(|(_, done)| done))
        {
            return;
        }
    }
    panic!(
        "缩略图未完成：{:?}",
        panes
            .iter()
            .map(|&pane| stats(app, pane))
            .collect::<Vec<_>>()
    );
}

fn filled_at(app: &App, map: Rect, y: f32) -> bool {
    pixel(app, (map.x + 6.0, y)) != pixel(app, (map.x + 1.0, y))
}

#[test]
fn fit_updates_one_row_and_keeps_the_last_complete_image_during_rebuilds() {
    let (mut app, dir) = minimap_app("minimap-fit-edit", &"content\n".repeat(1600));
    app.config.word_wrap = Some(false);
    let pane = app.editor.panes.focused;
    finish(&mut app, &[pane]);
    let map = app.layout.minimap;
    let top = map.y + 16.0;
    let bottom = map.bottom() - 16.0;
    let builds = stats(&app, pane).unwrap().0;

    // 第一行只影响一个输出像素行，一帧就能完成，不依赖机器速度。
    app.select(0, 0);
    app.run(Command::Insert("中文🎯".into()));
    paint_once(&mut app);
    assert_eq!(stats(&app, pane), Some((builds + 1, true)));
    assert!(filled_at(&app, map, top) && filled_at(&app, map, bottom));

    // 换行改变映射，重建未完成时再编辑。顶部不能先变空，底部不能闪烁。
    app.select(0, 0);
    for _ in 0..2 {
        app.run(Command::Insert("\n".repeat(160)));
        paint_once(&mut app);
        assert!(!stats(&app, pane).unwrap().1);
        assert!(filled_at(&app, map, top) && filled_at(&app, map, bottom));
    }
    finish(&mut app, &[pane]);
    assert!(!filled_at(&app, map, top));
    assert!(filled_at(&app, map, bottom));

    // 新标签首帧不能露出旧文档底部，哪怕两张图尺寸相同。
    let empty = dir.join("empty.txt");
    std::fs::write(&empty, "\n".repeat(1600)).unwrap();
    app.open_path(&empty);
    paint_once(&mut app);
    assert!(!filled_at(&app, map, bottom));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_shows_both_ends_and_reuses_its_pixels_during_scroll_and_caret_moves() {
    // 中间大段为空，首尾都有内容；末尾不加换行，确保文档最后一行也有内容。
    let text = format!(
        "{}{}{}",
        "START\n".repeat(24),
        "\n".repeat(2000),
        "END\n".repeat(24)
    );
    let (mut app, dir) = minimap_app("minimap-fit-ends", text.trim_end_matches('\n'));
    let pane = app.editor.panes.focused;
    assert_eq!(app.config.minimap_mode, None);
    assert_eq!(
        app.config.minimap_mode.unwrap_or_default(),
        MinimapMode::Fit
    );
    finish(&mut app, &[pane]);
    let map = app.layout.minimap;
    let built = stats(&app, pane).unwrap();
    assert_eq!(app.minimap_view().0, 0);
    assert!(filled_at(&app, map, map.y + 3.0));
    assert!(filled_at(&app, map, map.bottom() - 3.0));
    assert!(!filled_at(&app, map, map.y + map.h * 0.5));

    let max = app.max_scroll_line();
    for fraction in [0.5, 1.0, 0.0] {
        app.set_active_scroll(max * fraction);
        finish(&mut app, &[pane]);
        assert_eq!(app.minimap_view().0, 0);
        assert_eq!(stats(&app, pane), Some(built));
        assert!(filled_at(&app, map, map.y + 3.0));
        assert!(filled_at(&app, map, map.bottom() - 3.0));
    }
    app.select(3, 3);
    finish(&mut app, &[pane]);
    assert_eq!(stats(&app, pane), Some(built));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_rebuilds_for_edits_folds_resize_and_theme_and_can_switch_to_fixed_scale() {
    let text = "content\n".repeat(1200);
    let (mut app, dir) = minimap_app("minimap-fit-invalidation", &text);
    let pane = app.editor.panes.focused;
    finish(&mut app, &[pane]);
    let mut builds = stats(&app, pane).unwrap().0;
    app.select(0, 0);
    app.run(Command::Insert("changed\n".into()));
    finish(&mut app, &[pane]);
    assert_eq!(stats(&app, pane), Some((builds + 1, true)));
    builds += 1;

    let rows = app.row_count();
    app.editor.active_mut().unwrap().fold_lines(10, 400);
    finish(&mut app, &[pane]);
    assert!(app.row_count() < rows);
    assert_eq!(stats(&app, pane), Some((builds + 1, true)));
    builds += 1;

    app.frame.renderer = Some(offscreen(&app, (SIZE.0, 620.0), SCALE));
    finish(&mut app, &[pane]);
    assert_eq!(stats(&app, pane), Some((builds + 1, true)));
    builds += 1;
    app.set_theme_choice(ThemeChoice::Dark);
    finish(&mut app, &[pane]);
    assert_eq!(stats(&app, pane), Some((builds + 1, true)));

    app.set_minimap_mode(MinimapMode::Fixed);
    let max = app.max_scroll_line();
    app.set_active_scroll(max);
    paint(&mut app);
    assert!(app.minimap_view().0 > 0);
    app.set_minimap_mode(MinimapMode::Fit);
    finish(&mut app, &[pane]);
    assert_eq!(app.minimap_view().0, 0);
    assert!((app.minimap_view().1.bottom() - app.layout.minimap.bottom()).abs() < 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_minimum_height_fit_slider_clicks_and_drags_without_jumping() {
    let (mut app, dir) = minimap_app("minimap-fit-drag", &"x\n".repeat(5000));
    paint(&mut app);
    let map = app.layout.minimap;
    let x = map.x + 8.0;
    let scroll = |app: &App| app.editor.active().unwrap().scroll_line;
    let center = |app: &App| {
        let slider = app.minimap_view().1;
        slider.y + slider.h / 2.0
    };
    assert!((app.minimap_view().1.h - 12.0).abs() < 0.01);
    let y = map.y + map.h * 0.6;
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.hover, Hover::Minimap);
    app.on_mouse_down(MouseButton::Left);
    let pressed = scroll(&app);
    assert!(pressed > 0.0);
    assert!((center(&app) - y).abs() < 0.1);
    app.on_mouse_move(x, y);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(scroll(&app), pressed);
    paint(&mut app);
    assert_eq!(scroll(&app), pressed);

    let slider = app.minimap_view().1;
    let grab = slider.y + 3.0;
    app.on_mouse_move(x, grab);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(scroll(&app), pressed);
    for delta in [-35.0, 20.0, 0.0] {
        app.on_mouse_move(x, grab + delta);
        assert!((app.minimap_view().1.y - slider.y - delta).abs() < 0.1);
    }
    assert!((scroll(&app) - pressed).abs() < 0.01);
    app.on_mouse_move(x, map.bottom() + 20.0);
    assert_eq!(scroll(&app), app.max_scroll_line());
    assert!((app.minimap_view().1.bottom() - map.bottom()).abs() < 0.1);
    app.on_mouse_move(x, map.y - 20.0);
    assert_eq!(scroll(&app), 0.0);
    app.on_mouse_up(MouseButton::Left);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_visible_panes_finish_and_retain_independent_fit_overviews() {
    let (mut app, dir) = minimap_app("minimap-fit-panes", &"left\n".repeat(1600));
    // 两个窗格都应超过缩略图 480px 的显示门槛，不依赖默认侧栏和卡片间距的边界。
    app.frame.renderer = Some(offscreen(&app, (1800.0, SIZE.1), SCALE));
    app.relayout();
    let left = app.editor.panes.focused;
    app.run_action(crate::keymap::Action::SplitRight);
    let right = app.editor.panes.focused;
    let path = dir.join("right.txt");
    std::fs::write(&path, "right\n".repeat(2200)).unwrap();
    app.open_path(&path);
    assert!(app.layout.minimap.w > 0.0);
    assert!(app.with_pane(left, |app| app.layout.minimap.w > 0.0));
    finish(&mut app, &[left, right]);
    let before = [stats(&app, left).unwrap(), stats(&app, right).unwrap()];
    for pane in [left, right, left, right] {
        app.focus_pane(pane);
        let max = app.max_scroll_line();
        app.set_active_scroll(max * 0.7);
        finish(&mut app, &[left, right]);
        assert_eq!(stats(&app, left), Some(before[0]));
        assert_eq!(stats(&app, right), Some(before[1]));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
