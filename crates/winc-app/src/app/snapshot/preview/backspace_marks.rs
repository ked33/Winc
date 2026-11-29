//! 隐藏行内标记两侧的退格删除可见内容，保留格式及原有块边界保护。

use super::*;
use winit::keyboard::{Key, NamedKey};

fn backspace(app: &mut App) {
    if !app.markdown_key(&Key::Named(NamedKey::Backspace), false) {
        app.run(winc_editor::Command::Backspace { word: false });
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
