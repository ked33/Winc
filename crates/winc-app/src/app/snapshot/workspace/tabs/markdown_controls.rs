//! Markdown 模式按钮的状态栏位置、真实点击、布局恢复和当前窗格作用域。

use super::*;
use winc_editor::PreviewMode::{self, Preview, Source, Split};
use winc_i18n::t;
use winc_keymap::Action;

fn markdown_app(name: &str, controls: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("notes.md");
    std::fs::write(&path, "# Heading\n\nMarkdown text for mode controls.\n").unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_show_window_controls = Some(true);
    app.window.controls = controls;
    app.set_window_controls(WindowControls::default());
    app.set_preview_mode(Source);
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

fn status_rect(app: &App, item: StatusItem) -> Rect {
    app.hits
        .status
        .iter()
        .find_map(|&(rect, found)| (found == item).then_some(rect))
        .unwrap_or_else(|| panic!("missing status item: {item:?}"))
}

fn preview_hits(app: &App) -> Vec<(Rect, PreviewMode)> {
    app.hits
        .status
        .iter()
        .filter_map(|&(rect, item)| match item {
            StatusItem::Preview(mode) => Some((rect, mode)),
            _ => None,
        })
        .collect()
}

fn assert_status_controls(app: &App) -> [Rect; 3] {
    assert_eq!(app.layout.preview, Rect::default());
    assert_eq!(preview_hits(app).len(), 3);
    let buttons = [Source, Split, Preview].map(|mode| status_rect(app, StatusItem::Preview(mode)));
    let language = status_rect(app, StatusItem::Language);
    let settings = app
        .hits
        .status_buttons
        .iter()
        .find_map(|&(rect, action)| (action == Action::Settings).then_some(rect))
        .expect("missing settings button");
    let lock = status_rect(app, StatusItem::ReadOnly);
    assert!(language.right() <= buttons[0].x);
    for pair in buttons.windows(2) {
        assert!(pair[0].right() <= pair[1].x);
    }
    for button in buttons {
        for reference in [settings, lock] {
            assert_eq!(
                (button.w, button.h, button.y),
                (reference.w, reference.h, reference.y)
            );
        }
        assert_eq!(button.intersect(app.layout.status), button);
        assert_eq!(button.intersect(app.layout.window), button);
        assert_eq!(button.intersect(app.layout.editor).h, 0.0);
    }
    buttons
}

fn assert_no_preview_controls(app: &mut App, stale_point: (f32, f32)) {
    assert!(preview_hits(app).is_empty());
    assert_eq!(app.layout.preview, Rect::default());
    app.on_mouse_move(stale_point.0, stale_point.1);
    assert!(!matches!(
        app.pointer.hover,
        Hover::Status(StatusItem::Preview(_))
    ));
}

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

#[test]
fn status_lock_keeps_its_background_on_hover_and_clears_it_on_unlock() {
    use crate::theme::colors::ColorKey;

    let (mut app, dir) = markdown_app("markdown-status-lock-colors", true);
    let bar = Color::hex(0x102030);
    let hover = Color::hex(0x0088cc);
    let locked = Color::hex(0xcc5500);
    let selected = Color::hex(0x448822);
    let palette = Arc::make_mut(&mut app.palette);
    ColorKey::StatusBg.set(palette, bar);
    ColorKey::StatusHoverBg.set(palette, hover);
    ColorKey::StatusLockBg.set(palette, locked);
    ColorKey::StatusSelectedBg.set(palette, selected);
    let sample = |app: &App, item| {
        let rect = status_rect(app, item);
        pixel(app, (rect.x + 3.0, rect.bottom() - 5.0))
    };
    let lock = StatusItem::ReadOnly;
    let (x, y) = center(status_rect(&app, lock));
    app.on_mouse_move(x, y);
    paint(&mut app);
    assert!(near(sample(&app, lock), hover));
    app.toggle_read_only();
    paint(&mut app);
    assert!(near(sample(&app, lock), locked));
    app.on_mouse_move(app.layout.editor.x + 20.0, app.layout.editor.y + 20.0);
    paint(&mut app);
    assert!(near(sample(&app, lock), locked));
    assert!(near(sample(&app, StatusItem::Preview(Source)), selected));
    app.toggle_read_only();
    paint(&mut app);
    assert!(near(sample(&app, lock), bar));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_status_controls_follow_language_and_all_three_modes_are_clickable() {
    for wrapped in [false, true] {
        let name = if wrapped {
            "markdown-status-controls-wrapped"
        } else {
            "markdown-status-controls-single"
        };
        let (mut app, dir) = markdown_app(name, true);
        if wrapped {
            add_drafts(&mut app, 12);
        }
        assert_eq!(app.tabs.layout.wrapped, wrapped);
        let buttons = assert_status_controls(&app);

        // 激活按钮必须有实底；布局、命中与提示共用状态栏的同一矩形。
        let selected = Color::hex(0xf020c0);
        Arc::make_mut(&mut app.palette).selected_inactive = selected;
        paint(&mut app);
        assert!(near(
            pixel(&app, (buttons[0].x + 3.0, buttons[0].bottom() - 5.0)),
            selected
        ));
        for (mode, button) in [Source, Split, Preview].into_iter().zip(buttons) {
            let point = center(button);
            app.on_mouse_move(point.0, point.1);
            assert_eq!(app.pointer.hover, Hover::Status(StatusItem::Preview(mode)));
            let (rect, tip) = crate::view::tests::tooltip(&app).unwrap();
            assert_eq!(rect, button);
            let expected = match mode {
                Source => t!("preview-mode-source"),
                Split => t!("preview-mode-split"),
                Preview => t!("preview-mode-preview"),
            };
            assert!(tip.starts_with(expected));
        }

        // 按下不执行，拖出再松开取消；在原按钮内松开才切换模式。
        let point = center(buttons[1]);
        app.on_mouse_move(point.0, point.1);
        app.on_mouse_down(MouseButton::Left);
        assert_eq!(app.editor.active().unwrap().preview_mode(), Source);
        app.on_mouse_move(app.layout.editor.x + 20.0, app.layout.editor.y + 20.0);
        app.on_mouse_up(MouseButton::Left);
        paint(&mut app);
        assert_eq!(app.editor.active().unwrap().preview_mode(), Source);
        for mode in [Split, Preview, Source] {
            let button = status_rect(&app, StatusItem::Preview(mode));
            click(&mut app, center(button));
            paint(&mut app);
            assert_eq!(app.editor.active().unwrap().preview_mode(), mode);
            assert_eq!(app.tabs.layout.wrapped, wrapped);
            assert_status_controls(&app);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn markdown_status_controls_leave_the_full_tab_width_for_single_and_multiple_rows() {
    for (name, controls, left) in [
        ("markdown-status-width-right", true, false),
        ("markdown-status-width-native", false, false),
        ("markdown-status-width-left", true, true),
    ] {
        let (mut app, dir) = markdown_app(name, controls);
        if left {
            app.set_window_controls(WindowControls {
                left: WindowControl::ALL.to_vec(),
                right: Vec::new(),
            });
            paint(&mut app);
        }
        let md = app.editor.active().unwrap().id;
        let full_width = app.layout.tabs.w;
        assert!(!app.tabs.layout.wrapped);
        assert_status_controls(&app);
        app.open_path(&dir.join("a.txt"));
        paint(&mut app);
        assert_eq!(app.layout.tabs.w, full_width);
        assert!(preview_hits(&app).is_empty());
        app.activate_tab(app.editor.index_of(md).unwrap());
        add_drafts(&mut app, 12);
        assert!(app.tabs.layout.wrapped);
        assert_eq!(app.layout.tabs.w, full_width);
        assert_status_controls(&app);
        close_drafts(&mut app);
        assert!(!app.tabs.layout.wrapped);
        assert_eq!(app.layout.tabs.w, full_width);
        assert_status_controls(&app);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn markdown_status_controls_clear_when_the_document_or_status_bar_is_unavailable() {
    let (mut app, dir) = markdown_app("markdown-status-controls-clear", true);
    let md = app.editor.active().unwrap().id;
    let stale = center(assert_status_controls(&app)[0]);
    app.open_path(&dir.join("a.txt"));
    paint(&mut app);
    assert_no_preview_controls(&mut app, stale);
    app.activate_tab(app.editor.index_of(md).unwrap());
    paint(&mut app);
    assert_status_controls(&app);

    app.config.status_bar = Some(false);
    paint(&mut app);
    assert_no_preview_controls(&mut app, stale);
    assert!(app.hits.status.is_empty());
    app.config.status_bar = None;
    paint(&mut app);
    assert_status_controls(&app);

    app.open_prompt(PromptKind::VimCommand, crate::field::TextField::default());
    paint(&mut app);
    assert!(app.vim_prompt_open());
    assert_no_preview_controls(&mut app, stale);
    assert!(app.hits.status.is_empty());
    app.close_prompt();
    paint(&mut app);
    assert_status_controls(&app);

    close_drafts(&mut app);
    app.close_tab(0);
    paint(&mut app);
    assert!(app.editor.active().is_none());
    assert_no_preview_controls(&mut app, stale);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_status_controls_change_only_the_document_in_the_focused_pane() {
    let (mut app, dir) = markdown_app("markdown-status-controls-panes", true);
    let first = app.editor.active().unwrap().id;
    let other_path = dir.join("other.md");
    std::fs::write(&other_path, "# Other pane\n\nIndependent Markdown.\n").unwrap();
    assert!(app.run_action(crate::keymap::Action::SplitRight));
    app.open_path(&other_path);
    app.set_preview_mode(Source);
    let second = app.editor.active().unwrap().id;
    assert_ne!(first, second);
    add_drafts(&mut app, 12);
    let left = app.panes.rects[0];
    let right = app.panes.rects[1];
    assert_eq!(app.editor.panes.focused, right.id);
    assert!(app.tabs.layout.wrapped);
    let button = assert_status_controls(&app)[1];
    click(&mut app, center(button));
    paint(&mut app);
    assert_eq!(app.editor.document(second).unwrap().preview_mode(), Split);
    assert_eq!(app.editor.document(first).unwrap().preview_mode(), Source);

    app.focus_pane(left.id);
    paint(&mut app);
    assert_eq!(app.editor.active().unwrap().id, first);
    assert!(!app.tabs.layout.wrapped);
    let button = assert_status_controls(&app)[2];
    click(&mut app, center(button));
    paint(&mut app);
    assert_eq!(app.editor.document(first).unwrap().preview_mode(), Preview);
    assert_eq!(app.editor.document(second).unwrap().preview_mode(), Split);
    assert_eq!(
        preview_hits(&app).len(),
        3,
        "后台窗格不能重复登记状态栏按钮"
    );
    app.with_pane(right.id, |app| {
        assert_eq!(app.layout.preview, Rect::default());
        assert!(app.tabs.layout.wrapped);
    });

    app.open_path(&dir.join("a.txt"));
    paint(&mut app);
    assert!(preview_hits(&app).is_empty());
    app.focus_pane(right.id);
    paint(&mut app);
    assert_eq!(app.editor.active().unwrap().id, second);
    assert_status_controls(&app);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn markdown_status_controls_leave_minimap_tops_and_heading_uncovered() {
    for wrapped in [false, true] {
        let name = if wrapped {
            "markdown-status-minimap-wrapped"
        } else {
            "markdown-status-minimap-single"
        };
        let (mut app, dir) = markdown_app(name, true);
        app.config.minimap = Some(true);
        app.config.markdown_minimap = Some(true);
        app.config.minimap_mode = Some(winc_config::MinimapMode::Fit);
        app.run_action(crate::keymap::Action::SelectAll);
        let mut text = "# Heading\n\n".to_owned();
        text.extend((0..180).map(|i| {
            format!("Paragraph {i}: minimap navigation stays separate from mode controls.\n\n")
        }));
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
            for button in assert_status_controls(&app) {
                assert_eq!(minimap.intersect(button).h, 0.0);
            }
            paint(&mut app);
            let after = if mode == Source {
                app.layout.minimap
            } else {
                app.layout.markdown_minimap
            };
            assert_eq!(minimap, after, "重绘不能移动正文或缩略图顶部");
            if mode == Preview {
                let laid = app.preview.markdown.layout.as_ref().unwrap();
                let area = app.preview.markdown.area;
                let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
                let width = image.width as usize;
                let x = (laid.left * SCALE) as usize
                    ..((laid.left + 150.0).min(area.right() - laid.pad) * SCALE) as usize;
                let top = ((area.y + laid.pad) * SCALE) as usize;
                let bottom = top + (laid.blocks[0].block.height * SCALE) as usize;
                let background = image.pixels[(area.y * SCALE) as usize * width + x.start];
                assert!(
                    (top..bottom)
                        .any(|y| x.clone().any(|x| image.pixels[y * width + x] != background)),
                    "正文顶部的标题必须仍可见"
                );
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
fn markdown_status_controls_keep_the_bottom_position_through_tab_layout_changes() {
    let (mut app, dir) = markdown_app("markdown-status-layout-transitions", true);
    let original = assert_status_controls(&app);
    add_drafts(&mut app, 12);
    assert!(app.tabs.layout.wrapped);
    assert_eq!(assert_status_controls(&app), original);
    resize(&mut app, (3000.0, 720.0));
    assert!(!app.tabs.layout.wrapped);
    assert_status_controls(&app);
    resize(&mut app, (1000.0, 720.0));
    assert!(app.tabs.layout.wrapped);
    assert_eq!(assert_status_controls(&app), original);
    app.config.wrap_tabs = Some(false);
    paint(&mut app);
    assert!(!app.tabs.layout.wrapped);
    assert!(app.tabs.list.is_some());
    assert_eq!(assert_status_controls(&app), original);
    app.config.wrap_tabs = None;
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    assert_eq!(assert_status_controls(&app), original);
    resize(&mut app, (1000.0, 110.0));
    assert!(!app.tabs.layout.wrapped);
    assert_status_controls(&app);
    resize(&mut app, (1000.0, 720.0));
    assert!(app.tabs.layout.wrapped);
    assert_eq!(assert_status_controls(&app), original);
    close_drafts(&mut app);
    assert!(!app.tabs.layout.wrapped);
    assert_eq!(assert_status_controls(&app), original);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn narrow_markdown_status_controls_are_complete_and_do_not_overlap_or_hit_offscreen() {
    let (mut app, dir) = markdown_app("markdown-status-controls-narrow", true);
    assert_status_controls(&app);
    for width in [620.0, 360.0, 160.0] {
        resize(&mut app, (width, 420.0));
        let hits = preview_hits(&app);
        let count = hits.len();
        assert!(matches!(count, 0 | 3), "不能留下残缺的模式按钮组");
        if !hits.is_empty() {
            for (button, mode) in hits {
                assert_eq!(button.intersect(app.layout.status), button);
                assert_eq!(button.intersect(app.layout.window), button);
                for &(other, item) in &app.hits.status {
                    if item != StatusItem::Preview(mode) {
                        assert_eq!(button.intersect(other).w, 0.0, "状态项不能互相重叠");
                    }
                }
                let point = center(button);
                app.on_mouse_move(point.0, point.1);
                assert_eq!(app.pointer.hover, Hover::Status(StatusItem::Preview(mode)));
            }
        }
        paint(&mut app);
        assert_eq!(preview_hits(&app).len(), count);
        assert_eq!(app.layout.preview, Rect::default());
    }
    resize(&mut app, (1000.0, 720.0));
    assert_status_controls(&app);
    let _ = std::fs::remove_dir_all(dir);
}
