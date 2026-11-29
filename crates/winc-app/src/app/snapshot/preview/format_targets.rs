//! 无选区的预览格式命令与查找共用取词规则，块命令保留未命中的文字。

use super::*;
use crate::keymap::Action;

fn execute(app: &mut App, action: Action, menu: bool) {
    if menu {
        assert!(app.markdown_format_available(action));
        super::writing::open_format_menu(app, true);
        super::writing::click_format(app, action);
    } else {
        assert!(app.run_action(action));
    }
    settle(app);
}

#[test]
fn preview_formats_use_the_same_caret_word_as_find_from_keys_and_menus() {
    for menu in [false, true] {
        for (action, formatted) in [
            (Action::MarkdownBold, "**测试文本**"),
            (Action::MarkdownItalic, "*测试文本*"),
            (Action::MarkdownStrikethrough, "~~测试文本~~"),
            (Action::MarkdownHighlight, "==测试文本=="),
            (Action::MarkdownCode, "`测试文本`"),
            (Action::MarkdownLink, "[测试文本](https://winc.si)"),
        ] {
            let original = "前文 测试文本 后文\n";
            let (mut app, dir) = live_doc("md-format-word", original);
            put_caret(&mut app, "测试", true);
            assert_eq!(app.search_seed().as_deref(), Some("测试文本"));
            app.clipboard.copied = Some("https://winc.si".into());
            execute(&mut app, action, menu);
            assert_eq!(doc_text(&app), format!("前文 {formatted} 后文\n"));
            app.run(winc_editor::Command::Undo);
            assert_eq!(doc_text(&app), original, "一次撤销 {action:?}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn caret_word_boundaries_and_explicit_selections_keep_their_meaning() {
    let (mut app, dir) = live_doc("md-format-word-boundary", "测试文本，后文\n");
    // 词尾和查找一样命中左侧的词；行内格式状态也使用该范围。
    put_caret(&mut app, "测试文本", true);
    execute(&mut app, Action::MarkdownBold, true);
    assert_eq!(doc_text(&app), "**测试文本**，后文\n");
    put_caret(&mut app, "测试", true);
    assert!(app.markdown_format_active(Action::MarkdownBold));
    execute(&mut app, Action::MarkdownBold, true);
    assert_eq!(doc_text(&app), "测试文本，后文\n");
    // 明确选中的一部分优先于自动取词。
    app.editor.active_mut().unwrap().selection = winc_core::Selection::new(0, 2);
    execute(&mut app, Action::MarkdownItalic, false);
    assert_eq!(doc_text(&app), "*测试*文本，后文\n");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_word_can_become_a_code_block_without_losing_adjacent_text() {
    for menu in [false, true] {
        for (original, expected) in [
            ("测试文本\n", "```\n测试文本\n```\n"),
            (
                "前文 测试文本 后文\n",
                "前文 \n\n```\n测试文本\n```\n\n 后文\n",
            ),
            ("> 测试文本\n", "> ```\n> 测试文本\n> ```\n"),
            ("- 测试文本\n", "- ```\n  测试文本\n  ```\n"),
            ("**测试文本**\n", "```\n测试文本\n```\n"),
        ] {
            let (mut app, dir) = live_doc("md-format-word-block", original);
            put_caret(&mut app, "测试", true);
            execute(&mut app, Action::MarkdownCodeBlock, menu);
            assert_eq!(doc_text(&app), expected, "{original}");
            app.run(winc_editor::Command::Undo);
            assert_eq!(doc_text(&app), original);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn converting_part_of_an_inline_span_to_a_block_does_not_break_its_markers() {
    let original = "**前文 测试文本 后文**\n";
    let (mut app, dir) = live_doc("md-format-word-partial", original);
    put_caret(&mut app, "测试", true);
    execute(&mut app, Action::MarkdownCodeBlock, false);
    assert_eq!(doc_text(&app), original);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn whitespace_and_source_mode_keep_empty_inline_format_insertion() {
    let (mut app, dir) = live_doc("md-format-word-empty", "前文  后文\n");
    put_caret(&mut app, "前文 ", true);
    assert_eq!(app.search_seed(), None);
    execute(&mut app, Action::MarkdownBold, false);
    assert_eq!(doc_text(&app), "前文 **** 后文\n");
    app.run(winc_editor::Command::Undo);
    app.set_preview_mode(PreviewMode::Source);
    put_caret(&mut app, "前", true);
    execute(&mut app, Action::MarkdownCode, false);
    assert_eq!(doc_text(&app), "前``文  后文\n");
    let _ = std::fs::remove_dir_all(dir);
}
