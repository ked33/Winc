//! 生成目录是单击导航控件，正文链接仍保留地址提示和修饰键打开规则。

use super::*;
use crate::app::preview::markdown::laid;
use winc_preview::markdown::syntax::CONTENTS;
use winit::keyboard::ModifiersState;

fn document(marker: &str) -> String {
    let before = "正文段落用于保持目标标题在视口之外。\n\n".repeat(35);
    let after = "目标后的正文，用于保留顶部对齐空间。\n\n".repeat(20);
    format!("{marker}\n\n[正文链接](#目标标题)\n\n# 开头\n\n{before}## 目标标题\n\n{after}")
}

fn link(app: &App, url: &str) -> (usize, Rect) {
    app.hits
        .markdown_links
        .iter()
        .enumerate()
        .find(|(_, (_, target))| target == url)
        .map(|(index, (rect, _))| (index, *rect))
        .expect("链接在当前视口内")
}

fn hover(app: &mut App, rect: Rect) {
    app.on_mouse_move(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    app.overlays.tooltip.last.borrow_mut().take();
    app.overlays.tooltip.leaving = None;
    app.overlays.tooltip.since = Some(
        std::time::Instant::now()
            - crate::theme::TOOLTIP_DELAY
            - crate::app::animation::TOOLTIP_FADE,
    );
    paint(app);
}

#[test]
fn generated_contents_links_have_no_tooltip_and_open_with_a_plain_click() {
    for marker in ["[toc]", "[[TOC]]"] {
        let original = document(marker);
        let (mut app, dir) = live_doc("md-contents-click", &original);
        app.pointer.modifiers = ModifiersState::empty();
        let url = format!("{CONTENTS}目标标题");
        let (index, rect) = link(&app, &url);
        assert!(app.markdown_link_is_control(index));
        hover(&mut app, rect);
        assert_eq!(app.pointer.hover, Hover::MarkdownLink(index));
        assert!(app.overlays.tooltip.last.borrow().is_none());

        let selection = app.editor.active().unwrap().selection;
        let target = laid::anchor_box(&app, "目标标题").unwrap().0;
        assert!(target > app.preview.markdown.area.h);
        super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        settle(&mut app);
        assert!((app.preview.markdown.scroll() - target).abs() < 1.0);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_eq!(doc_text(&app), original);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn handwritten_anchor_links_keep_their_tooltip_and_command_click_behavior() {
    let original = document("[toc]");
    let (mut app, dir) = live_doc("md-body-anchor-click", &original);
    app.pointer.modifiers = ModifiersState::empty();
    let (index, rect) = link(&app, "#目标标题");
    assert!(!app.markdown_link_is_control(index));
    hover(&mut app, rect);
    assert_eq!(app.pointer.hover, Hover::MarkdownLinkText(index));
    assert!(
        app.overlays
            .tooltip
            .last
            .borrow()
            .as_ref()
            .is_some_and(|(_, label, _)| label.contains("#目标标题"))
    );

    let before = app.preview.markdown.scroll();
    super::click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    settle(&mut app);
    assert!((app.preview.markdown.scroll() - before).abs() < 1.0);
    let (_, rect) = link(&app, "#目标标题");
    let target = laid::anchor_box(&app, "目标标题").unwrap().0;
    command_click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    settle(&mut app);
    assert!((app.preview.markdown.scroll() - target).abs() < 1.0);
    assert_eq!(doc_text(&app), original);
    let _ = std::fs::remove_dir_all(&dir);
}
