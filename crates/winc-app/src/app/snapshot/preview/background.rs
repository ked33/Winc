//! Markdown 原位清底与渲染器预填跳过的整帧像素对照。

use super::*;
use crate::app::animation::{Clock, DIALOG_OUT};
use crate::keymap::Action;
use crate::theme::colors::ColorKey;

fn document(name: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("BACKGROUND.md");
    let text: String = (0..60)
        .map(|i| format!("Paragraph {i}: **bold** and ordinary preview text.\n\n"))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = blank_app(false);
    app.config.ui_animations = Some(false);
    app.config.smooth_caret_enabled = Some(false);
    app.window.focused = false;
    app.blink.visible = false;
    app.pointer.mouse = (-100.0, -100.0);
    app.pointer.hover = Hover::None;
    app.open_path(&dir);
    app.open_path(&path);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    app.preview.markdown.catch_up.budget = None;
    settle(&mut app);
    assert!(!app.preview.markdown.layout.as_ref().unwrap().pending());
    (app, dir)
}

/// 先写入与页面明显不同的旧像素，防止刚好复用正确底色掩盖未覆盖的区域。
fn poison(renderer: &mut Renderer) {
    renderer.base_next_frame(&[]);
    assert!(renderer.draw(|frame| frame.rect(frame.bounds(), Color::hex(0xff00ff))));
}

/// 两次都走完整 `view::draw`；基线使用原有预填声明，优化走真实 `App::declare_base`。
fn same_frame(app: &mut App, skip: bool) {
    app.vim_sync();
    app.relayout();
    let mut renderer = app.frame.renderer.take().unwrap();
    poison(&mut renderer);
    renderer.base_next_frame(&view::base(app));
    assert!(renderer.draw(|frame| {
        assert_eq!(frame.base_prefill_skipped_pixels(), 0);
        view::draw(app, frame);
    }));
    let expected = renderer.snapshot().unwrap().pixels.clone();

    poison(&mut renderer);
    app.declare_base(&mut renderer);
    assert!(renderer.draw(|frame| {
        assert_eq!(frame.base_prefill_skipped_pixels() > 0, skip);
        view::draw(app, frame);
    }));
    let actual = &renderer.snapshot().unwrap().pixels;
    assert_eq!(actual.len(), expected.len());
    let mismatch = actual
        .iter()
        .zip(&expected)
        .enumerate()
        .find(|(_, (actual, expected))| actual != expected)
        .map(|(at, (&actual, &expected))| (at, actual, expected));
    assert_eq!(mismatch, None, "优化前后的整帧像素不同");
    app.frame.renderer = Some(renderer);
}

#[test]
fn opaque_markdown_backgrounds_match_full_prefill_before_and_after_scrolling() {
    let (mut app, dir) = document("md-background-cover");
    assert_eq!(app.palette.markdown_bg(), app.palette.editor_bg);
    same_frame(&mut app, true);
    app.scroll_markdown_to(320.0);
    settle(&mut app);
    assert!(app.preview.markdown.scroll() > 0.0);
    same_frame(&mut app, true);

    // Markdown 背景无需等于编辑区底色：原位置的不透明填色仍须执行。
    ColorKey::MarkdownBg.set(Arc::make_mut(&mut app.palette), Color::hex(0x102938));
    assert_ne!(app.palette.markdown_bg(), app.palette.editor_bg);
    settle(&mut app);
    same_frame(&mut app, true);
    app.scroll_markdown_to(640.0);
    settle(&mut app);
    assert!(app.preview.markdown.scroll() > 320.0);
    same_frame(&mut app, true);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn missing_parse_still_covers_the_skipped_background_before_returning() {
    let (mut app, dir) = document("md-background-no-parse");
    // 只读文档不会在绘制入口同步重解析，模拟后台结果尚未交付的空白帧。
    app.editor.active_mut().unwrap().set_locked(true);
    let parsed = app.preview.markdown.parsed.take().unwrap();
    same_frame(&mut app, true);
    assert!(app.preview.markdown.parsed.is_none());
    let area = app.layout.markdown_content();
    assert!(near(
        pixel(&app, (area.x + area.w / 2.0, area.y + area.h / 2.0)),
        app.palette.markdown_bg(),
    ));
    app.preview.markdown.parsed = Some(parsed);
    settle(&mut app);
    same_frame(&mut app, true);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn source_split_transparency_and_multiple_panes_keep_full_prefill() {
    let (mut app, dir) = document("md-background-fallbacks");
    for mode in [PreviewMode::Source, PreviewMode::Split] {
        app.set_preview_mode(mode);
        settle(&mut app);
        same_frame(&mut app, false);
    }
    app.set_preview_mode(PreviewMode::Preview);
    ColorKey::MarkdownBg.set(
        Arc::make_mut(&mut app.palette),
        Color::hex(0x123456).alpha(0.5),
    );
    settle(&mut app);
    same_frame(&mut app, false);

    ColorKey::MarkdownBg.set(Arc::make_mut(&mut app.palette), Color::hex(0x123456));
    app.run_action(Action::SplitRight);
    settle(&mut app);
    assert!(app.editor.panes.is_split());
    assert!(app.panes.card.is_some());
    same_frame(&mut app, false);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_and_their_closing_snapshot_keep_full_prefill() {
    let (mut app, dir) = document("md-background-settings");
    app.open_settings();
    paint(&mut app);
    assert!(app.settings.open);
    same_frame(&mut app, false);

    app.close_settings();
    app.settings.motion = Some((false, Clock::frozen(DIALOG_OUT / 2, DIALOG_OUT)));
    app.settings.cache = None;
    assert!(!app.settings.open);
    same_frame(&mut app, false);
    assert!(app.settings.cache.is_some());
    let _ = std::fs::remove_dir_all(dir);
}
