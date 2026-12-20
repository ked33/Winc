//! Markdown 模式按钮的单行兼容、多行窗口列对齐和真实点击。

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
    resize(&mut app, (1000.0, 720.0));
    (app, dir)
}

fn resize(app: &mut App, size: (f32, f32)) {
    app.frame.renderer = Some(offscreen(app, size, SCALE));
    paint(app);
}

fn add_drafts(app: &mut App, count: usize) {
    let md = app.editor.active().unwrap().id;
    for _ in 0..count {
        app.new_file();
    }
    app.activate_tab(app.editor.index_of(md).unwrap());
    paint(app);
}

fn close_drafts(app: &mut App) {
    let md = app.editor.active().unwrap().id;
    let others = app
        .editor
        .documents
        .iter()
        .filter(|doc| doc.id != md)
        .map(|doc| doc.id)
        .collect();
    app.close_tabs(others);
    assert_eq!(app.editor.tab_count(), 1);
    app.activate_tab(app.editor.index_of(md).unwrap());
    paint(app);
}

fn assert_inline(app: &App) {
    let group = app.layout.preview;
    assert!(!app.tabs.layout.wrapped);
    assert!(!app.markdown_preview_controls());
    assert_eq!(app.layout.tabs.h, TOP_BAR);
    assert_eq!(group.w, crate::layout::PREVIEW_GROUP_W);
    assert_eq!(group.x, app.layout.tabs.right() + TAB_GAP);
    assert_eq!(group.y, app.layout.tabs.y + (TOP_BAR - BUTTON) / 2.0);
    assert!(group.bottom() <= app.layout.tabs.bottom());
    assert_eq!(
        app.preview_segments(),
        crate::layout::preview_segments(group)
    );
}

fn assert_window_aligned(app: &App) {
    let group = app.layout.preview;
    assert!(app.tabs.layout.wrapped);
    assert!(app.layout.tabs.h > TOP_BAR);
    assert!(app.markdown_preview_controls());
    assert_eq!(group.x, app.layout.controls.x);
    assert_eq!(group.w, app.layout.controls.w);
    assert_eq!(group.y, app.layout.controls.bottom() + 2.0);
    assert!(group.y >= app.layout.top_bar.bottom());
    assert_eq!(app.window_control_rects().count(), 3);
    for ((window, _), mode) in app.window_control_rects().zip(app.preview_segments()) {
        assert_eq!(window.x, mode.x);
        assert_eq!(window.w, mode.w);
    }
}

