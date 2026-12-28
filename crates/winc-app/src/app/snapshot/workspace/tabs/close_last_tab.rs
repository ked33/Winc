//! 关闭最后一个标签后的退出策略，只在用户成功完成关闭后生效。

use super::*;

#[test]
fn closing_the_last_tab_quits_by_default_and_can_be_disabled() {
    for setting in [None, Some(true), Some(false)] {
        let dir = search_folder("last-tab-setting");
        let mut app = app_with(&dir.join("a.txt"), false);
        app.config.quit_on_last_tab_close = setting;
        app.open_path(&dir.join("Cargo.toml"));
        app.close_tab(1);
        assert_eq!(app.editor.documents.len(), 1);
        assert!(!app.closing.quit_requested);
        app.close_tab(0);
        assert!(app.editor.documents.is_empty());
        assert_eq!(app.closing.quit_requested, setting != Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn last_tab_waits_for_save_or_discard_and_respects_cancel() {
    for choice in [SaveChoice::Save, SaveChoice::Discard] {
        let dir = search_folder("last-tab-save");
        let file = dir.join("a.txt");
        let original = std::fs::read_to_string(&file).unwrap();
        let mut app = app_with(&file, false);
        app.run(Command::Insert("new ".into()));
        app.close_tab(0);
        assert!(app.closing.prompt.is_some());
        assert!(!app.closing.quit_requested);
        app.answer_save_prompt(SaveChoice::Cancel);
        assert_eq!(app.editor.documents.len(), 1);
        assert!(!app.closing.quit_requested);
        app.close_tab(0);
        app.answer_save_prompt(choice);
        assert!(app.editor.documents.is_empty());
        assert!(app.closing.quit_requested);
        let saved = std::fs::read_to_string(&file).unwrap();
        assert_eq!(saved == original, choice == SaveChoice::Discard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn closing_all_tabs_quits_only_after_all_dirty_tabs_are_resolved() {
    let dir = search_folder("last-tab-batch");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.open_path(&dir.join("Cargo.toml"));
    app.run(Command::Insert("# changed\n".into()));
    let ids = app.editor.documents.iter().map(|doc| doc.id).collect();
    app.close_tabs(ids);
    assert_eq!(app.editor.documents.len(), 1);
    assert!(app.closing.prompt.is_some());
    assert!(!app.closing.quit_requested);
    app.answer_save_prompt(SaveChoice::Discard);
    assert!(app.editor.documents.is_empty());
    assert!(app.closing.quit_requested);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cleared_untitled_draft_closes_without_a_save_prompt() {
    let mut app = blank_app(false);
    app.config.hot_exit = Some(false);
    app.new_file();
    app.run(Command::Insert("x".into()));
    assert!(app.editor.active().unwrap().is_dirty());
    app.run(Command::Backspace { word: false });
    let draft = app.editor.active().unwrap();
    // 起点为空的未命名文档回到空白后已无待保存内容，上游的脏状态判断与关闭策略一致。
    assert!(!draft.is_dirty());
    assert_eq!(draft.text().end_pos(), 0);
    assert!(!app.asks_before_quit());
    app.close_tab(0);
    assert!(app.editor.documents.is_empty());
    assert!(app.closing.quit_requested && app.closing.prompt.is_none());
}

#[test]
fn batch_close_still_asks_for_whitespace_and_emptied_disk_files() {
    let dir = sample_folder("close-empty-drafts");
    let mut app = app_with(&dir.join("a.txt"), false);
    let file = app.editor.active().unwrap().id;
    app.run(Command::SelectAll);
    app.run(Command::Backspace { word: false });
    assert_eq!(app.editor.active().unwrap().text().end_pos(), 0);
    app.new_file();
    let whitespace = app.editor.active().unwrap().id;
    app.run(Command::Insert(" \n".into()));
    app.new_file();
    let empty = app.editor.active().unwrap().id;
    app.run(Command::Insert("x".into()));
    app.run(Command::Backspace { word: false });

    app.close_tabs(vec![file, whitespace, empty]);
    let dirty = &app.closing.prompt.as_ref().unwrap().dirty;
    assert_eq!(dirty.len(), 2);
    assert!(dirty.iter().any(|(id, _)| *id == file));
    assert!(dirty.iter().any(|(id, _)| *id == whitespace));
    assert!(app.editor.document(empty).is_none());
    app.answer_save_prompt(SaveChoice::Cancel);
    assert_eq!(app.editor.documents.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn internal_tab_cleanup_and_empty_requests_do_not_quit() {
    let dir = search_folder("last-tab-internal");
    let mut app = app_with(&dir.join("a.txt"), false);
    let id = app.editor.active().unwrap().id;
    app.close_documents(&[id]);
    assert!(app.editor.documents.is_empty());
    assert!(!app.closing.quit_requested);
    app.close_tabs(Vec::new());
    app.close_tabs(vec![id]);
    assert!(!app.closing.quit_requested);
    app.open_path(&dir.join("Cargo.toml"));
    app.close_folder();
    assert!(app.editor.documents.is_empty());
    assert!(!app.closing.quit_requested);
    let _ = std::fs::remove_dir_all(&dir);
}
