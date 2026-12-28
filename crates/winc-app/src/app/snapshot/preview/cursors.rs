//! 使用真实预览排版和指针分发测试多光标，不依赖某台机器的字体宽度。

use super::*;
use crate::keymap::Action;
use winc_core::Selection;
use winc_editor::Command;
use winit::keyboard::{ModifiersState, NamedKey};

fn at(app: &App, needle: &str) -> (f32, f32) {
    let byte = doc_text(app).find(needle).unwrap();
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let (x, y, h) = laid.caret_point(byte).unwrap();
    (laid.left + x, md.area.y + y + h / 2.0 - md.scroll())
}

fn add_modifier() -> ModifiersState {
    if cfg!(target_os = "macos") {
        ModifiersState::ALT
    } else {
        ModifiersState::CONTROL
    }
}

fn place(app: &mut App, needle: &str, add: bool) {
    let point = at(app, needle);
    app.pointer.modifiers = if add {
        add_modifier()
    } else {
        ModifiersState::empty()
    };
    click(app, point);
    app.pointer.modifiers = ModifiersState::empty();
    settle(app);
}

fn drag(app: &mut App, from: (f32, f32), to: (f32, f32), button: MouseButton) {
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(button);
    app.on_mouse_move(to.0, to.1);
    paint(app);
    app.on_mouse_up(button);
    app.pointer.modifiers = ModifiersState::empty();
    settle(app);
}

fn selected(app: &App) -> Vec<String> {
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    doc.selections()
        .0
        .iter()
        .map(|s| rope.slice(s.range()).to_string())
        .collect()
}

