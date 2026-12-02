//! 并排差异中文字区的宽度分配。

use super::*;
use crate::app::{DIFF_TEXT_PAD, DiffParts, diff_parts};
use winc_editor::diff_view::{DiffSide, DiffView, LEFT};
use winit::window::CursorIcon;

fn split_view() -> DiffView {
    let language = winc_syntax::detect("sample.rs");
    DiffView::new(
        DiffSide::new("old", "one\n", None, language),
        DiffSide::new("new", "two\n", None, language),
    )
}

#[test]
fn default_split_preserves_the_equal_layout() {
    let view = split_view();
    for width in [800.0, 801.0, 801.5, 300.0, 100.0] {
        let area = Rect::new(17.0, 5.0, width, 300.0);
        let implicit = diff_parts(area, &view, 8.0, None);
        let explicit = diff_parts(area, &view, 8.0, Some(0.5));
        assert_eq!(implicit, explicit);
        let middle = 2.0 * 36.0 + 48.0;
        let old_left = ((area.w - middle) / 2.0).max(0.0).floor();
        let old_right_x = area.x + old_left + middle;
        assert_eq!(implicit.panes[LEFT].text.w, old_left);
        assert_eq!(implicit.panes[RIGHT].text.x, old_right_x);
        assert_eq!(
            implicit.panes[RIGHT].text.w,
            (area.right() - old_right_x).max(0.0)
        );
    }
}

#[test]
fn asymmetric_split_floors_the_left_width_and_keeps_columns_contiguous() {
    let mut view = split_view();
    view.panel = 200.0;
    view.panel_shown = 1.0;
    view.blamed = [true, true];
    let area = Rect::new(17.0, 5.0, 1122.0, 300.0);
    let parts = diff_parts(area, &view, 8.0, Some(0.3));
    let [left, right] = parts.panes;
    let columns = [
        parts.files,
        left.text,
        left.gutter,
        left.blame,
        parts.ribbon,
        right.blame,
        right.gutter,
        right.text,
    ];
    let middle: f32 = columns[2..7].iter().map(|col| col.w).sum();
    let free = area.w - parts.files.w - middle;
    assert_eq!(parts.files.w, 200.0);
    assert_eq!(free, 482.0);
    assert_eq!(left.text.w, 144.0);
    assert_eq!(right.text.w, 338.0);
    for pair in columns.windows(2) {
        assert_eq!(pair[0].right(), pair[1].x);
    }
    assert_eq!(right.text.right(), area.right());
}

#[test]
fn split_clamps_extremes_and_divides_narrow_areas_equally() {
    let view = split_view();
    let widths = |width, share| {
        diff_parts(Rect::new(17.0, 5.0, width, 300.0), &view, 8.0, Some(share))
            .panes
            .map(|pane| pane.text.w)
    };
    assert_eq!(widths(800.0, 0.0), [120.0, 560.0]);
    assert_eq!(widths(800.0, 1.0), [560.0, 120.0]);
    assert_eq!(widths(800.5, 1.0), [560.0, 120.5]);
    for share in [0.0, 0.3, 1.0] {
        assert_eq!(widths(360.0, share), [120.0, 120.0]);
        assert_eq!(widths(359.0, share), [119.0, 120.0]);
        assert_eq!(widths(300.0, share), [90.0, 90.0]);
    }
}

#[test]
fn unified_layout_ignores_the_split_share() {
    let mut view = split_view();
    view.set_unified(true);
    let area = Rect::new(17.0, 5.0, 801.0, 300.0);
    let default = diff_parts(area, &view, 8.0, None);
    for share in [0.0, 0.3, 0.5, 1.0] {
        assert_eq!(diff_parts(area, &view, 8.0, Some(share)), default);
    }
}

fn open_diff(name: &str) -> Option<(App, PathBuf)> {
    let (mut app, root) = git_app(name, true)?;
    app.fetch_changes(&root.join("src/main.rs"), Target::Open);
    paint(&mut app);
    Some((app, root))
}

fn active_view(app: &App) -> &DiffView {
    app.editor.active().unwrap().diff.as_deref().unwrap()
}

fn parts(app: &App) -> DiffParts {
    app.diff_parts(active_view(app))
}

fn hit_rect(app: &App, target: DiffTarget) -> Rect {
    app.hits.diff.iter().find(|(_, t)| *t == target).unwrap().0
}

fn press_ribbon(app: &mut App) -> (f32, f32) {
    let rect = hit_rect(app, DiffTarget::Split);
    let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    assert!(matches!(app.pointer.drag, Drag::DiffSplit { .. }));
    (x, y)
}

