//! 行内代码在任意正文光标位置整段取消，保留原文、真实光标和一次撤销历史。

use super::*;
use crate::keymap::{Action, KeyCode, Mods, Stroke};
use winit::keyboard::ModifiersState;

fn open_at_marker(marked: &str) -> (App, PathBuf) {
    let at = marked.find('¦').unwrap();
    let source = marked.replacen('¦', "", 1);
    let (mut app, dir) = live_doc("md-code-toggle", &source);
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().rope().unwrap().byte_to_char(at);
    doc.selection = winc_core::Selection::point(pos);
    settle(&mut app);
    (app, dir)
}

fn marked(app: &App) -> String {
    let mut source = doc_text(app);
    let doc = app.editor.active().unwrap();
    assert!(doc.selection.is_empty());
    let at = doc.text().rope().unwrap().char_to_byte(doc.selection.head);
    source.insert(at, '¦');
    source
}

fn shortcut(app: &mut App) -> bool {
    let held = app.pointer.modifiers;
    app.pointer.modifiers = command_modifiers() | ModifiersState::SHIFT;
    let handled = app.on_shortcut(Stroke {
        key: KeyCode::Char('c'),
        mods: Mods::from_winit(app.pointer.modifiers),
    });
    app.pointer.modifiers = held;
    settle(app);
    handled
}

fn undo_redo(app: &mut App, original: &str, expected: &str) {
    let after = app.editor.active().unwrap().selection;
    app.run(Command::Undo);
    settle(app);
    assert_eq!(marked(app), original, "一次撤销恢复原文与真实光标");
    app.run(Command::Redo);
    settle(app);
    assert_eq!(marked(app), expected);
    assert_eq!(app.editor.active().unwrap().selection, after);
}

#[test]
fn shortcut_removes_the_whole_code_at_any_content_position() {
    for original in [
        "前 `¦sadjsaasd  sadas` 后\n",
        "前 `sadj¦saasd  sadas` 后\n",
        "前 `sadjsaasd ¦ sadas` 后\n",
        "前 `sadjsaasd  ¦sadas` 后\n",
        "前 `sadjsaasd  sadas¦` 后\n",
        "前 `中文🙂 ¦后文` 后\n",
    ] {
        let expected = original.replace('`', "");
        let (mut app, dir) = open_at_marker(original);
        assert!(
            app.markdown_format_active(Action::MarkdownCode),
            "{original}"
        );
        assert!(shortcut(&mut app));
        assert_eq!(marked(&app), expected, "{original}");
        assert!(!app.markdown_format_active(Action::MarkdownCode));
        undo_redo(&mut app, original, &expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn menu_removes_matching_delimiters_and_preserves_literal_ticks_and_other_spans() {
    let original = "前 `保留` 与 `` 中文 `字面` 后¦文 `` 后\n";
    let expected = "前 `保留` 与  中文 `字面` 后¦文  后\n";
    let (mut app, dir) = open_at_marker(original);
    assert!(app.markdown_format_available(Action::MarkdownCode));
    assert!(app.markdown_format_active(Action::MarkdownCode));
    super::writing::open_format_menu(&mut app, true);
    super::writing::click_format(&mut app, Action::MarkdownCode);
    settle(&mut app);
    assert_eq!(marked(&app), expected);
    assert!(!app.markdown_format_active(Action::MarkdownCode));
    undo_redo(&mut app, original, expected);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shortcut_preserves_multiline_content_and_only_changes_the_current_table_cell() {
    for (original, expected) in [
        ("> `第一行\r\n> 第二¦行`\r\n", "> 第一行\r\n> 第二¦行\r\n"),
        (
            "| A | B |\n| --- | --- |\n| `甲  ¦乙` | `保留` |\n",
            "| A | B |\n| --- | --- |\n| 甲  ¦乙 | `保留` |\n",
        ),
    ] {
        let (mut app, dir) = open_at_marker(original);
        assert!(app.markdown_format_active(Action::MarkdownCode));
        assert!(shortcut(&mut app));
        assert_eq!(marked(&app), expected);
        undo_redo(&mut app, original, expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn shortcut_does_not_remove_backticks_in_code_blocks_or_locked_documents() {
    let original = "```text\n`sad¦jsaasd  sadas`\n```\n";
    let (mut app, dir) = open_at_marker(original);
    assert!(!app.markdown_format_available(Action::MarkdownCode));
    shortcut(&mut app);
    assert_eq!(marked(&app), original);
    let _ = std::fs::remove_dir_all(dir);

    let original = "前 `sad¦jsaasd  sadas` 后\n";
    let (mut app, dir) = open_at_marker(original);
    app.editor.active_mut().unwrap().set_locked(true);
    settle(&mut app);
    assert!(!app.markdown_format_available(Action::MarkdownCode));
    shortcut(&mut app);
    assert_eq!(marked(&app), original);
    let _ = std::fs::remove_dir_all(dir);
}