#[test]
fn preview_cursors_edit_and_undo_together_and_respect_the_switch() {
    let source = "甲乙丙\n\n丁戊己\n";
    let (mut app, dir) = live_doc("md-multi-toggle", source);
    assert!(app.switch_on(Setting::MarkdownMultiCursor));
    place(&mut app, "乙", false);
    place(&mut app, "戊", true);
    let before = app.editor.active().unwrap().selections();
    assert_eq!(before.0, [Selection::point(1), Selection::point(6)]);
    assert_eq!(before.1, 1);
    app.on_ime(winit::event::Ime::Commit("好".into()));
    settle(&mut app);
    assert_eq!(doc_text(&app), "甲好乙丙\n\n丁好戊己\n");
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selections(), before);
    place(&mut app, "乙", true);
    assert!(!app.editor.active().unwrap().has_cursors());
    place(&mut app, "丙", true);
    assert!(app.run_action(Action::RemoveSecondaryCursors));
    assert_eq!(app.editor.active().unwrap().selection, Selection::point(2));
    place(&mut app, "戊", true);
    app.settings_toggle(Setting::MarkdownMultiCursor);
    assert_eq!(app.config.markdown_multi_cursor, Some(false));
    assert!(!app.editor.active().unwrap().has_cursors());
    assert!(!app.action_available(Action::ColumnSelectDown));
    place(&mut app, "乙", true);
    assert!(!app.editor.active().unwrap().has_cursors());
    app.settings_toggle(Setting::MarkdownMultiCursor);
    assert!(app.switch_on(Setting::MarkdownMultiCursor));
    place(&mut app, "己", true);
    assert!(app.editor.active().unwrap().has_cursors());
    place(&mut app, "乙", false);
    assert!(!app.editor.active().unwrap().has_cursors());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn columns_use_rendered_rows_and_do_not_replace_table_delimiters() {
    let source = "| A | B |\n| --- | --- |\n| 甲乙 | 丙丁 |\n| 戊己 | 庚辛 |\n";
    let (mut app, dir) = live_doc("md-multi-cells", source);
    let start = at(&app, "甲");
    let end = at(&app, "辛");
    app.pointer.modifiers = ModifiersState::SHIFT | ModifiersState::ALT;
    drag(&mut app, start, end, MouseButton::Left);
    assert_eq!(selected(&app), ["甲乙", "丙", "戊己", "庚"]);
    app.run(Command::Insert("字".into()));
    settle(&mut app);
    assert_eq!(
        doc_text(&app),
        "| A | B |\n| --- | --- |\n| 字 | 字丁 |\n| 字 | 字辛 |\n"
    );
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reverse_columns_keep_short_lines_and_distribute_paste() {
    let (mut app, dir) = live_doc("md-multi-short", "甲乙丙丁\n\n短\n\n戊己庚辛\n");
    let from = at(&app, "辛");
    let to = at(&app, "乙");
    app.pointer.modifiers = ModifiersState::SHIFT | ModifiersState::ALT;
    drag(&mut app, from, to, MouseButton::Left);
    assert_eq!(selected(&app), ["乙丙", "", "己庚"]);
    assert_eq!(app.editor.active().unwrap().selection, Selection::new(3, 1));
    app.run(Command::Paste("1\n2\n3".into()));
    assert_eq!(doc_text(&app), "甲1丁\n\n短2\n\n戊3辛\n");
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(selected(&app), ["乙丙", "", "己庚"]);
    app.config.middle_button_autoscroll = Some(false);
    let end = at(&app, "己");
    drag(&mut app, to, end, MouseButton::Middle);
    assert_eq!(selected(&app), ["", "", ""]);
    app.press_editor_key(NamedKey::Enter);
    assert_eq!(app.editor.active().unwrap().extra_selections().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keyboard_columns_follow_soft_wrap_and_cursor_history() {
    let text = "测".repeat(600);
    let (mut app, dir) = live_doc("md-multi-wrap", &text);
    app.start_live_editing();
    app.select(2, 2);
    settle(&mut app);
    assert!(app.run_action(Action::AddCursorBelow));
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.extra_selections(), &[Selection::point(2)]);
    let second = doc.selection.head;
    assert!((3..600).contains(&second));
    assert!(app.run_action(Action::CursorUndo));
    assert!(!app.editor.active().unwrap().has_cursors());
    assert!(app.run_action(Action::ColumnSelectDown));
    assert!(app.run_action(Action::ColumnSelectRight));
    assert_eq!(selected(&app), ["测", "测"]);
    app.press_editor_key(NamedKey::Delete);
    assert_eq!(doc_text(&app), "测".repeat(598));
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(selected(&app), ["测", "测"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn modified_clicks_add_words_and_lines_without_a_hidden_initial_cursor() {
    let source = "first line\r\n\r\nsecond line\r\n";
    let (mut app, dir) = live_doc("md-multi-units", source);
    place(&mut app, "irst", true);
    assert_eq!(selected(&app), [""]);
    assert_eq!(app.editor.active().unwrap().selection, Selection::point(1));
    let word = at(&app, "econd");
    app.pointer.modifiers = add_modifier();
    click(&mut app, word);
    for expected in ["second", "second line\r\n"] {
        app.pointer.last_click.as_mut().unwrap().at = std::time::Instant::now();
        click(&mut app, word);
        assert_eq!(selected(&app), ["", expected]);
    }
    app.pointer.modifiers = ModifiersState::empty();
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let before = app.editor.active().unwrap().selections();
    app.settings_toggle(Setting::MarkdownMultiCursor);
    assert_eq!(app.editor.active().unwrap().selections(), before);
    assert!(app.action_available(Action::ColumnSelectDown));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn additive_drag_preserves_existing_cursors_and_stops_after_edits() {
    let (mut app, dir) = live_doc("md-multi-drag", "first\n\nsecond\n\nthird\n");
    use_vscode_keys();
    place(&mut app, "irst", false);
    let start = at(&app, "econ");
    let end = at(&app, "nd");
    app.pointer.modifiers = add_modifier();
    drag(&mut app, start, end, MouseButton::Left);
    assert_eq!(selected(&app), ["", "eco"]);
    app.pointer.modifiers = ModifiersState::SHIFT | ModifiersState::ALT;
    app.on_mouse_move(start.0, start.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(end.0, end.1);
    app.run(Command::Insert("X".into()));
    assert!(app.pointer.drag == Drag::None);
    let _ = std::fs::remove_dir_all(&dir);
}
