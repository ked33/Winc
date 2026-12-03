//! 第三个连字符完成分隔线，光标直接进入下方可编辑段落。

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn open(marked: &str) -> (App, PathBuf) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("md-rule-complete-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let at = marked.find('¦').unwrap();
    let source = marked.replacen('¦', "", 1);
    let (mut app, dir) = live_doc(&name, &source);
    assert_eq!(doc_text(&app), source);
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(doc.text().rope().unwrap().byte_to_char(at));
    settle(&mut app);
    (app, dir)
}

#[test]
fn third_hyphen_creates_a_rule_and_a_visible_paragraph_in_one_edit() {
    for (original, expected) in [
        ("--¦", "---\n\n"),
        ("--¦\n", "---\n\n"),
        ("--¦\n后文", "---\n\n\n后文"),
        ("--¦\n\n后文", "---\n\n\n后文"),
        ("前文\n\n--¦", "前文\n\n---\n\n"),
        ("--¦\r\n后文", "---\r\n\r\n\r\n后文"),
    ] {
        let (mut app, dir) = open(original);
        let before = app.editor.active().unwrap().selection;
        app.run(Command::Insert("-".into()));
        settle(&mut app);
        assert_eq!(doc_text(&app), expected, "{original}");
        let caret = app.live_caret_source().unwrap();
        assert!(expected[caret..].is_empty() || expected[caret..].starts_with(['\r', '\n']));
        assert!(app.live_leaf().unwrap().prose);
        assert!(
            app.preview
                .markdown
                .layout
                .as_ref()
                .unwrap()
                .caret_point(caret)
                .is_some()
        );
        let after = app.editor.active().unwrap().selection;
        app.run(Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), original.replace('¦', ""));
        assert_eq!(app.editor.active().unwrap().selection, before);
        app.run(Command::Redo);
        settle(&mut app);
        assert_eq!(doc_text(&app), expected);
        assert_eq!(app.editor.active().unwrap().selection, after);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn consecutive_typing_works_without_waiting_for_a_frame() {
    let (mut app, dir) = open("¦");
    for _ in 0..3 {
        app.run(Command::Insert("-".into()));
    }
    settle(&mut app);
    assert_eq!(with_caret(&app), "---\n\n|");
    app.run(Command::Undo);
    assert_eq!(with_caret(&app), "--|");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ordinary_text_titles_containers_code_and_source_mode_keep_literal_input() {
    for original in [
        "正文--¦",
        "--¦后文",
        "标题\n--¦\n",
        "```\n--¦\n```\n",
        "$$\n--¦\n$$\n",
        "> --¦\n",
        "- --¦\n",
        "    --¦\n",
    ] {
        let (mut app, dir) = open(original);
        app.run(Command::Insert("-".into()));
        settle(&mut app);
        assert_eq!(doc_text(&app), original.replace('¦', "-"), "{original}");
        let _ = std::fs::remove_dir_all(dir);
    }
    let (mut app, dir) = open("--¦");
    app.set_preview_mode(PreviewMode::Source);
    app.run(Command::Insert("-".into()));
    assert_eq!(doc_text(&app), "---");
    let _ = std::fs::remove_dir_all(dir);

    let (mut app, dir) = open("¦");
    app.run(Command::Insert("---".into()));
    assert_eq!(doc_text(&app), "---");
    let _ = std::fs::remove_dir_all(dir);
}
