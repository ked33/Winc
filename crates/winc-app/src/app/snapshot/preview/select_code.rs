//! 全选快捷键先选择可编辑的代码，再选择文档；复制排除外层 Markdown 容器。

use super::*;
use crate::keymap::{Action, KeyCode, Mods, Stroke};

fn select_all(app: &mut App) {
    assert!(app.on_shortcut(Stroke {
        key: KeyCode::Char('a'),
        mods: Mods::from_winit(command_modifiers()),
    }));
}

fn selection(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    doc.text_range(doc.selection.from(), doc.selection.to())
        .unwrap()
}

#[test]
fn select_all_expands_from_code_to_the_document_and_copies_just_the_code() {
    for (source, needle, selected, copied) in [
        (
            "前文\r\n\r\n```rust\r\n中🙂\r\n  let x = 1;\r\n```\r\n后文",
            "🙂",
            "中🙂\r\n  let x = 1;",
            "中🙂\r\n  let x = 1;",
        ),
        (
            "前文\n\n> - ~~~~js\n>   foo\n>     bar\n>   ~~~~\n\n后文",
            "foo",
            "foo\n>     bar",
            "foo\n  bar",
        ),
        (
            "前文\n\n    foo\n      bar\n\n后文",
            "bar",
            "foo\n      bar",
            "foo\n  bar",
        ),
        (
            "前文\n\n````text\nfoo\n```\nbar",
            "bar",
            "foo\n```\nbar",
            "foo\n```\nbar",
        ),
    ] {
        let (mut app, dir) = live_doc("select-all-code", source);
        put_caret(&mut app, needle, true);
        select_all(&mut app);
        assert_eq!(selection(&app), selected);
        assert!(app.run_action(Action::Copy));
        assert_eq!(app.clipboard.copied.as_deref(), Some(copied));
        select_all(&mut app);
        assert_eq!(selection(&app), source);
        assert!(app.run_action(Action::Copy));
        assert!(
            app.clipboard
                .copied_html
                .as_deref()
                .unwrap()
                .contains("<pre>")
        );
        app.copy_source(false);
        assert_eq!(app.clipboard.copied.as_deref(), Some(source));

        // 手动选中原文仍按原文复制；反向选中代码全文后，下一次全选直接扩为全文。
        let from = source[..source.find(selected).unwrap()].chars().count();
        app.select(from + selected.chars().count(), from);
        app.copy_source(false);
        assert_eq!(app.clipboard.copied.as_deref(), Some(selected));
        select_all(&mut app);
        assert_eq!(selection(&app), source);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn empty_blocks_source_mode_and_non_code_keep_their_selection_scopes() {
    let source = "前文\n\n```rust\n```\n\n$$\nx+y\n$$\n\n后文";
    let (mut app, dir) = live_doc("select-all-empty-code", source);
    put_caret(&mut app, "rust", true);
    select_all(&mut app);
    assert_eq!(selection(&app), "");
    app.copy(true);
    assert_eq!(doc_text(&app), source);
    select_all(&mut app);
    assert_eq!(selection(&app), source);
    for needle in ["前文", "x+y", "后文"] {
        put_caret(&mut app, needle, true);
        select_all(&mut app);
        assert_eq!(selection(&app), source);
    }
    app.set_preview_mode(PreviewMode::Source);
    put_caret(&mut app, "rust", true);
    select_all(&mut app);
    assert_eq!(selection(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn selecting_all_again_keeps_a_document_containing_only_a_code_block_selected() {
    let source = "```rust\nlet x = 1;\n```";
    let (mut app, dir) = live_doc("select-all-single-block", source);
    put_caret(&mut app, "let x", true);
    select_all(&mut app);
    assert_eq!(selection(&app), "let x = 1;");
    for _ in 0..2 {
        select_all(&mut app);
        assert_eq!(selection(&app), source);
    }
    let _ = std::fs::remove_dir_all(dir);
}