#[test]
fn markdown_controls_move_only_for_multiple_rows_and_all_three_modes_are_clickable() {
    use winc_editor::PreviewMode::{Preview, Source, Split};

    for wrapped in [false, true] {
        let name = if wrapped {
            "markdown-controls-columns-wrapped"
        } else {
            "markdown-controls-columns-single"
        };
        let (mut app, dir) = markdown_app(name, true);
        if wrapped {
            add_drafts(&mut app, 12);
            assert_window_aligned(&app);
            assert!(app.layout.preview.right() > app.tabs.view.right());
        } else {
            assert_inline(&app);
        }
        let group = app.layout.preview;
        // 两种布局都必须显示可点击按钮的实底，不能只留下不可见的命中矩形。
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
            assert_eq!(app.layout.preview, group);
            if wrapped {
                assert_window_aligned(&app);
            } else {
                assert_inline(&app);
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn only_multiline_markdown_controls_leave_the_full_tab_width_available() {
    let (mut app, dir) = markdown_app("markdown-controls-width", true);
    assert_inline(&app);
    let md = app.editor.active().unwrap().id;
    let single_width = app.layout.tabs.w;
    let reserved = crate::layout::PREVIEW_GROUP_W + TAB_GAP;
    app.open_path(&dir.join("a.txt"));
    paint(&mut app);
    let full_width = app.layout.tabs.w;
    assert_eq!(full_width, single_width + reserved);
    app.activate_tab(app.editor.index_of(md).unwrap());
    add_drafts(&mut app, 12);
    assert_window_aligned(&app);
    assert_eq!(app.layout.tabs.w, full_width);
    close_drafts(&mut app);
    assert_inline(&app);
    assert_eq!(app.layout.tabs.w, single_width);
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
            paint(&mut app);
        }
        assert_inline(&app);
        add_drafts(&mut app, 12);
        assert_eq!(app.layout.controls.w, 0.0);
        assert!(app.tabs.layout.wrapped);
        assert!(app.markdown_preview_controls());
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
        close_drafts(&mut app);
        assert_inline(&app);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn markdown_controls_keep_search_below_them_and_follow_each_split_panes_rows() {
    let (mut app, dir) = markdown_app("markdown-controls-search-panes", true);
    assert_inline(&app);
    assert!(app.run_action(crate::keymap::Action::Find));
    paint(&mut app);
    assert!(app.layout.search.y >= app.layout.preview.bottom() + 4.0);
    app.run_action(crate::keymap::Action::SplitRight);
    paint(&mut app);
    add_drafts(&mut app, 12);
    let left = app.panes.rects[0];
    let right = app.panes.rects[1];
    app.with_pane(left.id, |app| {
        assert_inline(app);
        assert!(app.layout.preview.right() <= left.whole.right());
    });
    app.with_pane(right.id, |app| {
        assert_window_aligned(app);
        assert!(app.layout.preview.right() <= right.whole.right());
        assert!(app.layout.search.y >= app.layout.preview.bottom() + 4.0);
    });
    paint(&mut app);
    app.with_pane(left.id, |app| assert_inline(app));
    app.with_pane(right.id, |app| assert_window_aligned(app));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_controls_leave_both_minimap_tops_clickable_without_shifting_the_document() {
    use winc_editor::PreviewMode::{Preview, Source};

    for wrapped in [false, true] {
        let name = if wrapped {
            "markdown-controls-minimap-wrapped"
        } else {
            "markdown-controls-minimap-single"
        };
        let (mut app, dir) = markdown_app(name, true);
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
        if wrapped {
            add_drafts(&mut app, 12);
        } else {
            paint(&mut app);
        }
        assert_eq!(app.tabs.layout.wrapped, wrapped);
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
            assert_eq!(minimap.y, app.layout.editor.y);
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
}

#[test]
fn markdown_controls_recover_when_resizing_closing_tabs_or_disabling_wrap() {
    let (mut app, dir) = markdown_app("markdown-controls-layout-transitions", true);
    assert_inline(&app);
    add_drafts(&mut app, 12);
    assert_window_aligned(&app);
    resize(&mut app, (3000.0, 720.0));
    assert_inline(&app);
    resize(&mut app, (1000.0, 720.0));
    assert_window_aligned(&app);
    app.config.wrap_tabs = Some(false);
    paint(&mut app);
    assert_inline(&app);
    assert!(app.tabs.list.is_some());
    app.config.wrap_tabs = None;
    paint(&mut app);
    assert_window_aligned(&app);
    resize(&mut app, (1000.0, 110.0));
    assert_inline(&app);
    assert!(app.tabs.list.is_some());
    resize(&mut app, (1000.0, 720.0));
    assert_window_aligned(&app);
    close_drafts(&mut app);
    assert_inline(&app);
    add_drafts(&mut app, 12);
    assert_window_aligned(&app);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_controls_do_not_oscillate_when_only_the_inline_controls_cause_overflow() {
    let (mut app, dir) = markdown_app("markdown-controls-threshold-stability", true);
    app.config.tab_max_width = Some(80);
    add_drafts(&mut app, 1);
    let reserved = crate::layout::PREVIEW_GROUP_W + TAB_GAP;
    let raw = app.layout.tabs.w + reserved;
    let content =
        app.tabs.widths.iter().sum::<f32>() + app.editor.tab_count() as f32 * TAB_GAP + BUTTON;
    // 标签本身能在完整栏宽内放一行，但旧版内联按钮占用的 96px 会造成横向溢出。
    let width = 1000.0 - raw + content + 20.0;
    resize(&mut app, (width, 720.0));
    assert_inline(&app);
    assert!(content <= app.layout.tabs.w + reserved);
    assert!(content > app.layout.tabs.w + 1.0);
    assert!(app.tabs.list.is_some());
    let group = app.layout.preview;
    let tabs = app.layout.tabs;
    let document = app.layout.editor;
    for _ in 0..8 {
        paint(&mut app);
        assert_inline(&app);
        assert!(app.tabs.list.is_some());
        assert_eq!(app.layout.preview, group);
        assert_eq!(app.layout.tabs, tabs);
        assert_eq!(app.layout.editor, document);
    }
    let _ = std::fs::remove_dir_all(dir);
}
