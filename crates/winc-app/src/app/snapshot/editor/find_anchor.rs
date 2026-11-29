//! 查找起点来自打开时的光标或选区，输入查询时保持稳定，明确导航后再更新。

use super::*;
use crate::app::editor::find::FindJump;

fn find_app(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("find.txt");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.smooth_scrolling = Some(false);
    (app, dir)
}

fn query(app: &mut App, text: &str) {
    app.edit_field(|field| {
        field.select_all();
        if text.is_empty() {
            field.delete(crate::field::Unit::Char, false)
        } else {
            field.insert(text)
        }
    });
}

fn assert_match(app: &App, start: usize, end: usize) {
    assert_eq!(app.bars.search.current_match(), Some((start, end)));
    assert_eq!(app.editor.active().unwrap().selection.range(), start..end);
}

#[test]
fn opening_find_keeps_the_word_containing_or_ending_at_the_caret() {
    let (mut app, dir) = find_app("find-anchor-caret", "苹果 苹果 苹果\n");
    // 字符偏移而非 UTF-8 字节偏移；词中与词尾都留在当前这一处。
    for (caret, start) in [(1, 0), (2, 0), (4, 3), (5, 3)] {
        app.select(caret, caret);
        app.open_search(false);
        assert_eq!(app.bars.search.query, "苹果");
        assert_match(&app, start, start + 2);
        app.close_search();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refining_a_query_returns_to_the_original_caret_match() {
    let (mut app, dir) = find_app("find-anchor-refine", "apple apricot apple\n");
    app.select(3, 3);
    app.open_search(false);
    assert_match(&app, 0, 5);

    // 前缀短于原光标位置，暂时跳到后面的 apricot；补全后重新命中原来的 apple。
    query(&mut app, "a");
    assert_match(&app, 6, 7);
    app.edit_field(|field| field.insert("p"));
    assert_match(&app, 6, 8);
    app.edit_field(|field| field.insert("ple"));
    assert_match(&app, 0, 5);

    // 清空与暂时无结果都不丢弃原起点。
    query(&mut app, "");
    assert_eq!(app.bars.search.current_match(), None);
    query(&mut app, "apricot");
    assert_match(&app, 6, 13);
    query(&mut app, "missing");
    assert_eq!(app.bars.search.current_match(), None);
    query(&mut app, "apple");
    assert_match(&app, 0, 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explicit_find_navigation_updates_the_query_anchor_in_both_directions() {
    let (mut app, dir) = find_app(
        "find-anchor-navigation",
        "apple apricot apple apricot apple\n",
    );
    app.select(3, 3);
    app.open_search(false);
    app.find_next(false);
    assert_match(&app, 14, 19);

    // 主动下一处后，以这一处的起点查新词，不再返回最初的光标位置。
    query(&mut app, "a");
    assert_match(&app, 14, 15);
    query(&mut app, "apple");
    assert_match(&app, 14, 19);
    app.find_next(true);
    assert_match(&app, 0, 5);
    query(&mut app, "apricot");
    assert_match(&app, 6, 13);
    query(&mut app, "apple");
    assert_match(&app, 0, 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reopening_find_captures_the_new_caret_position() {
    let (mut app, dir) = find_app("find-anchor-reopen", "apple apricot apple apricot\n");
    app.select(3, 3);
    app.open_search(false);
    query(&mut app, "apricot");
    assert_match(&app, 6, 13);
    app.close_search();

    app.select(17, 17);
    app.open_search(false);
    assert_match(&app, 14, 19);
    // 打开时自动选中 14..19，不应把捕获的光标位置 17 改为 14。
    query(&mut app, "a");
    assert_match(&app, 20, 21);
    query(&mut app, "apple");
    assert_match(&app, 14, 19);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_backwards_selection_anchors_find_at_its_lower_endpoint() {
    let (mut app, dir) = find_app(
        "find-anchor-selection",
        "apple apricot apple apricot apple\n",
    );
    app.select(30, 6);
    app.open_search(false);
    query(&mut app, "apple");
    assert_match(&app, 14, 19);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changing_documents_does_not_reuse_the_previous_find_anchor() {
    let (mut app, dir) = find_app("find-anchor-document", "apple apricot apple\n");
    app.select(17, 17);
    app.open_search(false);
    assert_match(&app, 14, 19);

    let other = dir.join("other.txt");
    std::fs::write(&other, "apple apricot apple\n").unwrap();
    app.open_path(&other);
    app.select(3, 3);
    // 查找条保持打开，只恢复输入框焦点；不能通过再次 open_search 掩盖跨文档的旧起点。
    assert!(app.bars.find.open);
    app.focus = Focus::Search;
    query(&mut app, "a");
    assert_match(&app, 6, 7);
    query(&mut app, "apple");
    assert_match(&app, 0, 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_delayed_initial_jump_still_prefers_the_match_containing_its_anchor() {
    let (mut app, dir) = find_app("find-anchor-delayed-initial", "apple apricot apple\n");
    app.select(3, 3);
    app.open_search(false);
    query(&mut app, "a");
    assert_match(&app, 6, 7);

    // 模拟上一时间片尚未找到结果：新查询留给下一帧更新，不用大文件和计时制造断点。
    app.bars.find.input.set_text("apple");
    app.bars.search.query = "apple".into();
    app.bars.find.pending_jump = Some((app.find_context().unwrap(), 3, FindJump::Anchor));
    app.advance_search();
    assert!(app.bars.find.pending_jump.is_none());
    assert_match(&app, 0, 5);
    query(&mut app, "a");
    assert_match(&app, 6, 7);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_delayed_explicit_jump_updates_the_anchor_after_it_resolves() {
    let (mut app, dir) = find_app("find-anchor-delayed-next", "apple apricot apple\n");
    app.select(3, 3);
    app.open_search(false);
    app.bars.find.pending_jump = Some((app.find_context().unwrap(), 5, FindJump::Next(false)));
    app.advance_search();
    assert!(app.bars.find.pending_jump.is_none());
    assert_match(&app, 14, 19);
    query(&mut app, "a");
    assert_match(&app, 14, 15);

    app.bars.find.input.set_text("apple");
    app.bars.search.query = "apple".into();
    app.bars.find.pending_jump = Some((app.find_context().unwrap(), 14, FindJump::Next(true)));
    app.advance_search();
    assert!(app.bars.find.pending_jump.is_none());
    assert_match(&app, 0, 5);
    query(&mut app, "apricot");
    assert_match(&app, 6, 13);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switching_panes_of_one_document_cancels_the_old_jump_and_recaptures_the_anchor() {
    let (mut app, dir) = find_app("find-anchor-pane", "apple apricot apple\n");
    app.select(3, 3);
    app.open_search(false);
    let document = app.editor.active().unwrap().id;
    let left = app.editor.panes.focused;
    app.run_action(crate::keymap::Action::SplitRight);
    assert_ne!(app.editor.panes.focused, left);
    assert_eq!(app.editor.active().unwrap().id, document);
    app.select(17, 17);
    app.advance_search();
    app.bars.find.pending_jump = Some((app.find_context().unwrap(), 19, FindJump::Next(false)));

    app.focus_pane(left);
    assert_eq!(app.editor.active().unwrap().id, document);
    app.select(3, 3);
    app.advance_search();
    assert!(app.bars.find.pending_jump.is_none());
    assert_eq!(app.editor.active().unwrap().selection.range(), 3..3);
    app.focus = Focus::Search;
    query(&mut app, "a");
    assert_match(&app, 6, 7);
    query(&mut app, "apple");
    assert_match(&app, 0, 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replacing_a_match_advances_past_matching_text_in_the_replacement() {
    let (mut app, dir) = find_app("find-anchor-replace", "a a a\n");
    app.open_search(true);
    assert_match(&app, 0, 1);
    assert_eq!(app.focus, Focus::Replace);
    app.edit_field(|field| field.insert("aa"));

    app.replace_current();
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text_range(0, usize::MAX)
            .unwrap(),
        "aa a a\n"
    );
    assert_match(&app, 3, 4);
    app.replace_current();
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text_range(0, usize::MAX)
            .unwrap(),
        "aa aa a\n"
    );
    assert_match(&app, 6, 7);
    let _ = std::fs::remove_dir_all(&dir);
}
