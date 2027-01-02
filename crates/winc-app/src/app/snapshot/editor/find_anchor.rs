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

fn top_inset_app(name: &str) -> (App, PathBuf, usize) {
    let text = format!("needle\n{}needle\n", "plain line\n".repeat(40));
    let later = text.rfind("needle").unwrap();
    let (mut app, dir) = find_app(name, &text);
    app.config.ui_animations = Some(false);
    app.config.word_wrap = Some(false);
    app.panels.sidebar.visible = false;
    app.frame.renderer = Some(offscreen(&app, (1000.0, 720.0), SCALE));
    paint(&mut app);
    (app, dir, later)
}

fn assert_source_inset(app: &App, active: bool) {
    assert_eq!(app.find_top_inset_active(), active);
    if active {
        assert!(app.layout.text.y >= app.layout.search.bottom() + 8.0);
        assert!(app.layout.text.y > app.layout.editor.y);
    } else {
        assert_eq!(app.layout.text.y, app.layout.editor.y);
    }
}

#[test]
fn source_find_only_reserves_top_space_for_a_current_first_row_match() {
    let (mut app, dir, later) = top_inset_app("find-top-current-row");
    app.open_find(false, false);
    paint(&mut app);
    assert!(app.bars.search.current_match().is_none());
    assert_source_inset(&app, false);
    query(&mut app, "needle");
    paint(&mut app);
    assert_match(&app, 0, 6);
    assert!(app.bars.search.total_matches() > 0);
    assert_source_inset(&app, true);

    app.find_next(false);
    paint(&mut app);
    assert_match(&app, later, later + 6);
    assert_source_inset(&app, false);
    app.find_next(true);
    paint(&mut app);
    assert_match(&app, 0, 6);
    assert_source_inset(&app, true);
    // 查询仍有结果，但手动移动光标后已经没有正在定位的首行匹配。
    app.select(0, 0);
    paint(&mut app);
    assert!(app.bars.search.total_matches() > 0);
    assert_source_inset(&app, false);
    app.close_search();
    paint(&mut app);
    assert_source_inset(&app, false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn source_find_does_not_inset_a_wrapped_continuation_of_the_first_physical_line() {
    let text = format!("{}lateword\n", "filler ".repeat(150));
    let late = text.find("lateword").unwrap();
    let (mut app, dir) = find_app("find-top-wrapped-row", &text);
    app.config.ui_animations = Some(false);
    app.config.word_wrap = Some(true);
    app.panels.sidebar.visible = false;
    app.frame.renderer = Some(offscreen(&app, (1000.0, 720.0), SCALE));
    paint(&mut app);
    app.open_find(false, false);
    query(&mut app, "filler");
    paint(&mut app);
    assert_match(&app, 0, 6);
    assert_source_inset(&app, true);
    query(&mut app, "lateword");
    paint(&mut app);
    assert_match(&app, late, late + 8);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().line_of(late), 0);
    assert!(doc.row_at(late) > 0);
    assert_source_inset(&app, false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn source_find_clears_top_space_for_empty_missing_or_invalid_queries() {
    let (mut app, dir, _) = top_inset_app("find-top-invalid-query");
    app.open_find(false, false);
    for value in ["missing", ""] {
        query(&mut app, "needle");
        paint(&mut app);
        assert_source_inset(&app, true);
        query(&mut app, value);
        paint(&mut app);
        assert!(app.bars.search.current_match().is_none());
        assert_source_inset(&app, false);
    }
    query(&mut app, "needle");
    paint(&mut app);
    assert_source_inset(&app, true);
    app.bars.search.regex = true;
    query(&mut app, "[");
    paint(&mut app);
    assert!(app.bars.search.current_match().is_none());
    assert_source_inset(&app, false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn source_find_padding_tracks_replacement_height_and_stays_with_its_pane() {
    let (mut app, dir, _) = top_inset_app("find-top-toolbar-pane");
    app.open_find(false, false);
    query(&mut app, "needle");
    paint(&mut app);
    assert_source_inset(&app, true);
    let first_top = app.layout.text.y;
    app.open_search(true);
    paint(&mut app);
    assert!(app.bars.find.replace_open);
    assert_source_inset(&app, true);
    assert!(app.layout.text.y > first_top);

    let owner = app.editor.panes.focused;
    let document = app.editor.active().unwrap().id;
    assert!(app.run_action(crate::keymap::Action::SplitRight));
    paint(&mut app);
    assert_ne!(app.editor.panes.focused, owner);
    assert_source_inset(&app, false);
    let other = dir.join("other.txt");
    std::fs::write(&other, "Another document.\n").unwrap();
    app.open_path(&other);
    paint(&mut app);
    assert_ne!(app.editor.active().unwrap().id, document);
    assert_source_inset(&app, false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scrolling_away_from_the_first_source_row_releases_top_space_until_returning() {
    let (mut app, dir, _) = top_inset_app("find-top-manual-scroll");
    app.frame.renderer = Some(offscreen(&app, (1000.0, 360.0), SCALE));
    paint(&mut app);
    assert!(app.max_scroll_line() > 3.0);
    app.open_find(false, false);
    query(&mut app, "needle");
    paint(&mut app);
    assert_match(&app, 0, 6);
    assert_source_inset(&app, true);

    app.set_active_scroll(3.0);
    paint(&mut app);
    assert!(app.editor.active().unwrap().scroll_line >= 1.0);
    assert_match(&app, 0, 6);
    assert_source_inset(&app, false);
    app.set_active_scroll(0.0);
    paint(&mut app);
    assert_eq!(app.editor.active().unwrap().scroll_line, 0.0);
    assert_match(&app, 0, 6);
    assert_source_inset(&app, true);
    app.close_search();
    paint(&mut app);
    assert_source_inset(&app, false);
    let _ = std::fs::remove_dir_all(&dir);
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
    // 查找会话按文档隔离，新标签从自身光标开始，不沿用旧查询或起点。
    assert!(!app.bars.find.open);
    assert!(app.bars.search.query.is_empty());
    app.open_find(false, false);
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
