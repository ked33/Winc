//! 分隔线按一次回车即进入下方可见的空段落，不拆分标记或误认 Setext 标题。

use super::*;
use winit::keyboard::{Key, NamedKey};

fn enter(app: &mut App) {
    if !app.markdown_key(&Key::Named(NamedKey::Enter), false) {
        app.run(winc_editor::Command::Newline);
    }
    settle(app);
}

#[test]
fn typing_a_rule_then_enter_without_a_frame_reaches_the_next_paragraph() {
    let (mut app, dir) = live_doc("md-rule-enter-immediate", "");
    app.start_live_editing();
    app.run(winc_editor::Command::Insert("---".into()));
    // live_key 必须使用刚输入的结构，不能依赖此前的空文档排版。
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    settle(&mut app);
    assert_eq!(doc_text(&app), "---\n\n");
    assert_eq!(app.live_caret_source(), Some(5));
    assert!(app.live_leaf().unwrap().prose);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_enter_after_a_rule_reaches_a_visible_empty_paragraph() {
    for ending in ["\n", "\r\n"] {
        for rule in ["---", "***", "___", "- - -"] {
            let (mut app, dir) = live_doc("md-rule-one-enter", rule);
            app.start_live_editing();
            app.editor.active_mut().unwrap().line_ending = if ending == "\r\n" {
                winc_core::LineEnding::CrLf
            } else {
                winc_core::LineEnding::Lf
            };
            put_caret(&mut app, rule, true);
            let before = app.editor.active().unwrap().selection;
            enter(&mut app);
            assert_eq!(doc_text(&app), format!("{rule}{ending}{ending}"));
            assert_eq!(app.live_caret_source(), Some(doc_text(&app).len()));
            assert!(app.live_leaf().unwrap().prose);
            let caret = app.live_caret_source().unwrap();
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert!(laid.caret_point(caret).is_some(), "空行必须有可见光标落点");
            app.run(winc_editor::Command::Undo);
            settle(&mut app);
            assert_eq!(doc_text(&app), rule);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn rule_enter_keeps_existing_content_and_places_the_caret_in_an_empty_line() {
    for (source, expected) in [
        ("---\n", "---\n\n"),
        ("---\n\n后文", "---\n\n\n后文"),
        ("---\n后文", "---\n\n\n后文"),
        ("---\r\n后文", "---\r\n\r\n\r\n后文"),
    ] {
        let (mut app, dir) = live_doc("md-rule-enter-following", source);
        put_caret(&mut app, "---", true);
        enter(&mut app);
        assert_eq!(doc_text(&app), expected);
        let caret = app.live_caret_source().unwrap();
        assert!(expected[caret..].is_empty() || expected[caret..].starts_with(['\r', '\n']));
        assert!(app.live_leaf().unwrap().prose);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn setext_underlines_and_nested_or_fenced_rules_keep_their_existing_enter_behavior() {
    for source in [
        "标题\n---\n",
        "```\n---\n```\n",
        "> ---\n",
        "1. 内容\n2. ---\n",
    ] {
        let (mut app, dir) = live_doc("md-rule-enter-context", source);
        put_caret(&mut app, "---", true);
        let before = app.live_caret_source().unwrap();
        enter(&mut app);
        assert!(doc_text(&app).starts_with(&source[..before]));
        assert_eq!(doc_text(&app).matches("---").count(), 1);
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
