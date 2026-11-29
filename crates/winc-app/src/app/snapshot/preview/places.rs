//! Markdown 标签按浏览位置恢复，延迟排版不能抢回用户后续的滚动或查找。

use super::*;
use crate::app::preview::markdown::{ImageSlot, laid};
use winc_core::Selection;

fn paragraphs() -> String {
    (0..60)
        .map(|i| format!("第 {i:02} 段：用于核对浏览位置的中文与 English 正文。\n\n"))
        .collect()
}

fn source_y(app: &App, source: usize) -> f32 {
    app.preview
        .markdown
        .layout
        .as_ref()
        .unwrap()
        .caret_point(source)
        .unwrap()
        .1
}

fn offset(app: &App, source: usize) -> f32 {
    source_y(app, source) - app.preview.markdown.scroll()
}

fn assert_offset(app: &App, source: usize, expected: f32) {
    let actual = offset(app, source);
    assert!(
        (actual - expected).abs() < 1.0,
        "浏览位置偏移：{actual} != {expected}，原文字节 {source}"
    );
}

fn browse_to(app: &mut App, source: usize) -> f32 {
    let y = source_y(app, source) + 3.25;
    app.scroll_markdown_to(y);
    paint(app);
    assert!(app.preview.markdown.scroll() > 0.0);
    offset(app, source)
}

fn switch_to(app: &mut App, id: DocumentId) {
    let index = app.editor.index_of(id).unwrap();
    app.activate_tab(index);
}

