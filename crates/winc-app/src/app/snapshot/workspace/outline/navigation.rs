//! 侧栏标题跳转一次对齐视口顶部，用户继续滚动或切换文档后不再追随旧目标。

use super::*;
use winc_editor::PreviewMode;
use winit::keyboard::{Key, NamedKey};

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.wait_for_markdown();
        app.prepare_frame();
        paint(app);
    }
}

fn markdown_app(name: &str, text: &str, mode: PreviewMode) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("outline.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.smooth_caret_enabled = Some(false);
    app.run_action(Action::ShowOutline);
    app.set_preview_mode(mode);
    settle(&mut app);
    (app, dir)
}

fn preview_top(app: &App, name: &str) -> f32 {
    let doc = app.editor.active().unwrap();
    let text = doc.text().rope().unwrap().to_string();
    let source = text.find(name).unwrap();
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let block = laid
        .ranges
        .iter()
        .position(|range| range.contains(&source))
        .unwrap();
    laid.pad + laid.tops[block]
}

fn assert_top(app: &App, index: usize, mode: PreviewMode) {
    let symbol = &app.panels.outline.items[index];
    let doc = app.editor.active().unwrap();
    assert!(doc.selection.is_empty(), "点击大纲标题后不应选中标题文本");
    let caret = doc.text().pos_to_line_col(doc.selection.head);
    assert_eq!(caret, (symbol.line, symbol.col));
    if mode != PreviewMode::Preview {
        assert!((doc.scroll_line - doc.row_of(symbol.line) as f64).abs() < 0.01);
    }
    if mode != PreviewMode::Source {
        assert!((app.preview.markdown.scroll() - preview_top(app, &symbol.name)).abs() < 0.1);
    }
}

