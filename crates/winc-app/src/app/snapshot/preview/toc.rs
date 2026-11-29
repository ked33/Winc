//! 浮动大纲的默认关闭、独立配置、即时隐藏和正文空间回收。

use super::*;
use crate::app::preview::markdown::TocTarget;

fn headings() -> String {
    (0..50)
        .map(|i| format!("## Heading {i}\n\nParagraph {i} keeps this document scrollable.\n\n"))
        .collect()
}

fn body(app: &App) -> (f32, f32) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    (laid.left, laid.key.width)
}

#[test]
fn floating_outline_defaults_off_and_releases_its_body_space_when_disabled() {
    let (mut app, dir) = live_doc("md-toc-toggle", &headings());
    app.config.markdown_text_width = Some(winc_config::TextWidth::Full);
    // 旧窗口保存的固定状态不能绕过新开关。
    app.state.markdown_toc_pinned = true;
    settle(&mut app);
    assert!(!app.markdown_toc_on());
    assert!(app.hits.markdown_toc.is_empty());
    assert!(app.hits.markdown_toc_tops.is_empty());
    assert!(app.hits.markdown_toc_blocks.is_empty());
    let unreserved = body(&app);
    let area = app.preview.markdown.area;
    assert!((unreserved.0 - area.x - 32.0).abs() <= 0.5);
    assert_eq!(unreserved.1, (area.w - 64.0).floor());
    let sidebar = (app.config.outline, app.layout.outline);

    app.settings_toggle(Setting::MarkdownToc);
    settle(&mut app);
    assert!(body(&app).0 > unreserved.0);
    assert!(body(&app).1 < unreserved.1);
    assert!(
        app.hits
            .markdown_toc
            .iter()
            .any(|(_, target)| matches!(target, TocTarget::Heading(_)))
    );
    let hit = app.hits.markdown_toc[0].0;
    let at = (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
    app.on_mouse_move(at.0, at.1);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    app.settings_toggle(Setting::MarkdownToc);
    assert!(app.hits.markdown_toc.is_empty());
    assert!(app.preview.markdown.toc_rest.is_none());
    assert!(app.preview.markdown.toc_glow.is_none());
    assert!(app.preview.markdown.toc_close.is_none());
    assert!(app.state.markdown_toc_pinned, "隐藏不清除固定偏好");
    settle(&mut app);
    assert_eq!(body(&app), unreserved);
    assert_eq!((app.config.outline, app.layout.outline), sidebar);
    assert!(!matches!(app.pointer.hover, Hover::MarkdownToc(_)));

    // 关闭后旧的点击、滚轮和拖动目标都不再触发跳转，也不能改变固定偏好。
    let scroll = app.preview.markdown.scroll();
    app.press_toc(TocTarget::Heading(20));
    app.press_toc(TocTarget::Pin);
    assert!(!app.scroll_toc(at, -120.0));
    app.drag_toc_scrollbar(area.bottom(), 0.0);
    assert_eq!(app.preview.markdown.scroll(), scroll);
    assert!(app.state.markdown_toc_pinned);
    assert_eq!(app.preview.markdown.toc_list.track, Rect::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reloading_the_floating_outline_setting_closes_hovered_lists_and_restores_the_preference() {
    let (mut app, dir) = live_doc("md-toc-reload", &headings());
    app.settings_toggle(Setting::MarkdownToc);
    settle(&mut app);
    let bars = app
        .hits
        .markdown_toc
        .iter()
        .find(|(_, target)| *target == TocTarget::Bars)
        .unwrap()
        .0;
    rest_on_toc(&mut app, bars.x + 4.0, bars.y + 10.0);
    paint(&mut app);
    assert!(app.preview.markdown.toc_list.card.w > 0.0);
    assert!(
        app.hits
            .markdown_toc
            .iter()
            .any(|(_, target)| matches!(target, TocTarget::Heading(_)))
    );
    let (restored, problems) = Config::parse(&app.config.to_json());
    assert!(problems.is_empty());

    let mut disabled = restored.clone();
    disabled.markdown_toc = Some(false);
    app.adopt_config(disabled);
    assert!(app.hits.markdown_toc.is_empty());
    assert!(app.preview.markdown.toc_fade.is_none());
    assert!(app.preview.markdown.toc_rest.is_none());
    assert!(app.preview.markdown.toc_top.is_none());
    assert_eq!(app.preview.markdown.toc_list.card, Rect::default());
    settle(&mut app);
    assert!(app.hits.markdown_toc.is_empty());

    app.adopt_config(restored);
    settle(&mut app);
    assert!(app.markdown_toc_on());
    assert!(!app.hits.markdown_toc.is_empty());
    app.settings_reset(Setting::MarkdownToc);
    settle(&mut app);
    assert!(!app.markdown_toc_on());
    assert!(app.hits.markdown_toc.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
