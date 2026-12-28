//! 生成目录是单击导航控件，正文链接仍保留地址提示和修饰键打开规则。

use super::*;
use crate::app::preview::markdown::laid;
use crate::keymap::Action;
use winc_editor::Command;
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
        .find(|(_, (_, target, ..))| target == url)
        .map(|(index, (rect, ..))| (index, *rect))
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
fn clicking_contents_whitespace_preserves_the_rendered_directory_and_selection() {
    for marker in ["[toc]", "[[TOC]]"] {
        let original = document(marker);
        let (mut app, dir) = live_doc("md-contents-whitespace", &original);
        let (_, first_link) = link(&app, &format!("{CONTENTS}开头"));
        let layout = app.preview.markdown.layout.as_ref().unwrap();
        let blank = (
            layout.left + layout.width() - 12.0,
            first_link.y + first_link.h / 2.0,
        );
        let md = &app.preview.markdown;
        let y = blank.1 - (md.area.y + layout.pad - md.scroll());
        let (block, offset) = layout.place_at(y).unwrap();
        assert_eq!(block, md.parsed.as_ref().unwrap().toc_blocks[0]);
        assert!(offset < layout.blocks[block].block.height);
        assert!(
            app.hits
                .markdown_links
                .iter()
                .all(|(rect, ..)| !rect.contains(blank.0, blank.1))
        );
        let selection = app.editor.active().unwrap().selection;
        let contents = contents_heights(&app);
        let shown = laid::full_text(&app).unwrap();

        for _ in 0..2 {
            super::click(&mut app, blank);
            settle(&mut app);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            assert!(!app.live_caret_shown());
            assert_eq!(contents_heights(&app), contents);
            assert_eq!(laid::full_text(&app).as_deref(), Some(shown.as_str()));
        }

        // 按原文查找目录标记时，跳转到生成的目录，标记仍不参与绘制。
        app.open_search(false);
        app.bars.find.input.set_text(marker);
        app.bars.search.query = marker.into();
        app.search_changed();
        settle(&mut app);
        assert!(app.bars.search.current_match().is_some());
        let shown = laid::full_text(&app).unwrap();
        assert!(
            shown.contains("目标标题") && !shown.contains(marker),
            "{shown}"
        );
        assert_eq!(doc_text(&app), original);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_contents_marker_without_headings_renders_an_empty_directory() {
    let (app, dir) = live_doc("md-empty-contents", "[toc]\n\nBody text\n");
    let md = &app.preview.markdown;
    let index = md.parsed.as_ref().unwrap().toc_blocks[0];
    let block = &md.layout.as_ref().unwrap().blocks[index].block;
    assert!(block.items.is_empty() && block.text.is_empty());
    assert!(laid::full_text(&app).unwrap().contains("Body text"));
    let _ = std::fs::remove_dir_all(&dir);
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
    assert_eq!(app.pointer.cursor_icon, winit::window::CursorIcon::Text);
    assert!(
        app.overlays
            .tooltip
            .last
            .borrow()
            .as_ref()
            .is_some_and(|(_, label, ..)| label.contains("#目标标题"))
    );

    app.pointer.modifiers = command_modifiers();
    app.refresh_pointer_hover();
    app.update_cursor_icon();
    assert_eq!(app.pointer.cursor_icon, winit::window::CursorIcon::Pointer);
    app.pointer.modifiers = ModifiersState::empty();
    app.refresh_pointer_hover();
    app.update_cursor_icon();
    assert_eq!(app.pointer.cursor_icon, winit::window::CursorIcon::Text);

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

fn center_edit(app: &mut App, text: &str, after: bool) {
    put_caret(app, text, after);
    let y = caret_screen_y(app);
    let md = &mut app.preview.markdown;
    md.scroll_to(md.scroll() + y - md.area.y - md.area.h / 2.0);
    paint(app);
}

fn contents_heights(app: &App) -> Vec<f32> {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    md.parsed
        .as_ref()
        .unwrap()
        .toc_blocks
        .iter()
        .map(|&i| laid.blocks[i].block.height)
        .collect()
}

fn source_screen_y(app: &App, source: usize) -> f32 {
    let md = &app.preview.markdown;
    let (_, y, _) = md.layout.as_ref().unwrap().caret_point(source).unwrap();
    md.area.y + y - md.scroll()
}

#[test]
fn wrapped_contents_keep_the_heading_in_place_and_allow_the_caret_to_wrap() {
    let body = "正文段落。\n\n".repeat(32);
    let original = format!("[toc]\n\n[[TOC]]\n\n# 开头\n\n{body}##### 标题\n\n{body}[toc]\n");
    let (mut app, dir) = live_doc("md-contents-wrap", &original);
    center_edit(&mut app, "##### 标题", true);
    app.preview.markdown.cost = Some(std::time::Duration::ZERO);
    let source = app.live_caret_source().unwrap() - "标题".len();
    let y = source_screen_y(&app, source);
    let caret = caret_screen_y(&app);
    let scroll = app.preview.markdown.scroll();
    let heights = contents_heights(&app);

    app.run(Command::Insert("长".repeat(128)));
    paint(&mut app);

    let next = contents_heights(&app);
    assert!(next.iter().zip(&heights).all(|(a, b)| a > b));
    let delta = next[0] + next[1] - heights[0] - heights[1];
    assert!((app.preview.markdown.scroll() - scroll - delta).abs() <= 1.0);
    assert!((source_screen_y(&app, source) - y).abs() <= 1.0);
    assert!(caret_screen_y(&app) > caret + 1.0);

    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), original);
    assert!((caret_screen_y(&app) - caret).abs() <= 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_and_last_contents_entry_compensate_the_placeholder_height() {
    let body = "正文段落。\n\n".repeat(32);
    let title = "长标题".repeat(43);
    let original = format!("[toc]\n\n{body}{title}\n\n{body}");
    let (mut app, dir) = live_doc("md-contents-placeholder", &original);
    center_edit(&mut app, &title, false);
    let scroll = app.preview.markdown.scroll();
    let placeholder = contents_heights(&app)[0];

    app.preview.markdown.cost = Some(std::time::Duration::ZERO);
    assert!(app.run_action(Action::MarkdownHeading6));
    paint(&mut app);
    let delta = contents_heights(&app)[0] - placeholder;
    assert!(delta > 1.0);
    assert!((app.preview.markdown.scroll() - scroll - delta).abs() <= 1.0);

    app.preview.markdown.cost = Some(std::time::Duration::ZERO);
    app.run(Command::Undo);
    paint(&mut app);
    assert_eq!(doc_text(&app), original);
    assert_eq!(contents_heights(&app)[0], placeholder);
    assert!((app.preview.markdown.scroll() - scroll).abs() <= 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn contents_updated_in_the_background_anchors_the_first_new_frame() {
    let original = document("[toc]");
    let (mut app, dir) = live_doc("md-contents-background", &original);
    center_edit(&mut app, "## 目标标题", true);
    app.preview.markdown.cost = Some(crate::app::preview::markdown::INLINE_PARSE * 1000);
    let serial = app.preview.markdown.parse_serial;

    app.run(Command::Insert("长".repeat(128)));
    paint(&mut app);
    assert_eq!(app.preview.markdown.parse_serial, serial);
    let heading = original.find("目标标题\n").unwrap();
    let y = source_screen_y(&app, heading);
    let height = contents_heights(&app)[0];

    app.wait_for_markdown();
    assert_ne!(app.preview.markdown.parse_serial, serial);
    paint(&mut app);
    assert!(contents_heights(&app)[0] > height);
    assert!((source_screen_y(&app, heading) - y).abs() <= 1.0);
    let scroll = app.preview.markdown.scroll();
    paint(&mut app);
    assert!((app.preview.markdown.scroll() - scroll).abs() <= 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}
