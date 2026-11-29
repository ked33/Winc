//! 退格越过格式边界时保留相邻块、换行符和代码中的字面标记。

use super::backspace_marks::word_backspace;
use super::*;
use winit::keyboard::NamedKey;

#[test]
fn word_backspace_at_a_formatted_paragraph_keeps_the_previous_block_intact() {
    for (block, gap, last) in [
        ("| 表头 |\n| --- |\n| 末格 |", "\n\n", "末格"),
        ("```rust\nlast_line()\n```", "\n", "last_line()"),
        ("```rust\nlast_line()\n```", "\n\n", "last_line()"),
    ] {
        let source = format!("{block}{gap}**后文**\n");
        let (mut app, dir) = live_doc("md-word-backspace-block-boundary", &source);
        put_caret(&mut app, "后文", false);
        word_backspace(&mut app, true);
        assert_eq!(doc_text(&app), source);
        let end = source.find(last).unwrap() + last.len();
        assert_eq!(app.live_caret_source(), Some(end));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn word_backspace_from_inside_crlf_preserves_the_complete_line_ending() {
    let source = "**foo**\r\n后文\r\n";
    let (mut app, dir) = live_doc("md-word-backspace-inside-crlf", source);
    let before = winc_core::Selection::point("**foo**\r".len());
    // 原文搜索或恢复光标时，字符位置可能落在 CR 和 LF 之间。
    app.editor.active_mut().unwrap().selection = before;
    word_backspace(&mut app, true);
    assert_eq!(doc_text(&app), "\r\n后文\r\n");
    assert_eq!(app.live_caret_source(), Some(0));
    app.run(Command::Undo);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().selection, before);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stale_prose_parse_cannot_remove_literal_marks_after_inserting_a_code_fence() {
    let original = "**x**\n\n[ref]: https://example.com\n";
    for word in [false, true] {
        let (mut app, dir) = live_doc("md-backspace-inside-new-fence", original);
        app.preview.markdown.cost = Some(std::time::Duration::from_secs(1));
        app.select(0, 0);
        app.run(Command::Paste("```\n".into()));
        // 保持旧的正文解析，直接模拟下一次按键抵达，尚未绘制或收到后台解析。
        let before = winc_core::Selection::point("```\n**x".len());
        app.editor.active_mut().unwrap().selection = before;
        assert!(!app.parse_markdown_inline());
        if word {
            word_backspace(&mut app, true);
        } else {
            app.press_editor_key(NamedKey::Backspace);
        }
        assert_eq!(doc_text(&app), "```\n****\n\n[ref]: https://example.com\n");
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), format!("```\n{original}"));
        assert_eq!(app.editor.active().unwrap().selection, before);
        let _ = std::fs::remove_dir_all(dir);
    }
}
