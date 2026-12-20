//! Markdown 模式按钮的窗口列对齐、实际点击与无右侧窗口按钮时的安全位置。

use super::*;

fn markdown_app(name: &str, controls: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("notes.md");
    std::fs::write(&path, "# Heading\n\nMarkdown text for mode controls.\n").unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.window.controls = controls;
    app.set_window_controls(WindowControls::default());
    app.set_preview_mode(winc_editor::PreviewMode::Source);
    app.frame.renderer = Some(offscreen(&app, (1000.0, 720.0), SCALE));
    paint(&mut app);
    (app, dir)
}

#[test]
fn markdown_controls_align_with_window_buttons_and_all_three_modes_are_clickable() {
    use winc_editor::PreviewMode::{Preview, Source, Split};

    let (mut app, dir) = markdown_app("markdown-controls-columns", true);
    let group = app.layout.preview;
    assert!(app.markdown_preview_controls());
    assert_eq!(group.x, app.layout.controls.x);
    assert_eq!(group.w, app.layout.controls.w);
    assert_eq!(group.y, app.layout.controls.bottom() + 2.0);
    assert!(group.y >= app.layout.top_bar.bottom());
    assert!(group.right() > app.tabs.view.right());
    for ((window, _), mode) in app.window_control_rects().zip(app.preview_segments()) {
        assert_eq!(window.x, mode.x);
        assert_eq!(window.w, mode.w);
    }
    assert_eq!(app.window_control_rects().count(), 3);
    // 激活按钮的实底必须最后盖住正文，不能只留下一个可点击但不可见的矩形。
    let selected = Color::hex(0xf020c0);
    Arc::make_mut(&mut app.palette).selected_inactive = selected;
    paint(&mut app);
    let source = app.preview_segments()[0];
    assert!(near(
        pixel(&app, (source.x + 4.0, source.bottom() - 6.0)),
        selected
    ));
    for (at, mode) in [(1, Split), (2, Preview), (0, Source)] {
        let button = app.preview_segments()[at];
        click(
            &mut app,
            (button.x + button.w / 2.0, button.y + button.h / 2.0),
        );
        paint(&mut app);
        assert_eq!(app.editor.active().unwrap().preview_mode(), mode);
        assert_eq!(app.layout.preview.y, group.y);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn aligned_markdown_controls_leave_the_full_tab_width_available() {
    let (mut app, dir) = markdown_app("markdown-controls-width", true);
    let md = app.editor.active().unwrap().id;
    let available = app.layout.tabs.w;
    app.open_path(&dir.join("a.txt"));
    paint(&mut app);
    assert_eq!(app.layout.tabs.w, available);
    for _ in 0..12 {
        app.new_file();
    }
    let index = app.editor.index_of(md).unwrap();
    app.activate_tab(index);
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    assert_eq!(app.layout.preview.y, app.layout.controls.bottom() + 2.0);
    assert_eq!(app.layout.tabs.w, available);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_or_left_window_buttons_keep_markdown_controls_in_a_safe_pane_column() {
    for (name, left) in [
        ("markdown-controls-native", false),
        ("markdown-controls-left", true),
    ] {
        let (mut app, dir) = markdown_app(name, left);
        if left {
            app.set_window_controls(WindowControls {
                left: WindowControl::ALL.to_vec(),
                right: Vec::new(),
            });
        }
        let md = app.editor.active().unwrap().id;
        for _ in 0..12 {
            app.new_file();
        }
        app.activate_tab(app.editor.index_of(md).unwrap());
        paint(&mut app);
        assert_eq!(app.layout.controls.w, 0.0);
        assert!(app.tabs.layout.wrapped);
        let group = app.layout.preview;
        assert!(group.w > 0.0);
        assert!(app.preview_controls_clip().contains(group.x, group.y));
        assert!(group.right() <= app.preview_controls_clip().right());
        assert!(app.tabs.view.right() + TAB_GAP <= group.x);
        assert!(
            app.hits
                .tabs
                .iter()
                .all(|hit| hit.tab.right() <= app.tabs.view.right() + 1.0)
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn markdown_controls_keep_search_below_them_and_stay_inside_split_panes() {
    let (mut app, dir) = markdown_app("markdown-controls-search-panes", true);
    assert!(app.run_action(crate::keymap::Action::Find));
    paint(&mut app);
    assert!(app.layout.search.y >= app.layout.preview.bottom() + 4.0);
    app.run_action(crate::keymap::Action::SplitRight);
    paint(&mut app);
    let left = app.panes.rects[0];
    let right = app.panes.rects[1];
    app.with_pane(left.id, |app| {
        assert!(app.markdown_preview_controls());
        assert!(app.layout.preview.w > 0.0);
        assert!(app.layout.preview.right() <= left.whole.right());
        assert!(app.layout.tabs.right() + TAB_GAP <= app.layout.preview.x);
    });
    app.with_pane(right.id, |app| {
        assert_eq!(app.layout.preview.x, app.layout.controls.x);
        assert_eq!(app.layout.preview.w, app.layout.controls.w);
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_controls_leave_both_minimap_tops_clickable_without_shifting_the_document() {
    use winc_editor::PreviewMode::{Preview, Source};

    let (mut app, dir) = markdown_app("markdown-controls-minimap-insets", true);
    app.config.minimap = Some(true);
    app.config.markdown_minimap = Some(true);
    app.config.minimap_mode = Some(winc_config::MinimapMode::Fit);
    app.run_action(crate::keymap::Action::SelectAll);
    let text: String = (0..180)
        .map(|i| {
            format!("Paragraph {i}: minimap navigation stays separate from mode controls.\n\n")
        })
        .collect();
    app.run(winc_editor::Command::Insert(text));
    app.select(0, 0);
    paint(&mut app);
    let document = app.layout.editor;
    for mode in [Source, Preview] {
        app.set_preview_mode(mode);
        for _ in 0..4 {
            app.wait_for_markdown();
            paint(&mut app);
        }
        let minimap = if mode == Source {
            app.layout.minimap
        } else {
            app.layout.markdown_minimap
        };
        assert!(minimap.w > 0.0 && minimap.h > 0.0);
        assert!(minimap.y >= app.layout.preview.bottom() + 4.0);
        assert_eq!(minimap.bottom(), app.layout.editor.bottom());
        assert_eq!(app.layout.editor, document);
        assert_eq!(minimap.intersect(app.layout.preview).h, 0.0);
        let before = minimap;
        paint(&mut app);
        let after = if mode == Source {
            app.layout.minimap
        } else {
            app.layout.markdown_minimap
        };
        assert_eq!(before, after, "重绘不能累计缩略图避让距离");
        if mode == Preview {
            let point = (minimap.x + minimap.w / 2.0, minimap.y + 1.0);
            app.on_mouse_move(point.0, point.1);
            assert_eq!(app.pointer.hover, Hover::MarkdownMinimap);
            click(&mut app, point);
            assert_eq!(app.editor.active().unwrap().preview_mode(), Preview);
            assert_eq!(app.preview.markdown.scroll(), 0.0);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
