//! 列表扩选使用实际排版坐标，校验按下、拖动、释放和继续调整选区时的原文范围。

use super::*;
use crate::app::preview::markdown::laid;
use winc_core::Selection;
use winit::keyboard::{ModifiersState, NamedKey};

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

#[test]
fn shift_click_selects_both_list_diagonals_immediately_and_escape_restores_the_anchor() {
    for list in ["- a\n- b", "10) a\r\n11) b", "* [x] a\n\n* [ ] b"] {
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
    let list = "- abc\n- def";
    for (anchor, head, expand, shrink) in [
        (2, 10, NamedKey::ArrowRight, NamedKey::ArrowLeft),
        (11, 3, NamedKey::ArrowLeft, NamedKey::ArrowRight),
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

#[test]
fn ordinary_text_selections_do_not_expand_to_list_items() {
    for (source, expected) in [
        ("- abc\n- def", "abc"),
        ("- abc\n- def", "bc\n- def"),
        ("- abc\n- def", "abc\n- de"),
        ("- abc\n\n正文\n\n- def", "abc\n\n正文\n\n- def"),
        ("- abc\n  - def", "abc\n  - def"),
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