#[test]
fn clicking_or_pressing_enter_on_a_heading_aligns_it_once_in_each_view() {
    let text = format!(
        "# First\n\nOpening.\n\n## Visible\n\n{}\n# Last\n",
        "A paragraph in the document.\n\n".repeat(90)
    );
    for (mode, name) in [
        (PreviewMode::Source, "outline-top-source"),
        (PreviewMode::Preview, "outline-top-preview"),
        (PreviewMode::Split, "outline-top-split"),
    ] {
        let (mut app, dir) = markdown_app(name, &text, mode);
        assert_eq!(row_names(&app), ["First", "Visible", "Last"]);
        // 第二个标题已经可见，仍应对齐顶部，不只是保证它出现在视口里。
        if mode != PreviewMode::Source {
            assert!(preview_top(&app, "Visible") < app.preview.markdown.area.h);
        }
        let row = app
            .hits
            .outline
            .iter()
            .find(|(_, target)| *target == OutlineTarget::Row(1))
            .unwrap()
            .0;
        click(&mut app, (row.x + row.w / 2.0, row.y + row.h / 2.0));
        settle(&mut app);
        assert_top(&app, 1, mode);

        // 键盘回车采用同一跳转入口，末尾标题下方补足空间也能顶齐。
        app.focus = Focus::Outline;
        app.panels.outline.selected = Some(2);
        app.outline_key(&Key::Named(NamedKey::Enter));
        settle(&mut app);
        assert_top(&app, 2, mode);
        paint(&mut app);
        paint(&mut app);
        assert_top(&app, 2, mode);
        if mode == PreviewMode::Split {
            // 前文高度随字号重排，分栏同步仍保持这次标题定位。
            app.config.markdown_size = Some(app.fonts.code + 3.0);
            settle(&mut app);
            assert_top(&app, 2, mode);
        }

        let area = if mode == PreviewMode::Source {
            app.layout.text
        } else {
            app.preview.markdown.area
        };
        let before = if mode == PreviewMode::Source {
            app.editor.active().unwrap().scroll_line
        } else {
            f64::from(app.preview.markdown.scroll())
        };
        app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
        app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            0.0, 120.0,
        )));
        let after = if mode == PreviewMode::Source {
            app.editor.active().unwrap().scroll_line
        } else {
            f64::from(app.preview.markdown.scroll())
        };
        assert!(after < before, "滚轮应离开目标标题: {mode:?}");
        settle(&mut app);
        let kept = if mode == PreviewMode::Source {
            app.editor.active().unwrap().scroll_line
        } else {
            f64::from(app.preview.markdown.scroll())
        };
        assert!(
            (kept - after).abs() < 0.1,
            "手动滚动后不能被旧跳转拉回: {mode:?}"
        );
        if mode == PreviewMode::Split {
            app.config.markdown_size = Some(app.fonts.code + 4.0);
            settle(&mut app);
            assert!(
                (app.preview.markdown.scroll() - preview_top(&app, "Last")).abs() > 1.0,
                "手动滚动后的重排不能重新激活旧定位"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn preview_outline_jump_unfolds_ancestors_and_releases_tail_space_after_navigation() {
    let text = "# Parent\n\nIntroduction.\n\n## Child\n\nChild body.\n";
    let (mut app, dir) = markdown_app("outline-unfold-top", text, PreviewMode::Preview);
    let natural_max = app.preview.markdown.max_scroll();
    app.toggle_heading_fold("parent");
    settle(&mut app);
    let id = app.editor.active().unwrap().id;
    assert!(
        app.preview
            .markdown
            .folds
            .get(&id)
            .unwrap()
            .contains("parent")
    );
    app.press_outline(OutlineTarget::Row(1));
    settle(&mut app);
    assert_top(&app, 1, PreviewMode::Preview);
    assert!(
        !app.preview
            .markdown
            .folds
            .get(&id)
            .is_some_and(|folds| folds.contains("parent"))
    );
    assert!(app.preview.markdown.max_scroll() > natural_max);

    app.run(winc_editor::Command::DocStart { extend: false });
    settle(&mut app);
    assert!((app.preview.markdown.max_scroll() - natural_max).abs() < 0.1);

    app.focus = Focus::Outline;
    app.panels.outline.selected = Some(1);
    app.outline_key(&Key::Named(NamedKey::Enter));
    settle(&mut app);
    assert_top(&app, 1, PreviewMode::Preview);
    let other = dir.join("other.md");
    std::fs::write(&other, "# Other\n\nShort.\n").unwrap();
    app.open_path(&other);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert_ne!(app.editor.active().unwrap().id, id);
    assert_eq!(app.preview.markdown.max_scroll(), 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn background_markdown_panes_do_not_cancel_the_focused_outline_jump() {
    let text = "# First\n\nOpening.\n\n# Last\n";
    let (mut app, dir) = markdown_app("outline-top-background-pane", text, PreviewMode::Preview);
    let other = dir.join("other.md");
    std::fs::write(&other, "# Other\n\nOpening.\n\n# Other last\n").unwrap();
    app.run_action(Action::SplitRight);
    app.open_path(&other);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let [left, right] = app.panes.rects[..] else {
        panic!("{:?}", app.panes.rects);
    };

    // 两个方向均经过真实窗格绘制；后台临时换文档不能撤销前台标题定位或文末补空。
    for (pane, names) in [
        (right.id, ["Other", "Other last"]),
        (left.id, ["First", "Last"]),
    ] {
        app.focus_pane(pane);
        settle(&mut app);
        assert_eq!(row_names(&app), names);
        let natural_max = app.preview.markdown.max_scroll();
        assert_eq!(natural_max, 0.0);
        let row = app
            .hits
            .outline
            .iter()
            .find(|(_, target)| *target == OutlineTarget::Row(1))
            .unwrap()
            .0;
        click(&mut app, (row.x + row.w / 2.0, row.y + row.h / 2.0));
        settle(&mut app);
        assert_eq!(app.editor.panes.focused, pane);
        assert_top(&app, 1, PreviewMode::Preview);
        assert!(app.preview.markdown.max_scroll() > natural_max);
        settle(&mut app);
        assert_top(&app, 1, PreviewMode::Preview);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn source_outline_jump_releases_extra_rows_when_the_selection_changes() {
    let (mut app, dir) = markdown_app(
        "outline-source-tail",
        "# First\n\n## Last\n\nEnd.\n",
        PreviewMode::Source,
    );
    let natural_max = app.max_scroll_line();
    app.press_outline(OutlineTarget::Row(1));
    settle(&mut app);
    assert_top(&app, 1, PreviewMode::Source);
    assert!(app.max_scroll_line() > natural_max);
    app.run(winc_editor::Command::DocStart { extend: false });
    settle(&mut app);
    assert_eq!(app.max_scroll_line(), natural_max);
    let _ = std::fs::remove_dir_all(&dir);
}
