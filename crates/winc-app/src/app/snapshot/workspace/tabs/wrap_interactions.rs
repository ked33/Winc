//! 多行标签的点击、滚动、跨行排序和关闭交互。

use super::*;

fn wrapped_app() -> App {
    let mut app = blank_app(false);
    app.config.ui_animations = Some(false);
    app.config.quit_on_last_tab_close = Some(false);
    for _ in 0..10 {
        app.new_file();
    }
    let renderer = offscreen(&app, (540.0, 700.0), SCALE);
    app.frame.renderer = Some(renderer);
    paint(&mut app);
    assert!(app.tabs.layout.wrapped);
    assert_eq!(app.hits.tabs.len(), app.editor.tab_count());
    app
}

#[test]
fn second_row_clicks_and_wheels_keep_tabs_visible() {
    let mut app = wrapped_app();
    let index = app
        .hits
        .tabs
        .iter()
        .find(|hit| hit.tab.y > app.hits.tabs[0].tab.y)
        .unwrap()
        .index;
    let point = tab_point(&app, index);
    click(&mut app, point);
    paint(&mut app);
    let active = app.editor.active().unwrap().id;
    app.on_wheel(winit::event::MouseScrollDelta::LineDelta(0.0, -3.0));
    paint(&mut app);
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(app.tabs.scroll, 0.0);
    assert_eq!(app.tabs.max_scroll(), 0.0);
    assert_eq!(app.hits.tabs.len(), app.editor.tab_count());
}

#[test]
fn crossing_rows_reorders_and_follows_the_grabbed_position() {
    let mut app = wrapped_app();
    let first = app.editor.documents[0].id;
    let from = tab_point(&app, 0);
    let last = app.hits.tabs.last().unwrap().tab;
    let to = (last.x + last.w / 2.0 + 2.0, last.y + last.h / 2.0);
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to.0, to.1);
    assert_eq!(app.dragged_tab().map(|drag| drag.0), Some(first));
    assert!(app.dragged_tab_top().unwrap() > 0.0);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    assert_eq!(app.editor.tabs().last().unwrap().id, first);
    assert_eq!(app.editor.active().unwrap().id, first);
    assert!(app.tabs.slides.is_empty());
}

#[test]
fn selected_tabs_cross_rows_as_an_ordered_group() {
    let mut app = wrapped_app();
    let group = [app.editor.documents[0].id, app.editor.documents[1].id];
    app.activate_tab(0);
    app.tabs.marked = group.to_vec();
    paint(&mut app);
    let from = tab_point(&app, 0);
    let last = app.hits.tabs.last().unwrap().tab;
    let to = (last.x + last.w / 2.0 + 2.0, last.y + last.h / 2.0);
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to.0, to.1);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    let ids: Vec<_> = app.editor.tabs().iter().map(|doc| doc.id).collect();
    assert_eq!(&ids[ids.len() - group.len()..], &group);
    assert_eq!(app.editor.active().unwrap().id, group[0]);
}

#[test]
fn dragging_a_pinned_tab_past_regular_tabs_preserves_their_order() {
    let mut app = wrapped_app();
    app.editor.pin_tab(0, true);
    paint(&mut app);
    let before: Vec<_> = app.editor.tabs().iter().map(|doc| doc.id).collect();
    let from = tab_point(&app, 0);
    let last = app.hits.tabs.last().unwrap().tab;
    let to = (last.x + last.w / 2.0 + 2.0, last.y + last.h / 2.0);
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to.0, to.1);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    let after: Vec<_> = app.editor.tabs().iter().map(|doc| doc.id).collect();
    assert_eq!(after, before);
    assert!(app.editor.tabs()[0].is_pinned());
}

#[test]
fn closing_a_wrapped_tab_uses_natural_widths_and_no_horizontal_ghosts() {
    let mut app = wrapped_app();
    let point = tab_point(&app, app.editor.tab_count() - 1);
    let count = app.editor.tab_count();
    app.on_mouse_move(point.0, point.1);
    app.on_mouse_down(MouseButton::Middle);
    app.on_mouse_up(MouseButton::Middle);
    paint(&mut app);
    assert_eq!(app.editor.tab_count(), count - 1);
    assert!(app.tabs.width_lock.is_none());
    assert!(app.tabs.closing.is_empty());
    assert!(app.tabs.slides.is_empty());
    assert!(app.tabs.opening.is_empty());
}

#[test]
fn gaps_in_wrapped_rows_do_not_receive_editor_clicks() {
    let mut app = wrapped_app();
    let point = (app.layout.tabs.x + 1.0, app.layout.tabs.y + TOP_BAR + 1.0);
    app.on_mouse_move(point.0, point.1);
    assert!(!app.over_editor_text());
    let selection = app.editor.active().unwrap().selection;
    click(&mut app, point);
    assert_eq!(app.editor.active().unwrap().selection, selection);
}
