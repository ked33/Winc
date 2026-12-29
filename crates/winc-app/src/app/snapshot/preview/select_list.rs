//! 列表扩选使用实际排版坐标，校验按下、拖动、释放和继续调整选区时的原文范围。

use super::*;
use crate::app::preview::markdown::laid;
use winc_core::Selection;
use winit::keyboard::{ModifiersState, NamedKey};

const MIXED: &str = "- a\n- b\n\n1. c\n2. d\n\n- [ ] e\n- [ ] f";

fn point(app: &App, byte: usize) -> (f32, f32) {
    let md = &app.preview.markdown;
    let layout = md.layout.as_ref().unwrap();
    let (x, y, h) = layout.caret_point(byte).unwrap();
    let pos = (layout.left + x, md.area.y + y + h / 2.0 - md.scroll());
    assert_eq!(laid::source_at(app, pos.0, pos.1), Some(byte));
    pos
}

fn selected(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    doc.text()
        .rope()
        .unwrap()
        .slice(doc.selection.range())
        .to_string()
}

fn press(app: &mut App, byte: usize) {
    let (x, y) = point(app, byte);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
}

fn drag_to(app: &mut App, byte: usize) {
    let (x, y) = point(app, byte);
    app.on_mouse_move(x, y);
}

#[test]
fn dragging_across_list_items_includes_markers_in_both_directions() {
    for (prefix, list, suffix, first, last) in [
        ("", "- a\n- b", "", "a", "b"),
        (
            "前文\r\n\r\n",
            "9. 甲\r\n10. 乙",
            "\r\n\r\n后文",
            "甲",
            "乙",
        ),
        ("", "- [ ] 甲\n- [X] 乙", "\n", "甲", "乙"),
        ("- 父\n", "  + **甲**\n  + `乙`", "\n- 尾", "甲", "乙"),
        ("> ", "* 甲\n> * 乙", "\n\n正文", "甲", "乙"),
        ("- 上\n", "- 甲\n- 中\n- 乙", "\n- 下", "甲", "乙"),
        ("", MIXED, "", "a", "f"),
        ("", "- a\n1. b\n+ [X] c", "", "a", "c"),
        (
            "- a\n- b\n\n",
            "1. c\n2. d\n\n- [ ] e\n- [ ] f",
            "",
            "c",
            "f",
        ),
        (
            "- a\n",
            "- b\n\n1. c",
            "\n2. d\n\n- [ ] e\n- [ ] f",
            "b",
            "c",
        ),
        (
            "前文\r\n\r\n",
            "1) **甲**\r\n\r\n\r\n+ [x] 乙",
            "\r\n",
            "甲",
            "乙",
        ),
        ("", "- 甲\n\n\n- 乙", "", "甲", "乙"),
        ("> ", "- 甲\n>\n> 1. 乙", "", "甲", "乙"),
        ("- 父\n", "  - 甲\n\n  1. 乙", "\n- 尾", "甲", "乙"),
    ] {
        let source = format!("{prefix}{list}{suffix}");
        let start = source.find(first).unwrap();
        let end = source.find(last).unwrap() + last.len();
        for reverse in [false, true] {
            let (mut app, dir) = live_doc("md-drag-list", &source);
            let (from, to) = if reverse { (end, start) } else { (start, end) };
            let shown = laid::full_text(&app).unwrap();
            press(&mut app, from);
            assert!(selected(&app).is_empty());
            drag_to(&mut app, to);
            paint(&mut app);
            assert_eq!(selected(&app), list);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_eq!(selected(&app), list);
            assert_eq!(laid::full_text(&app).unwrap(), shown);
            let selection = app.editor.active().unwrap().selection;
            assert_eq!(selection.head < selection.anchor, reverse);
            app.copy_source(false);
            assert_eq!(app.clipboard.copied.as_deref(), Some(list));
            app.press_editor_key(NamedKey::Delete);
            assert_eq!(doc_text(&app), format!("{prefix}{suffix}"));
            app.run(winc_editor::Command::Undo);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

// 这些样本只含简单的列表正文，圆点、序号和任务框均不在 full_text 中。
fn marker_counts(app: &App) -> [usize; 3] {
    use winc_typeset::Item;

    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let mut counts = [0; 3];
    for item in laid.blocks.iter().flat_map(|block| &block.block.items) {
        match item {
            Item::Fill { .. } => counts[0] += 1,
            Item::Text { span: None, .. } => counts[1] += 1,
            Item::Check { .. } => counts[2] += 1,
            _ => {}
        }
    }
    counts
}

#[test]
fn switching_to_source_and_back_keeps_list_markers_and_the_drag_anchor() {
    for (list, from, to, markers) in [
        ("- a\n- b", 2, 7, [2, 0, 0]),
        ("- a\n- b", 7, 2, [2, 0, 0]),
        (MIXED, MIXED.len(), MIXED.find('c').unwrap(), [2, 2, 2]),
        (MIXED, 3, MIXED.find('f').unwrap(), [2, 2, 2]),
    ] {
        for keep in [true, false] {
            let (mut app, dir) = live_doc("md-list-round-trip", list);
            app.config.markdown_keep_preview_cache = Some(keep);
            let shown = laid::full_text(&app).unwrap();
            assert_eq!(marker_counts(&app), markers);
            press(&mut app, from);
            drag_to(&mut app, to);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            let selection = app.editor.active().unwrap().selection;
            assert_eq!(marker_counts(&app), markers);
            app.choose_preview_mode(PreviewMode::Source);
            app.advance_markdown();
            paint(&mut app);
            assert!(app.preview.markdown.doc.is_none());
            let id = app.editor.active().unwrap().id;
            assert_eq!(app.preview.markdown_cache.contains(id), keep);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            app.choose_preview_mode(PreviewMode::Preview);
            settle(&mut app);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            assert_eq!(marker_counts(&app), markers);
            assert_eq!(laid::full_text(&app).unwrap(), shown);
            assert!(app.live_layout_leaf().is_none());
            app.press_editor_key(NamedKey::Escape);
            assert_eq!(
                app.editor.active().unwrap().selection,
                Selection::point(from)
            );
            assert_eq!(doc_text(&app), list);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn a_changed_source_selection_discards_the_list_anchor() {
    let (mut app, dir) = live_doc("md-list-source-selection", "- a\n- b");
    press(&mut app, 2);
    drag_to(&mut app, 7);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    app.choose_preview_mode(PreviewMode::Source);
    app.advance_markdown();
    paint(&mut app);
    let changed = Selection::point(6);
    app.editor.active_mut().unwrap().selection = changed;
    app.choose_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert_eq!(app.editor.active().unwrap().selection, changed);
    assert!(app.preview.markdown.scoped_selection.is_none());
    assert!(app.live_layout_leaf().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shift_click_selects_both_list_diagonals_immediately_and_escape_restores_the_anchor() {
    for list in [
        "- a\n- b",
        "10) a\r\n11) b",
        "* [x] a\n\n* [ ] b",
        "- a\n\n1. mid\n\n+ [x] b",
    ] {
        let left = list.find('a').unwrap();
        let right = list.find('b').unwrap();
        for (from, to) in [
            (left, right + 1),
            (left + 1, right),
            (right + 1, left),
            (right, left + 1),
        ] {
            let (mut app, dir) = live_doc("md-shift-list", list);
            let start = point(&app, from);
            click(&mut app, start);
            settle(&mut app);
            let caret = app.editor.active().unwrap().selection;
            assert_eq!(caret, Selection::point(from));
            app.pointer.modifiers = ModifiersState::SHIFT;
            press(&mut app, to);
            assert_eq!(selected(&app), list);
            app.on_mouse_up(MouseButton::Left);
            app.pointer.modifiers = ModifiersState::empty();
            settle(&mut app);
            assert_eq!(selected(&app), list);
            assert_eq!(app.editor.active().unwrap().selection.head == 0, from > to);
            app.press_editor_key(NamedKey::Escape);
            assert_eq!(app.editor.active().unwrap().selection, caret);
            assert_eq!(doc_text(&app), list);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn dragging_back_and_shift_clicking_again_use_the_original_list_anchor() {
    let list = "- abc\n- def";
    let (mut app, dir) = live_doc("md-adjust-list", list);
    press(&mut app, 5);
    drag_to(&mut app, 8);
    assert_eq!(selected(&app), list);
    drag_to(&mut app, 9);
    assert_eq!(selected(&app), "\n- d");
    drag_to(&mut app, 8);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_eq!(selected(&app), list);
    app.pointer.modifiers = ModifiersState::SHIFT;
    press(&mut app, 10);
    assert_eq!(selected(&app), "\n- de");
    app.on_mouse_up(MouseButton::Left);
    app.pointer.modifiers = ModifiersState::empty();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shift_arrows_include_list_markers_only_at_the_outer_text_edges() {
    for list in ["- abc\n- def", MIXED] {
        for (anchor, head, expand, shrink) in [
            (2, list.len() - 1, NamedKey::ArrowRight, NamedKey::ArrowLeft),
            (list.len(), 3, NamedKey::ArrowLeft, NamedKey::ArrowRight),
        ] {
            let (mut app, dir) = live_doc("md-keys-list", list);
            app.start_live_editing();
            app.select(anchor, head);
            settle(&mut app);
            app.pointer.modifiers = ModifiersState::SHIFT;
            app.press_editor_key(expand);
            assert_eq!(selected(&app), list);
            app.press_editor_key(shrink);
            assert_eq!(
                app.editor.active().unwrap().selection,
                Selection::new(anchor, head)
            );
            app.press_editor_key(expand);
            app.pointer.modifiers = ModifiersState::empty();
            app.press_editor_key(NamedKey::ArrowLeft);
            assert_eq!(app.editor.active().unwrap().selection, Selection::point(2));
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn ordinary_text_selections_do_not_expand_to_list_items() {
    for (source, expected) in [
        ("- abc\n- def", "abc"),
        ("- abc\n- def", "bc\n- def"),
        ("- abc\n- def", "abc\n- de"),
        ("- abc\n\n正文\n\n- def", "abc\n\n正文\n\n- def"),
        ("- abc\n  - def", "abc\n  - def"),
        ("- abc\n\n1. def", "bc\n\n1. def"),
        ("- abc\n\n1. def", "abc\n\n1. de"),
        ("- abc\n\n---\n\n1. def", "abc\n\n---\n\n1. def"),
        (
            "- abc\n\n```\nx\n```\n\n1. def",
            "abc\n\n```\nx\n```\n\n1. def",
        ),
        (
            "- abc\n\n[id]: /url\n\n1. def",
            "abc\n\n[id]: /url\n\n1. def",
        ),
        ("- 父\n  - abc\n- 母\n  1. def", "abc\n- 母\n  1. def"),
        ("```\n- abc\n- def\n```", "abc\n- def"),
    ] {
        let (mut app, dir) = live_doc("md-partial-list", source);
        let start = source.find(expected).unwrap();
        press(&mut app, start);
        drag_to(&mut app, start + expected.len());
        app.on_mouse_up(MouseButton::Left);
        settle(&mut app);
        assert_eq!(selected(&app), expected);
        let _ = std::fs::remove_dir_all(dir);
    }
}
