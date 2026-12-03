//! 围栏代码块的格式切换保留正文、容器前缀和真实光标，撤销只需一步。

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::keymap::{Action, KeyCode, Mods, Stroke};
use winit::keyboard::ModifiersState;

fn open_at_marker(marked: &str) -> (App, PathBuf) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let at = marked.find('¦').unwrap();
    let source = marked.replacen('¦', "", 1);
    let (mut app, dir) = live_doc(&format!("md-fence-toggle-{serial}"), &source);
    assert_eq!(doc_text(&app), source);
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
    let (key, modifiers) = if cfg!(target_os = "macos") {
        ('c', command_modifiers() | ModifiersState::ALT)
    } else {
        ('k', command_modifiers() | ModifiersState::SHIFT)
    };
    app.pointer.modifiers = modifiers;
    let handled = app.on_shortcut(Stroke {
        key: KeyCode::Char(key),
        mods: Mods::from_winit(modifiers),
    });
    app.pointer.modifiers = held;
    settle(app);
    handled
}

fn undo_redo(app: &mut App, original: &str, expected: &str) {
    let after = app.editor.active().unwrap().selection;
    app.run(Command::Undo);
    settle(app);
    assert_eq!(marked(app), original, "一次撤销恢复围栏和真实光标");
    app.run(Command::Redo);
    settle(app);
    assert_eq!(marked(app), expected);
    assert_eq!(app.editor.active().unwrap().selection, after);
}

#[test]
fn shortcut_removes_both_fences_from_any_body_position() {
    for body in ["¦alpha  中文🙂", "alpha ¦ 中文🙂", "alpha  中文🙂¦"] {
        let original = format!("前文\n\n```rust\n{body}\n```\n\n后文\n");
        let expected = format!("前文\n\n{body}\n\n后文\n");
        let (mut app, dir) = open_at_marker(&original);
        assert!(app.markdown_format_available(Action::MarkdownCodeBlock));
        assert!(app.markdown_format_active(Action::MarkdownCodeBlock));
        assert!(shortcut(&mut app));
        assert_eq!(marked(&app), expected);
        assert!(!app.markdown_format_active(Action::MarkdownCodeBlock));
        undo_redo(&mut app, &original, &expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn fence_toggle_preserves_long_fence_content_line_endings_and_containers() {
    for (original, expected) in [
        ("````text\n```\n文¦本\n```\n`````\n", "```\n文¦本\n```\n"),
        (
            "~~~~rust\r\n  first();\r\n  sec¦ond();\r\n~~~~\r\n",
            "  first();\r\n  sec¦ond();\r\n",
        ),
        (
            "> ```rust\r\n> 第一行\r\n> 第二¦行\r\n> ```\r\n",
            "> 第一行\r\n> 第二¦行\r\n",
        ),
        (
            "- 项目\n\n  ~~~text\n  第¦一行\n  第二行\n  ~~~\n\n- 后项\n",
            "- 项目\n\n  第¦一行\n  第二行\n\n- 后项\n",
        ),
        (
            "- ```rust\n  第¦一行\n  第二行\n  ```\n",
            "- 第¦一行\n  第二行\n",
        ),
        ("- ```\n    co¦de\n    ```\n", "-   co¦de\n"),
        ("- ```\n  co¦de\n    ```\n", "- co¦de\n"),
        (
            "> 1. ```rust\r\n>    第一行\r\n>    第¦二行\r\n>    ```\r\n",
            "> 1. 第一行\r\n>    第¦二行\r\n",
        ),
    ] {
        let (mut app, dir) = open_at_marker(original);
        assert!(app.markdown_format_active(Action::MarkdownCodeBlock));
        assert!(shortcut(&mut app));
        assert_eq!(marked(&app), expected, "{original}");
        undo_redo(&mut app, original, expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn format_menu_can_remove_a_fenced_block_and_empty_blocks_can_be_cancelled() {
    let original = "前文\n\n```rust\nlet va¦lue = 1;\n```\n\n后文\n";
    let expected = "前文\n\nlet va¦lue = 1;\n\n后文\n";
    let (mut app, dir) = open_at_marker(original);
    assert!(app.markdown_format_available(Action::MarkdownCodeBlock));
    assert!(app.markdown_format_active(Action::MarkdownCodeBlock));
    super::writing::open_format_menu(&mut app, true);
    super::writing::click_format(&mut app, Action::MarkdownCodeBlock);
    assert_eq!(marked(&app), expected);
    undo_redo(&mut app, original, expected);
    let _ = std::fs::remove_dir_all(dir);

    for original in ["```¦\n```\n", "```\n¦```\n", "```rust\n¦\n```\n"] {
        let (mut app, dir) = open_at_marker(original);
        assert!(app.markdown_format_available(Action::MarkdownCodeBlock));
        assert!(app.markdown_format_active(Action::MarkdownCodeBlock));
        assert!(shortcut(&mut app));
        assert_eq!(marked(&app), "¦\n");
        undo_redo(&mut app, original, "¦\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn non_closed_code_and_other_raw_blocks_keep_existing_shortcut_behavior() {
    for original in [
        "```rust\nva¦lue\n",
        "````text\nva¦lue\n```\n",
        "```text\nva¦lue\n> ```\n",
        "```text\nva¦lue\n    ```\n",
        "$$\nx¦+y\n$$\n",
        "    va¦lue\n",
    ] {
        let (mut app, dir) = open_at_marker(original);
        assert!(!app.markdown_format_available(Action::MarkdownCodeBlock));
        assert!(!app.markdown_format_active(Action::MarkdownCodeBlock));
        shortcut(&mut app);
        assert_eq!(marked(&app), original);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn explicit_selections_readonly_and_source_mode_keep_their_existing_meaning() {
    let original = "```rust\nva¦lue\n```\n";
    let (mut app, dir) = open_at_marker(original);
    let caret = app.editor.active().unwrap().selection.head;
    let selected = winc_core::Selection::new(caret - 1, caret + 1);
    app.editor.active_mut().unwrap().selection = selected;
    settle(&mut app);
    assert!(!app.markdown_format_available(Action::MarkdownCodeBlock));
    shortcut(&mut app);
    assert_eq!(doc_text(&app), original.replace('¦', ""));
    assert_eq!(app.editor.active().unwrap().selection, selected);
    let _ = std::fs::remove_dir_all(dir);

    let (mut app, dir) = open_at_marker(original);
    app.editor.active_mut().unwrap().set_locked(true);
    settle(&mut app);
    assert!(!app.markdown_format_available(Action::MarkdownCodeBlock));
    shortcut(&mut app);
    assert_eq!(marked(&app), original);
    let _ = std::fs::remove_dir_all(dir);

    let (mut app, dir) = open_at_marker(original);
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    assert!(app.run_action(Action::MarkdownCodeBlock));
    settle(&mut app);
    assert_eq!(doc_text(&app), "```rust\nvalue\n\n```\n\n```\n```\n");
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), original.replace('¦', ""));
    let _ = std::fs::remove_dir_all(dir);
}
