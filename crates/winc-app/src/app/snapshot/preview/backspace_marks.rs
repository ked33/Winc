//! 隐藏行内标记两侧的退格删除可见内容，保留格式及原有块边界保护。

use super::*;
use crate::app::input::keyboard::EditorKey;
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub(super) fn backspace(app: &mut App) {
    if !app.markdown_key(&Key::Named(NamedKey::Backspace), false) {
        app.run(winc_editor::Command::Backspace { word: false });
    }
    settle(app);
}

pub(super) fn word_backspace(app: &mut App, keyboard: bool) {
    if keyboard {
        let held = app.pointer.modifiers;
        let mac = cfg!(target_os = "macos");
        app.pointer.modifiers = if mac {
            ModifiersState::ALT
        } else {
            ModifiersState::CONTROL
        };
        // Windows / Linux 的 Ctrl+Backspace 与 macOS 的 Option+Backspace 走实际按键入口。
        app.on_key_editor(
            &EditorKey {
                key: &Key::Named(NamedKey::Backspace),
                text: None,
                repeat: false,
            },
            !mac,
        );
        app.pointer.modifiers = held;
    } else {
        app.run(winc_editor::Command::Backspace { word: true });
    }
    settle(app);
}

#[test]
fn backspace_at_either_side_of_opening_marks_joins_the_previous_line() {
    for mark in ["**", "*", "~~", "==", "`"] {
        for before_mark in [false, true] {
            let source = format!("你好\n{mark}测试文本{mark}\n");
            let (mut app, dir) = live_doc("md-backspace-marks", &source);
            let needle = if before_mark {
                format!("{mark}测试")
            } else {
                "测试".to_owned()
            };
            put_caret(&mut app, &needle, false);
            let selection = app.editor.active().unwrap().selection;
            backspace(&mut app);
            assert_eq!(doc_text(&app), format!("你好{mark}测试文本{mark}\n"));
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn backspace_preserves_marks_across_crlf_blank_lines_and_unicode_graphemes() {
    for (source, expected) in [
        ("你好\r\n==测试==\r\n", "你好==测试==\r\n"),
        ("你好\n\n==测试==\n", "你好==测试==\n"),
        ("你好\r\n\r\n==测试==\r\n", "你好==测试==\r\n"),
        ("前🙂==测试==\n", "前==测试==\n"),
        ("前e\u{301}==测试==\n", "前==测试==\n"),
        ("**前文**==测试==\n", "**前**==测试==\n"),
    ] {
        let (mut app, dir) = live_doc("md-backspace-unicode-marks", source);
        put_caret(&mut app, "测试", false);
        backspace(&mut app);
        assert_eq!(doc_text(&app), expected, "{source}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_at_the_document_start_keeps_marks_and_the_caret() {
    let (mut app, dir) = live_doc("md-backspace-start-marks", "***==测试==***\n");
    put_caret(&mut app, "测试", false);
    let selection = app.editor.active().unwrap().selection;
    backspace(&mut app);
    assert_eq!(doc_text(&app), "***==测试==***\n");
    assert_eq!(app.editor.active().unwrap().selection, selection);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backspace_before_formatted_text_after_a_table_keeps_the_table_boundary() {
    let source = "| 甲 | 乙 |\n| --- | --- |\n| 丙 | 丁 |\n\n==测试==\n";
    let (mut app, dir) = live_doc("md-backspace-table-marks", source);
    put_caret(&mut app, "测试", false);
    backspace(&mut app);
    assert_eq!(doc_text(&app), source);
    assert!(with_caret(&app).contains("丁| |"), "{}", with_caret(&app));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleting_the_last_visible_character_removes_its_empty_marks_in_one_undo_step() {
    for mark in ["**", "*", "~~", "==", "`"] {
        for after_marks in [false, true] {
            let source = format!("前文\n\n{mark}加粗{mark}\n");
            let (mut app, dir) = live_doc("md-backspace-empty-format", &source);
            let needle = if after_marks {
                format!("加粗{mark}")
            } else {
                "加粗".to_owned()
            };
            put_caret(&mut app, &needle, true);
            backspace(&mut app);
            assert_eq!(doc_text(&app), format!("前文\n\n{mark}加{mark}\n"));
            let before = app.editor.active().unwrap().selection;
            backspace(&mut app);
            // 清空格式时一并收回段落分隔行；Undo 仍须恢复格式、文字和原光标。
            assert_eq!(doc_text(&app), "前文\n\n");
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), format!("前文\n\n{mark}加{mark}\n"));
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn word_backspace_uses_the_platform_command_and_removes_nested_empty_marks() {
    for text in ["加粗", "English", "中English"] {
        for after_marks in [false, true] {
            let source = format!("***=={text}==***\r\n");
            let (mut app, dir) = live_doc("md-backspace-word-format", &source);
            let needle = if after_marks {
                format!("{text}==***")
            } else {
                text.to_owned()
            };
            put_caret(&mut app, &needle, true);
            let before = app.editor.active().unwrap().selection;
            // Ctrl+Backspace / Option+Backspace 均由按键映射为此命令。
            app.run(winc_editor::Command::Backspace { word: true });
            settle(&mut app);
            // 汉字和拉丁字母分别成词；只在最后一个词被删掉时清空嵌套标记。
            if text == "中English" {
                assert_eq!(doc_text(&app), "***==中==***\r\n");
                let middle = app.editor.active().unwrap().selection;
                app.run(winc_editor::Command::Backspace { word: true });
                settle(&mut app);
                assert_eq!(doc_text(&app), "");
                app.run(winc_editor::Command::Undo);
                settle(&mut app);
                assert_eq!(doc_text(&app), "***==中==***\r\n");
                assert_eq!(app.editor.active().unwrap().selection, middle);
            } else {
                assert_eq!(doc_text(&app), "");
            }
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn word_backspace_after_formatted_text_and_spaces_cleans_marks_in_one_undo_step() {
    for gap in ["", " ", "   ", "\t"] {
        for (text, remaining, caret_prefix) in
            [("foo", "", ""), ("foo bar", "**foo** ", "**foo** ")]
        {
            let source = format!("前文\r\n\r\n**{text}**{gap}\r\n");
            let (mut app, dir) = live_doc("md-backspace-word-trailing-space", &source);
            put_caret(&mut app, &format!("{text}**{gap}"), true);
            let before = app.editor.active().unwrap().selection;
            app.run(winc_editor::Command::Backspace { word: true });
            settle(&mut app);
            assert_eq!(
                doc_text(&app),
                format!(
                    "前文\r\n\r\n{remaining}{}",
                    if remaining.is_empty() { "" } else { "\r\n" }
                ),
                "{text:?}, {gap:?}"
            );
            assert_eq!(
                app.editor.active().unwrap().selection,
                winc_core::Selection::point(format!("前文\r\n\r\n{caret_prefix}").chars().count())
            );
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn platform_word_backspace_reaches_format_cleanup_from_the_editor_key_handler() {
    for (source, needle) in [
        ("**foo**\n", "foo"),
        ("**foo**\n", "foo**"),
        ("**foo** \n", "foo** "),
    ] {
        let (mut app, dir) = live_doc("md-backspace-word-key", source);
        put_caret(&mut app, needle, true);
        let before = app.editor.active().unwrap().selection;
        word_backspace(&mut app, true);
        assert_eq!(doc_text(&app), "", "{source:?}, {needle:?}");
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn word_backspace_preserves_remaining_format_and_undo_carets_for_nested_last_words() {
    for keyboard in [false, true] {
        for (source, needle) in [
            ("**foo bar**\n", "bar"),
            ("**foo bar**\n", "bar**"),
            ("**foo *bar***\n", "bar"),
            ("**foo *bar*** \n", "bar*** "),
        ] {
            let (mut app, dir) = live_doc("md-backspace-partial-word", source);
            put_caret(&mut app, needle, true);
            let before = app.editor.active().unwrap().selection;
            word_backspace(&mut app, keyboard);
            assert_eq!(doc_text(&app), "**foo** \n", "{source:?}, {needle:?}");
            let between = app.editor.active().unwrap().selection;
            assert_eq!(between, winc_core::Selection::point("**foo** ".len()));
            word_backspace(&mut app, keyboard);
            assert_eq!(doc_text(&app), "", "{source:?}, {needle:?}");
            assert_eq!(
                app.editor.active().unwrap().selection,
                winc_core::Selection::point(0)
            );
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), "**foo** \n");
            assert_eq!(app.editor.active().unwrap().selection, between);
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn word_backspace_crosses_spaces_and_hidden_marks_without_damaging_the_next_word() {
    for keyboard in [false, true] {
        for gap in [" ", "  ", "\t"] {
            let source = format!("**foo**{gap}==bar==\n");
            let (mut app, dir) = live_doc("md-backspace-adjacent-word", &source);
            put_caret(&mut app, "bar", false);
            let before = app.editor.active().unwrap().selection;
            word_backspace(&mut app, keyboard);
            assert_eq!(doc_text(&app), "==bar==\n");
            assert_eq!(
                app.editor.active().unwrap().selection,
                winc_core::Selection::point(0)
            );
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn ordinary_backspace_before_the_next_format_deletes_only_one_space() {
    let source = "**foo**  ==bar==\n";
    let (mut app, dir) = live_doc("md-backspace-adjacent-space", source);
    put_caret(&mut app, "bar", false);
    let before = app.editor.active().unwrap().selection;
    backspace(&mut app);
    assert_eq!(doc_text(&app), "**foo** ==bar==\n");
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn word_backspace_keeps_the_hidden_boundary_of_a_partially_deleted_word() {
    for (source, needle, expected) in [
        ("__foobar__\r\n", "foo", "__bar__\r\n"),
        ("_foobar_\n", "foo", "_bar_\n"),
        ("**foo**，后\n", "，", "**foo**后\n"),
        ("x,**!word**\n", "!", "x,**word**\n"),
        ("__foo_bar__\n", "foo_", "__bar__\n"),
        ("foo_bar\n", "foo_", "bar\n"),
    ] {
        let (mut app, dir) = live_doc("md-backspace-partial-mark", source);
        put_caret(&mut app, needle, true);
        let before = app.editor.active().unwrap().selection;
        word_backspace(&mut app, true);
        assert_eq!(doc_text(&app), expected, "{source:?}");
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn ordinary_backspace_keeps_format_when_the_last_character_follows_a_space() {
    for needle in ["b", "b**"] {
        let source = "**a b**\r\n";
        let (mut app, dir) = live_doc("md-backspace-partial-char", source);
        put_caret(&mut app, needle, true);
        let before = app.editor.active().unwrap().selection;
        backspace(&mut app);
        assert_eq!(doc_text(&app), "**a** \r\n");
        assert_eq!(
            app.editor.active().unwrap().selection,
            winc_core::Selection::point(6)
        );
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().selection, before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn deleting_a_formatted_grapheme_keeps_unicode_boundaries_and_cleans_nested_marks() {
    for text in ["🙂", "e\u{301}", "👩‍💻"] {
        let source = format!("前文 ***=={text}==*** 后文\n");
        let (mut app, dir) = live_doc("md-backspace-grapheme-format", &source);
        put_caret(&mut app, text, true);
        backspace(&mut app);
        assert_eq!(doc_text(&app), "前文  后文\n");
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn deleting_selected_formatted_content_cleans_only_the_selected_empty_format() {
    let source = "**前*测试*后**\n";
    let (mut app, dir) = live_doc("md-backspace-selected-format", source);
    let from = source[..source.find("测试").unwrap()].chars().count();
    app.select(from, from + 2);
    settle(&mut app);
    app.run(winc_editor::Command::Backspace { word: false });
    settle(&mut app);
    assert_eq!(doc_text(&app), "**前后**\n");
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    assert_eq!(
        app.editor.active().unwrap().selection,
        winc_core::Selection::new(from, from + 2)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dragging_across_lines_deletes_complete_inline_formats() {
    for mark in ["`", "**", "=="] {
        let source = format!("{mark}测试{mark}\n\n后文\n");
        let (mut app, dir) = live_doc("md-backspace-drag-format", &source);
        let text = doc_text(&app);
        let start = text.find("测试").unwrap();
        let rope = app.editor.active().unwrap().text().rope().unwrap();
        app.editor.active_mut().unwrap().selection =
            winc_core::Selection::new(rope.byte_to_char(start), rope.len_chars());
        backspace(&mut app);
        assert_eq!(doc_text(&app), "", "{mark}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn dragging_past_a_closing_inline_mark_keeps_the_mark() {
    for mark in ["`", "**", "=="] {
        let source = format!("{mark}测试{mark}\n");
        let (mut app, dir) = live_doc("md-backspace-drag-boundary", &source);
        let close = source.find("测试").unwrap() + "测试".len();
        let rope = app.editor.active().unwrap().text().rope().unwrap();
        app.editor.active_mut().unwrap().selection =
            winc_core::Selection::new(rope.byte_to_char(close), rope.len_chars());
        backspace(&mut app);
        assert_eq!(doc_text(&app), format!("{mark}测试{mark}\n"), "{mark}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn enter_at_the_visible_start_of_inline_format_moves_before_the_format() {
    use winit::keyboard::{Key, NamedKey};

    for mark in ["`", "**", "=="] {
        let source = format!("{mark}测试{mark}\n");
        let (mut app, dir) = live_doc("md-enter-format-start", &source);
        let rope = app.editor.active().unwrap().text().rope().unwrap();
        app.editor.active_mut().unwrap().selection =
            winc_core::Selection::point(rope.byte_to_char(mark.len()));
        assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
        settle(&mut app);
        assert_eq!(doc_text(&app), format!("\n{source}"), "{mark}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_at_a_heading_after_a_code_block_keeps_the_heading_marker() {
    for (name, source) in [
        ("md-backspace-heading-at-start", "## 标题"),
        (
            "md-backspace-heading-after-code",
            "```\ncode\n```\n\n## 标题",
        ),
    ] {
        let (mut app, dir) = live_doc(name, source);
        let at = source.find("##").unwrap();
        let rope = app.editor.active().unwrap().text().rope().unwrap();
        app.editor.active_mut().unwrap().selection =
            winc_core::Selection::point(rope.byte_to_char(at));
        backspace(&mut app);
        assert_eq!(with_caret(&app), format!("{source}|"));
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn backspace_at_a_heading_after_prose_removes_its_marker_and_joins_the_paragraph() {
    let source = "测试\n\n## 标题";
    let (mut app, dir) = live_doc("md-backspace-heading-after-prose", source);
    let at = source.find("##").unwrap();
    let rope = app.editor.active().unwrap().text().rope().unwrap();
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(rope.byte_to_char(at));
    let before = with_caret(&app);
    backspace(&mut app);
    assert_eq!(with_caret(&app), "测试|标题");
    assert_eq!(doc_text(&app), "测试标题");
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(with_caret(&app), before);
    let _ = std::fs::remove_dir_all(&dir);
}
