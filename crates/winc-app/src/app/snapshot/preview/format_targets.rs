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

#[test]
fn source_formatting_preserves_vim_insert_repeat() {
    let (mut app, dir) = live_doc("md-source-format-vim", "***text\n");
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    app.config.vim_enabled = Some(true);
    app.vim_apply_config();
    app.vim_feed("0li");
    app.run(winc_editor::Command::Insert("*".into()));
    assert_eq!(doc_text(&app), "****text\n");
    assert_eq!(
        app.editor.active().unwrap().selection,
        winc_core::Selection::point(2)
    );

    // 取消光标两侧的空粗体。此时插入模式仍记得之前键入的星号，离开后用点重复。
    assert!(app.run_action(Action::MarkdownBold));
    assert_eq!(doc_text(&app), "text\n");
    app.vim_feed("<Esc>.");
    assert_eq!(doc_text(&app), "*text\n");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn automatic_word_formats_keep_the_caret_for_toggle_undo_and_redo() {
    for menu in [false, true] {
        for (action, mark) in [
            (Action::MarkdownBold, "**"),
            (Action::MarkdownItalic, "*"),
            (Action::MarkdownStrikethrough, "~~"),
            (Action::MarkdownHighlight, "=="),
            (Action::MarkdownCode, "`"),
        ] {
            let original = "前文 测试Word文本 后文\n";
            let (mut app, dir) = live_doc("md-format-word-caret", original);
            put_caret(&mut app, "测试Wo", true);
            let before = app.editor.active().unwrap().selection;
            assert_eq!(app.search_seed().as_deref(), Some("Word"));
            let formatted = original.replace("Word", &format!("{mark}Word{mark}"));
            let after = winc_core::Selection::point(before.head + mark.chars().count());
            execute(&mut app, action, menu);
            assert_eq!(doc_text(&app), formatted);
            assert_eq!(
                app.editor.active().unwrap().selection,
                after,
                "添加 {action:?}"
            );

            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().selection, before);
            app.run(winc_editor::Command::Redo);
            settle(&mut app);
            assert_eq!(doc_text(&app), formatted);
            assert_eq!(app.editor.active().unwrap().selection, after);

            execute(&mut app, action, menu);
            assert_eq!(doc_text(&app), original);
            assert_eq!(
                app.editor.active().unwrap().selection,
                before,
                "取消 {action:?}"
            );
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), formatted);
            assert_eq!(app.editor.active().unwrap().selection, after);
            app.run(winc_editor::Command::Redo);
            settle(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn word_end_carets_nested_marks_and_explicit_selections_keep_their_positions() {
    let original = "前文 **测试文本**，后文\n";
    let (mut app, dir) = live_doc("md-format-caret-edge", original);
    put_caret(&mut app, "测试文本", true);
    let before = app.editor.active().unwrap().selection;
    execute(&mut app, Action::MarkdownHighlight, false);
    assert_eq!(doc_text(&app), "前文 **==测试文本==**，后文\n");
    assert_eq!(
        app.editor.active().unwrap().selection,
        winc_core::Selection::point(before.head + 2)
    );
    execute(&mut app, Action::MarkdownHighlight, false);
    assert_eq!(doc_text(&app), original);
    assert_eq!(app.editor.active().unwrap().selection, before);

    // 显式选区仍选择转换后的正文；撤销精确恢复反向选区，而非内部替换范围。
    let doc = app.editor.active_mut().unwrap();
    let rope = doc.text().rope().unwrap();
    let from = rope.byte_to_char(original.find("测试").unwrap());
    let selected = winc_core::Selection::new(from + 2, from);
    doc.selection = selected;
    execute(&mut app, Action::MarkdownItalic, false);
    let formatted = app.editor.active().unwrap().selection;
    assert!(!formatted.is_empty());
    assert_eq!(formatted.to() - formatted.from(), 2);
    assert_eq!(doc_text(&app), "前文 ***测试*文本**，后文\n");
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), original);
    assert_eq!(app.editor.active().unwrap().selection, selected);
    app.run(winc_editor::Command::Redo);
    settle(&mut app);
    assert_eq!(app.editor.active().unwrap().selection, formatted);
    let _ = std::fs::remove_dir_all(dir);
}