#[test]
fn ribbon_hover_shows_resize_and_keeps_button_priority() {
    let Some((mut app, _)) = open_diff("git-diff-split-hover") else {
        return;
    };
    let parts = parts(&app);
    let ribbon = hit_rect(&app, DiffTarget::Split);
    assert_eq!(ribbon, parts.ribbon.intersect(parts.body));
    let include = hit_rect(&app, DiffTarget::Include(0));
    let (x, y) = (ribbon.x + ribbon.w / 2.0, include.y + include.h / 2.0);
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.hover, Hover::Diff(DiffTarget::Split));
    assert_eq!(app.pointer.cursor_icon, CursorIcon::ColResize);
    paint(&mut app);
    assert!(near(pixel(&app, (x, y)), app.palette.accent));

    for target in [DiffTarget::Revert(0), DiffTarget::Include(0)] {
        let rect = hit_rect(&app, target);
        let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        assert!(ribbon.contains(x, y));
        app.on_mouse_move(x, y);
        assert_eq!(app.pointer.hover, Hover::Diff(target));
        assert_ne!(app.pointer.cursor_icon, CursorIcon::ColResize);
    }
}

#[test]
fn ribbon_drag_moves_panes_and_include_hit_then_double_click_resets() {
    let Some((mut app, _)) = open_diff("git-diff-split-drag") else {
        return;
    };
    let before = parts(&app);
    let include = hit_rect(&app, DiffTarget::Include(0));
    let (x, y) = press_ribbon(&mut app);
    app.clear_frame_dirty();
    app.on_mouse_move(x - 100.0, y);
    assert!(app.frame_dirty());
    paint(&mut app);
    let moved = parts(&app);
    assert_eq!(moved.panes[LEFT].text.w, before.panes[LEFT].text.w - 100.0);
    assert_eq!(
        moved.panes[RIGHT].text.w,
        before.panes[RIGHT].text.w + 100.0
    );
    assert_eq!(hit_rect(&app, DiffTarget::Include(0)).x, include.x - 100.0);
    assert!(app.diff.split_share.is_some());
    app.on_mouse_up(MouseButton::Left);

    double_click(&mut app, (x - 100.0, y));
    paint(&mut app);
    assert_eq!(app.diff.split_share, None);
    assert_eq!(parts(&app), before);
}

#[test]
fn ribbon_drag_leaves_each_clamp_on_the_first_pixel_back() {
    let Some((mut app, _)) = open_diff("git-diff-split-clamp") else {
        return;
    };
    let (x, y) = press_ribbon(&mut app);
    for (side, direction) in [(LEFT, -1.0), (RIGHT, 1.0)] {
        let outside = x + direction * 2000.0;
        app.on_mouse_move(outside, y);
        paint(&mut app);
        let clamped = parts(&app).panes[side].text.w;
        assert!((120.0..121.0).contains(&clamped));
        assert_eq!(app.pointer.hover, Hover::None);
        assert_eq!(app.pointer.cursor_icon, CursorIcon::ColResize);

        app.on_mouse_move(outside - direction, y);
        paint(&mut app);
        assert_eq!(parts(&app).panes[side].text.w, clamped + 1.0);
    }
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.pointer.drag, Drag::None);
    assert_ne!(app.pointer.cursor_icon, CursorIcon::ColResize);
}

#[test]
fn unified_diff_has_no_ribbon_handle() {
    let Some((mut app, _)) = open_diff("git-diff-split-unified") else {
        return;
    };
    let ribbon = hit_rect(&app, DiffTarget::Split);
    app.settings_toggle(Setting::DiffInline);
    paint(&mut app);
    assert!(active_view(&app).is_unified());
    assert!(app.hits.diff.iter().all(|(_, t)| *t != DiffTarget::Split));
    app.on_mouse_move(ribbon.x + ribbon.w / 2.0, ribbon.y + ribbon.h / 2.0);
    assert_ne!(app.pointer.hover, Hover::Diff(DiffTarget::Split));
    assert_ne!(app.pointer.cursor_icon, CursorIcon::ColResize);
}

#[test]
fn ribbon_drag_updates_word_wrap_before_release() {
    let Some((mut app, _)) = open_diff("git-diff-split-wrap") else {
        return;
    };
    app.config.word_wrap = Some(true);
    paint(&mut app);
    let (before, tab_width) = active_view(&app).wrap().unwrap();
    let (x, y) = press_ribbon(&mut app);
    let left = parts(&app).panes[LEFT].text.w;
    app.on_mouse_move(x - 100.0, y);
    paint(&mut app);
    let expected = ((left - 100.0 - 2.0 * DIFF_TEXT_PAD) / app.metrics.cell).floor() as usize;
    assert!(expected < before);
    assert_eq!(active_view(&app).wrap(), Some((expected, tab_width)));
    assert!(matches!(app.pointer.drag, Drag::DiffSplit { .. }));
    app.on_mouse_up(MouseButton::Left);
}
