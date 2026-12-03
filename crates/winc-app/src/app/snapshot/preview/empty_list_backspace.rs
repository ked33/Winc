//! 空列表项退格后保留空行，后续列表继续按预览显示，撤销恢复真实光标。

use super::backspace_marks::word_backspace;
use super::*;
use crate::app::preview::markdown::laid::full_text;
use winit::keyboard::NamedKey;

fn open_at_marker(name: &str, marked: &str) -> (App, PathBuf) {
    let at = marked.find('|').unwrap();
    let source = marked.replacen('|', "", 1);
    let (mut app, dir) = live_doc(name, &source);
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(at);
    doc.selection = winc_core::Selection::point(pos);
    settle(&mut app);
    // 首帧断言采用同步解析，避免依赖测试机器负载决定的后台切换。
    app.preview.markdown.cost = Some(std::time::Duration::ZERO);
    (app, dir)
}

fn next_item_is_rendered(app: &App) {
    let shown = full_text(app).unwrap();
    let next = shown.lines().find(|line| line.contains("CC")).unwrap();
    assert_eq!(next.trim(), "CC", "下一列表项不应泄露源码：{shown:?}");
    let source = doc_text(app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let previous = if source.contains("BB") { "BB" } else { "AA" };
    let (_, before_y, _) = laid.caret_point(source.find(previous).unwrap()).unwrap();
    let (_, empty_y, _) = laid
        .caret_point(app.live_caret_source().unwrap())
        .expect("空行光标可定位");
    let (_, after_y, _) = laid.caret_point(source.find("CC").unwrap()).unwrap();
    assert!(
        before_y < empty_y && empty_y < after_y,
        "光标须停在两项之间：{before_y}, {empty_y}, {after_y}"
    );
}

fn undo_restores(app: &mut App, marked: &str, selection: winc_core::Selection) {
    app.run(Command::Undo);
    settle(app);
    assert_eq!(with_caret(app), marked, "一次撤销恢复原文和光标");
    assert_eq!(app.editor.active().unwrap().selection, selection);
}

#[test]
fn ordinary_and_word_backspace_leave_the_same_empty_line_between_list_items() {
    let original = "- AA\n- |\n- CC\n";
    let expected = "- AA\n|\n- CC\n";
    for route in 0..3 {
        let (mut app, dir) = open_at_marker("md-empty-list-backspace-routes", original);
        let before = app.editor.active().unwrap().selection;
        match route {
            0 => app.press_editor_key(NamedKey::Backspace),
            1 => word_backspace(&mut app, true),
            _ => word_backspace(&mut app, false),
        }
        assert_eq!(with_caret(&app), expected, "route={route}");
        paint(&mut app);
        next_item_is_rendered(&app);
        settle(&mut app);
        next_item_is_rendered(&app);
        undo_restores(&mut app, original, before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn empty_list_backspace_preserves_containers_line_endings_and_document_edges() {
    for (original, expected) in [
        ("* AA\n* |\n* CC\n", "* AA\n|\n* CC\n"),
        ("+ AA\n+ |\n+ CC\n", "+ AA\n|\n+ CC\n"),
        ("9. AA\n10. |\n11. CC\n", "9. AA\n|\n10. CC\n"),
        ("9) AA\n10) |\n11) CC\n", "9) AA\n|\n10) CC\n"),
        ("- AA\r\n- |\r\n- CC\r\n", "- AA\r\n|\r\n- CC\r\n"),
        ("- AA\n- | \t \n- CC\n", "- AA\n|\n- CC\n"),
        ("- AA\n- \t| \t\n- CC\n", "- AA\n|\n- CC\n"),
        ("> - AA\n> - | \t\n> - CC\n", "> - AA\n> |\n> - CC\n"),
        (
            "- AA\n  - BB\n  - |\n  - CC\n",
            "- AA\n  - BB\n  |\n  - CC\n",
        ),
        (
            "- AA\n  9. BB\n  10. |\n  11. CC\n",
            "- AA\n  9. BB\n  |\n  10. CC\n",
        ),
        ("> 9. AA\n> 10. |\n> 11. CC\n", "> 9. AA\n> |\n> 10. CC\n"),
        ("- AA\n- |", "- AA\n|"),
        ("- AA\r\n- | \t", "- AA\r\n|"),
        ("- |", "|"),
    ] {
        let (mut app, dir) = open_at_marker("md-empty-list-backspace-edges", original);
        let before = app.editor.active().unwrap().selection;
        app.press_editor_key(NamedKey::Backspace);
        assert_eq!(with_caret(&app), expected, "{original:?}");
        paint(&mut app);
        if original.contains("CC") {
            next_item_is_rendered(&app);
        }
        settle(&mut app);
        assert_eq!(with_caret(&app), expected);
        if original.contains("CC") {
            next_item_is_rendered(&app);
        }
        undo_restores(&mut app, original, before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn empty_task_items_remove_the_entire_marker_in_one_undo_step() {
    for checkbox in ["[ ]", "[x]"] {
        let original = format!("- AA\n- {checkbox} | \t\n- CC\n");
        let (mut app, dir) = open_at_marker("md-empty-task-backspace", &original);
        let before = app.editor.active().unwrap().selection;
        app.press_editor_key(NamedKey::Backspace);
        settle(&mut app);
        assert_eq!(with_caret(&app), "- AA\n|\n- CC\n");
        next_item_is_rendered(&app);
        undo_restores(&mut app, &original, before);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn consecutive_backspaces_without_repainting_remove_the_marker_then_the_empty_line() {
    let original = "- AA\n- |\n- CC\n";
    let (mut app, dir) = open_at_marker("md-empty-list-backspace-continuous", original);
    let before = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    assert_eq!(with_caret(&app), "- AA\n|\n- CC\n");
    let middle = app.editor.active().unwrap().selection;
    app.press_editor_key(NamedKey::Backspace);
    assert_eq!(with_caret(&app), "- AA|\n- CC\n");
    undo_restores(&mut app, "- AA\n|\n- CC\n", middle);
    undo_restores(&mut app, original, before);
    let _ = std::fs::remove_dir_all(dir);
}