fn second_tab(app: &mut App, dir: &Path) -> DocumentId {
    let path = dir.join("SECOND.md");
    std::fs::write(&path, paragraphs()).unwrap();
    app.open_path(&path);
    paint(app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(app);
    app.start_live_editing();
    settle(app);
    app.editor.active().unwrap().id
}

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

#[test]
fn two_editable_markdown_tabs_restore_browsing_without_following_the_old_caret() {
    let text = paragraphs();
    let (mut app, dir) = live_doc("md-tab-browsing", &text);
    app.start_live_editing();
    app.select(2, 2);
    settle(&mut app);
    let first = app.editor.active().unwrap().id;
    let first_selection = app.editor.active().unwrap().selection;
    let first_source = text.find("第 20 段").unwrap();
    let first_offset = browse_to(&mut app, first_source);

    let second = second_tab(&mut app, &dir);
    app.select(4, 4);
    settle(&mut app);
    let second_selection = app.editor.active().unwrap().selection;
    let second_source = text.find("第 32 段").unwrap();
    let second_offset = browse_to(&mut app, second_source);

    for _ in 0..2 {
        switch_to(&mut app, first);
        settle(&mut app);
        assert_offset(&app, first_source, first_offset);
        assert_eq!(app.editor.active().unwrap().selection, first_selection);
        assert!(app.live_caret_shown());
        switch_to(&mut app, second);
        settle(&mut app);
        assert_offset(&app, second_source, second_offset);
        assert_eq!(app.editor.active().unwrap().selection, second_selection);
        assert!(app.live_caret_shown());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edits_to_an_inactive_markdown_tab_keep_the_same_text_at_the_viewport_top() {
    let text = paragraphs();
    let (mut app, dir) = live_doc("md-tab-inactive-edit", &text);
    app.start_live_editing();
    settle(&mut app);
    let first = app.editor.active().unwrap().id;
    let source = text.find("第 24 段").unwrap();
    let before = browse_to(&mut app, source);
    let second = second_tab(&mut app, &dir);

    let inserted = "# 新插入的标题\n\n前文增加一段，原来的正文仍应停在相同位置。\n\n";
    let doc = app.editor.document_mut(first).unwrap();
    doc.selection = Selection::point(0);
    doc.execute(Command::Insert(inserted.into()), 20, 4);
    assert_eq!(app.editor.active().unwrap().id, second);
    switch_to(&mut app, first);
    settle(&mut app);
    assert_eq!(doc_text(&app), format!("{inserted}{text}"));
    assert_offset(&app, source + inserted.len(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_long_paragraph_restores_its_visible_text_after_the_width_changes_in_another_tab() {
    let paragraph: String = (0..140)
        .map(|i| format!("文字{i:03} English words for wrapping. "))
        .collect();
    let text = format!("开头。\n\n{paragraph}\n\n{}", paragraphs());
    let (mut app, dir) = live_doc("md-tab-paragraph-width", &text);
    app.set_text_width(winc_config::TextWidth::Full);
    app.start_live_editing();
    settle(&mut app);
    let first = app.editor.active().unwrap().id;
    browse_to(&mut app, text.find("文字080").unwrap());
    // 记录真正位于顶边的显示行首，避免任意单词在折行后进入上一行。
    let md = &app.preview.markdown;
    let left = md.layout.as_ref().unwrap().left;
    let source = laid::source_at(&app, left, md.area.y + 1.0).unwrap();
    let before = offset(&app, source);
    let old_width = md.layout.as_ref().unwrap().width();
    second_tab(&mut app, &dir);

    app.frame.renderer =
        Some(Renderer::offscreen(900.0, SIZE.1, SCALE, app.palette.frame_bg, None, None).unwrap());
    app.relayout();
    settle(&mut app);
    switch_to(&mut app, first);
    settle(&mut app);
    assert!(app.preview.markdown.layout.as_ref().unwrap().width() < old_width - 100.0);
    assert_offset(&app, source, before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 图片只需几十像素宽；切回时先明确标为 Loading，阻止文件读取线程提前返回掩盖恢复过程。
fn restore_with_loading_image(name: &str) -> (App, PathBuf, PathBuf, ImageSlot, usize, f32) {
    let dir = sample_folder(name);
    let image = dir.join("tall.png");
    let png = winc_editor::paste::encode_png(40, 300, &[200; 40 * 300 * 4]).unwrap();
    std::fs::write(&image, png).unwrap();
    let path = dir.join("LIVE.md");
    let text = format!("![图](tall.png)\n\n{}", paragraphs());
    std::fs::write(&path, &text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    app.start_live_editing();
    settle(&mut app);
    let first = app.editor.active().unwrap().id;
    let source = text.find("第 24 段").unwrap();
    let before = browse_to(&mut app, source);
    let loaded = app.preview.markdown.images.remove(&image).unwrap();
    assert!(matches!(loaded, ImageSlot::Ready { .. }));
    second_tab(&mut app, &dir);
    switch_to(&mut app, first);
    // 先切换解析上下文，再在尚未绘制（不会请求图片）时注入确定性的等待状态。
    app.advance_markdown();
    app.wait_for_markdown();
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Loading);
    draw_once(&mut app);
    assert!(matches!(
        app.preview.markdown.images.get(&image),
        Some(ImageSlot::Loading)
    ));
    (app, dir, image, loaded, source, before)
}

fn deliver_image(app: &mut App, path: PathBuf, loaded: ImageSlot) {
    app.preview.markdown.images.insert(path.clone(), loaded);
    app.preview.markdown.loaded.push(path);
    app.preview.markdown.images_version += 1;
    draw_once(app);
    settle(app);
}

#[test]
fn switching_back_keeps_the_browsed_text_while_an_image_above_finishes_loading() {
    let (mut app, dir, image, loaded, source, before) =
        restore_with_loading_image("md-tab-late-image");
    assert_offset(&app, source, before);
    let placeholder_y = source_y(&app, source);
    deliver_image(&mut app, image, loaded);
    assert!(source_y(&app, source) > placeholder_y + 100.0);
    assert_offset(&app, source, before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restored_browsing_does_not_override_a_manual_scroll_or_explicit_find() {
    for find in [false, true] {
        let (mut app, dir, image, loaded, old_source, _) =
            restore_with_loading_image("md-tab-user-navigation");
        let text = doc_text(&app);
        let source = text.find("第 42 段").unwrap();
        if find {
            let doc = app.editor.active_mut().unwrap();
            let rope = doc.text().rope().unwrap();
            let start = rope.byte_to_char(source);
            let end = start + "第 42 段".chars().count();
            doc.selection = Selection::new(start, end);
            assert!(app.reveal_live_find_match(start, end));
            draw_once(&mut app);
        } else {
            browse_to(&mut app, source);
        }
        let before = offset(&app, source);
        assert!(offset(&app, old_source) < -100.0);
        deliver_image(&mut app, image, loaded);
        assert_offset(&app, source, before);
        assert!(offset(&app, old_source) < -100.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
