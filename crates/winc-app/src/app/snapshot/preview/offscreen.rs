//! 可选停止离屏精排：静止时不推进远处块，导航和需要全文的操作仍可完成。

use std::sync::Arc;

use super::*;
use crate::app::preview::markdown::laid;
use winit::keyboard::{Key, NamedKey};

fn document() -> String {
    let mut text = String::from("# Start\n\n");
    for i in 0..400 {
        text.push_str(&format!(
            "Paragraph {i:03}: {}\n\n",
            "中文与 English 内容需要保留正确换行和字符偏移。".repeat(8)
        ));
    }
    text.push_str("## Distant heading\n\nTail marker is searchable and copyable.\n\n");
    for i in 0..12 {
        text.push_str(&format!("Trailing paragraph {i}.\n\n"));
    }
    text
}

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn layout(app: &App) -> &laid::Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn settle_window(app: &mut App) {
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..16 {
        draw_once(app);
        if !layout(app).pending() && !app.preview.markdown.catch_up.pending {
            return;
        }
    }
    panic!("当前窗口排完后不应继续重绘离屏待办");
}

fn finish_document(app: &mut App) {
    settle_window(app);
    assert!(!layout(app).incomplete(), "全文操作应完成所有文字的排版");
}

fn open(name: &str, stop_offscreen: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("OFFSCREEN.md");
    std::fs::write(&path, document()).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.markdown_stop_offscreen_layout = Some(stop_offscreen);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle_window(&mut app);
    (app, dir)
}

