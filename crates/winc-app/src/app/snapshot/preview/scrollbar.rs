//! 预览缩略图右侧竖滚动条的几何、命中和拖动回归。

use super::*;
use crate::layout::{Scrollbar, scrollbar_thumb};
use crate::theme::SCROLLBAR_HIT;

fn long_document() -> String {
    (0..100)
        .map(|i| format!("Paragraph {i}: preview scrollbar navigation.\n\n"))
        .collect()
}

fn enable_minimap(app: &mut App) {
    app.settings_toggle(Setting::MarkdownMinimap);
    settle(app);
    assert!(app.layout.markdown_minimap.w > 0.0);
}

#[test]
fn preview_scrollbar_stays_right_of_the_map_without_changing_content_width() {
    let (mut app, dir) = live_doc("md-scrollbar-layout", &long_document());
    let original = app.preview.markdown.area;
    assert_eq!(app.layout.markdown_scrollbar(original), original);
    enable_minimap(&mut app);
    let content = app.preview.markdown.area;
    let map = app.layout.markdown_minimap;
    let track = app.layout.markdown_scrollbar(content);
    assert_eq!(original.w - content.w, 84.0);
    assert_eq!(content.right(), map.x);
    assert_eq!(map.w, 84.0 - SCROLLBAR_HIT);
    assert_eq!(map.right(), track.right() - SCROLLBAR_HIT);
    assert_eq!(track, app.layout.editor);
    assert_eq!((track.y, track.h), (content.y, content.h));

    // 分栏不显示预览缩略图，滚动条仍贴在右侧预览自身的边缘。
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    assert_eq!(
        app.layout.markdown_scrollbar(app.preview.markdown.area),
        app.preview.markdown.area
    );

    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    app.settings_toggle(Setting::MarkdownMinimap);
    settle(&mut app);
    assert_eq!(app.preview.markdown.area, original);
    assert_eq!(app.layout.markdown_scrollbar(original), original);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_rightmost_preview_scrollbar_drags_without_hitting_the_map_or_text() {
    let text = long_document();
    let (mut app, dir) = live_doc("md-scrollbar-map-drag", &text);
    enable_minimap(&mut app);
    let content = app.preview.markdown.area;
    let map = app.layout.markdown_minimap;
    let track = app.layout.markdown_scrollbar(content);
    let thumb = scrollbar_thumb(
        track,
        app.preview.markdown.scroll(),
        app.preview.markdown.height,
    )
    .unwrap();
    let x = thumb.x + thumb.w / 2.0;
    let y = thumb.y + thumb.h / 2.0;
    assert!(x > map.right());
    assert_eq!(
        app.scroll_target_at(x, y),
        crate::app::ScrollTarget::Markdown
    );
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Markdown));
    app.on_mouse_down(MouseButton::Left);
    assert!(matches!(
        app.pointer.drag,
        crate::app::Drag::Scrollbar {
            bar: Scrollbar::Markdown,
            ..
        }
    ));
    app.on_mouse_move(x, track.bottom() + 50.0);
    assert!((app.preview.markdown.scroll() - app.preview.markdown.max_scroll()).abs() < 1.0);
    app.on_mouse_move(x, track.y - 50.0);
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    app.on_mouse_up(MouseButton::Left);

    // 原来位于缩略图左侧的滚动条区域现在属于正文，缩略图本身仍有独立命中。
    app.on_mouse_move(content.right() - 2.0, content.y + content.h / 2.0);
    assert_ne!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Markdown));
    app.on_mouse_move(map.x + map.w / 2.0, map.y + map.h / 2.0);
    assert_eq!(app.pointer.hover, Hover::MarkdownMinimap);
    super::click(&mut app, (x, track.bottom() - 4.0));
    assert!(app.preview.markdown.scroll() > 0.0);
    assert_eq!(doc_text(&app), text);
    assert!(app.preview.markdown.selection.is_none());

    // 模态设置覆盖滚动条时不会穿透点击到下层。
    app.open_settings();
    paint(&mut app);
    let before = app.preview.markdown.scroll();
    super::click(&mut app, (x, y));
    assert_eq!(app.preview.markdown.scroll(), before);
    assert!(!matches!(
        app.pointer.drag,
        crate::app::Drag::Scrollbar { .. }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_wide_table_keeps_its_horizontal_scrollbar_separate_from_the_preview_track() {
    let table = format!(
        "Introduction\n\n|{}\n|{}\n|{}\n\n",
        " column |".repeat(18),
        " --- |".repeat(18),
        " long value |".repeat(18)
    );
    let (mut app, dir) = live_doc("md-scrollbar-table", &(table + &long_document()));
    enable_minimap(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (i, entry) = laid
        .blocks
        .iter()
        .enumerate()
        .find(|(_, entry)| !entry.block.scrolls.is_empty())
        .unwrap();
    let strip = entry.block.scrolls[0].rect;
    let point = (
        laid.left + strip.x + 10.0,
        app.preview.markdown.area.y + laid.pad + laid.tops[i] + strip.y + 5.0,
    );
    app.on_mouse_move(point.0, point.1);
    paint(&mut app);
    let bar = app
        .hits
        .markdown_table_bar
        .expect("wide table has a horizontal scrollbar");
    let content = app.preview.markdown.area;
    let track = app.layout.markdown_scrollbar(content);
    let y = bar.track.bottom() - 4.0;
    assert!(content.contains(bar.track.x + 4.0, y));
    app.on_mouse_move(bar.track.x + 4.0, y);
    assert_eq!(
        app.pointer.hover,
        Hover::Scrollbar(Scrollbar::MarkdownTable)
    );
    app.on_mouse_move(track.right() - 4.0, y);
    assert_eq!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Markdown));
    let horizontal = app.markdown_table_scroll(bar.key);
    app.scroll_target_by(
        crate::app::ScrollTarget::Markdown,
        (track.right() - 4.0, y),
        false,
        (-100.0, 0.0),
    );
    assert_eq!(app.markdown_table_scroll(bar.key), horizontal);
    let _ = std::fs::remove_dir_all(&dir);
}