#[test]
fn offscreen_blocks_stay_deferred_until_the_viewport_reaches_them() {
    let (mut app, dir) = open("md-offscreen-idle", true);
    assert!(layout(&app).blocks.len() < laid::SHED_BLOCKS);
    assert!(layout(&app).incomplete());
    assert!(layout(&app).remaining() > 0);
    let remaining = layout(&app).remaining();
    let first = Arc::clone(&layout(&app).blocks[0].block);
    for _ in 0..4 {
        draw_once(&mut app);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert_eq!(layout(&app).remaining(), remaining);
        assert!(Arc::ptr_eq(&first, &layout(&app).blocks[0].block));
    }

    let target = layout(&app).blocks.len() / 2;
    assert!(!layout(&app).resolved(target));
    let y = layout(&app).tops[target] + layout(&app).pad;
    app.scroll_markdown_to(y);
    settle_window(&mut app);
    assert!(layout(&app).resolved(target));
    assert!(!layout(&app).blocks[target].block.items.is_empty());
    assert!(layout(&app).incomplete());
    assert!(layout(&app).remaining() < remaining);
    assert!(!app.preview.markdown.catch_up.pending);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_offscreen_deferral_finishes_the_same_document_layout() {
    let (mut app, dir) = open("md-offscreen-disable", true);
    assert!(layout(&app).incomplete());
    app.config.markdown_stop_offscreen_layout = Some(false);
    finish_document(&mut app);
    let (other, other_dir) = open("md-offscreen-default-layout", false);
    let (now, expected) = (layout(&app), layout(&other));
    assert!(!expected.incomplete());
    assert_eq!(now.chars(), expected.chars());
    assert_eq!(now.text(0, now.chars()), expected.text(0, expected.chars()));
    assert_eq!(now.starts, expected.starts);
    assert_eq!(now.height.to_bits(), expected.height.to_bits());
    assert_eq!(
        now.tops.iter().map(|y| y.to_bits()).collect::<Vec<_>>(),
        expected
            .tops
            .iter()
            .map(|y| y.to_bits())
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other_dir);
}

#[test]
fn selecting_all_requests_the_missing_text_and_copies_the_document_tail() {
    let (mut app, dir) = open("md-offscreen-select-all", true);
    assert!(layout(&app).incomplete());
    app.markdown_select_all();
    assert!(app.markdown_selected_text().is_none());
    finish_document(&mut app);
    let all = laid::full_text(&app).unwrap();
    assert_eq!(
        app.preview.markdown.selection,
        Some((0, layout(&app).chars()))
    );
    assert_eq!(app.markdown_selected_text().as_deref(), Some(all.as_str()));
    assert!(all.contains("Tail marker"));
    assert_eq!(app.config.markdown_stop_offscreen_layout, Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rendered_search_resumes_after_the_deferred_text_is_ready() {
    let (mut app, dir) = open("md-offscreen-find", true);
    assert!(layout(&app).incomplete());
    app.preview.markdown.focused = true;
    app.open_search(false);
    app.bars.find.input.set_text("Tail marker");
    app.bars.search.query = "Tail marker".into();
    app.search_changed();
    assert!(app.preview.markdown.find_doc.is_none());
    finish_document(&mut app);
    assert_eq!(app.bars.search.matches().len(), 1);
    assert_eq!(app.markdown_selected_text().as_deref(), Some("Tail marker"));
    assert!(app.preview.markdown.scroll() > app.preview.markdown.area.h);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_distant_heading_jump_finishes_without_laying_out_the_whole_document() {
    let (mut app, dir) = open("md-offscreen-anchor", true);
    assert!(layout(&app).incomplete());
    app.jump_to_anchor("distant-heading");
    assert!(app.preview.markdown.pending_anchor.is_some());
    settle_window(&mut app);
    assert!(app.preview.markdown.pending_anchor.is_none());
    assert!(layout(&app).incomplete());
    assert!(layout(&app).remaining() > 0);
    let top = laid::anchor_top(&app, "distant-heading").unwrap();
    let expected = top.min(app.preview.markdown.max_scroll());
    assert!((app.preview.markdown.scroll() - expected).abs() < 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn visible_selection_survives_deferred_offsets_and_user_cancellation() {
    for cancel in ["keep", "escape", "source"] {
        let (mut app, dir) = open(&format!("md-offscreen-select-{cancel}"), true);
        let text = document();
        let source = text.find("Paragraph 200:").unwrap();
        let block = layout(&app)
            .ranges
            .iter()
            .position(|range| range.contains(&source))
            .unwrap();
        let scroll = layout(&app).tops[block] + layout(&app).pad;
        app.scroll_markdown_to(scroll);
        settle_window(&mut app);
        assert!(layout(&app).incomplete());
        assert!(layout(&app).unresolved[..block].iter().any(|&v| v));
        let point = |source| {
            let laid = layout(&app);
            let (x, y, h) = laid.caret_point(source).unwrap();
            (
                laid.left + x,
                app.preview.markdown.area.y + y + h / 2.0 - app.preview.markdown.scroll(),
            )
        };
        let from = point(source);
        let to = point(source + "Paragraph".len());
        assert!(app.preview.markdown.area.contains(from.0, from.1));
        app.click_markdown(from.0, from.1);
        let doc = app.editor.active().unwrap();
        assert_eq!(
            doc.text().rope().unwrap().char_to_byte(doc.selection.head),
            source,
            "分栏中点击已显示的字应立即更新源码光标，不等待全文偏移"
        );
        app.drag_markdown(to.0, to.1);
        app.on_mouse_up(MouseButton::Left);
        assert!(app.markdown_selected_text().is_none());
        match cancel {
            "escape" => {
                assert!(app.markdown_key(&Key::Named(NamedKey::Escape), false));
                settle_window(&mut app);
                assert!(app.preview.markdown.selection.is_none());
            }
            "source" => {
                let text = app.layout.text;
                let source_point = (text.x + 20.0, text.y + app.fonts.line_height);
                super::click(&mut app, source_point);
                assert!(!app.markdown_focused());
                finish_document(&mut app);
                assert!(app.preview.markdown.selection.is_none());
            }
            _ => {
                finish_document(&mut app);
                assert_eq!(app.markdown_selected_text().as_deref(), Some("Paragraph"));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn returning_to_a_deferred_tab_reuses_finished_blocks_without_background_work() {
    let (mut app, dir) = open("md-offscreen-cache", true);
    let first = app.editor.active().unwrap().id;
    let kept = Arc::clone(&layout(&app).blocks[0].block);
    let remaining = layout(&app).remaining();
    assert!(remaining > 0);
    let second = dir.join("SECOND.md");
    std::fs::write(&second, "# Second\n\nSmall document.\n").unwrap();
    app.open_path(&second);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle_window(&mut app);
    assert!(app.preview.markdown_cache.contains(first));

    app.activate_tab(app.editor.index_of(first).unwrap());
    app.advance_markdown();
    assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
    settle_window(&mut app);
    assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
    assert_eq!(layout(&app).remaining(), remaining);
    assert!(layout(&app).incomplete());
    assert!(!app.preview.markdown.catch_up.pending);
    let _ = std::fs::remove_dir_all(&dir);
}
