//! 首次预览的分帧排版：先显示视口，补齐后保持全文与同步排版一致。

use super::*;
use crate::app::preview::markdown::laid;
use std::time::Duration;
use winit::keyboard::{Key, NamedKey};

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn open(name: &str, text: &str, budget: Option<Duration>) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("PROGRESSIVE.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = budget;
    draw_once(&mut app);
    (app, dir)
}

fn finish(app: &mut App) {
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..8 {
        draw_once(app);
        if !app.preview.markdown.layout.as_ref().unwrap().pending() {
            return;
        }
    }
    panic!("恢复预算后仍未完成排版");
}

fn same_layout(app: &App, expected: &App) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let other = expected.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.incomplete() && !laid.pending());
    assert_eq!(laid.chars(), other.chars());
    assert_eq!(laid.text(0, laid.chars()), other.text(0, other.chars()));
    assert_eq!(laid.tops, other.tops);
    assert_eq!(laid.height, other.height);
    let heights = |layout: &laid::Laid| {
        layout
            .blocks
            .iter()
            .map(|(_, block)| block.height)
            .collect::<Vec<_>>()
    };
    assert_eq!(heights(laid), heights(other));
}

fn paragraphs() -> String {
    let mut text: String = (0..400)
        .map(|i| {
            format!(
                "第 {i} 段：{}

",
                "中文与 English 内容需要换行。".repeat(8)
            )
        })
        .collect();
    text.push_str(
        "## End heading

Tail marker：这里是文末。
",
    );
    text
}

#[test]
fn the_first_preview_defers_distant_blocks_and_finishes_identically() {
    let text = paragraphs();
    let (mut app, dir) = open("md-first-progress", &text, Some(Duration::ZERO));
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.pending() && laid.incomplete());
    assert!(app.preview.markdown.catch_up.pending);
    assert!(laid.unresolved.iter().any(|&waiting| waiting));
    assert!(laid.unresolved.iter().any(|&waiting| !waiting));
    assert!(laid::full_text(&app).is_none());
    let tail = text.rfind("Tail marker").unwrap();
    assert!(
        laid.caret_point(tail).is_none(),
        "未排到文末时不能命中其他文字"
    );

    finish(&mut app);
    let (mut sync, sync_dir) = open("md-first-sync", &text, None);
    finish(&mut sync);
    same_layout(&app, &sync);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.caret_point(tail).is_some());
    assert!(laid::full_text(&app).unwrap().contains("Tail marker"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}

#[test]
fn a_long_toc_and_a_single_table_resume_without_changing_the_result() {
    let toc = format!(
        "[TOC]

{}",
        (0..700)
            .map(|i| format!(
                "## 第 {i} 个标题

"
            ))
            .collect::<String>()
    );
    let table = format!(
        "<table><tr><th>序号</th><th>说明</th></tr>{}</table>
",
        (0..300)
            .map(|i| format!(
                "<tr><td>{i}</td><td>中文和 English 表格内容，保留自动折行和列宽。</td></tr>"
            ))
            .collect::<String>()
    );
    for (name, text) in [("toc", toc), ("table", table)] {
        let (mut app, dir) = open(&format!("md-progress-{name}"), &text, Some(Duration::ZERO));
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.pending() && laid.incomplete(), "{name}");
        assert!(laid.unresolved[0], "长容器的首块需要分帧：{name}");
        finish(&mut app);
        let (mut sync, sync_dir) = open(&format!("md-sync-{name}"), &text, None);
        finish(&mut sync);
        same_layout(&app, &sync);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&sync_dir);
    }
}

#[test]
fn selecting_all_waits_for_the_complete_text_and_search_does_not_cache_a_prefix() {
    let text = paragraphs();
    let (mut app, dir) = open("md-progress-select-all", &text, Some(Duration::ZERO));
    assert!(app.markdown_find_doc().is_none());
    assert!(app.preview.markdown.find_doc.is_none());
    app.markdown_select_all();
    assert!(app.preview.markdown.selection.is_none());
    assert!(app.markdown_selected_text().is_none());
    finish(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(app.preview.markdown.selection, Some((0, laid.chars())));
    assert!(
        app.markdown_selected_text()
            .unwrap()
            .contains("Tail marker")
    );
    assert!(app.markdown_find_doc().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn incomplete_rendered_selection_does_not_store_offsets_and_can_cancel_select_all() {
    let text = paragraphs();
    let (mut app, dir) = open("md-progress-click", &text, Some(Duration::ZERO));
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (x, y) = (
        laid.left + 20.0,
        app.preview.markdown.area.y + laid.pad + 12.0,
    );
    app.click_markdown(x, y);
    app.drag_markdown(x + 30.0, y);
    assert!(app.preview.markdown.selection.is_none());
    assert!(!matches!(app.pointer.drag, Drag::MarkdownText));
    app.markdown_select_all();
    assert!(app.markdown_key(&Key::Named(NamedKey::Escape), false));
    finish(&mut app);
    assert!(app.preview.markdown.selection.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pending_anchor_survives_incomplete_layout_and_reaches_its_heading() {
    let text = paragraphs();
    let (mut app, dir) = open("md-progress-anchor", &text, Some(Duration::ZERO));
    let id = app.editor.active().unwrap().id;
    app.preview.markdown.pending_anchor = Some((id, "end-heading".into()));
    app.scroll_to_pending_anchor();
    assert!(app.preview.markdown.pending_anchor.is_some());
    assert!(app.preview.markdown.scroll() > 0.0);
    finish(&mut app);
    app.scroll_to_pending_anchor();
    assert!(app.preview.markdown.pending_anchor.is_none());
    let top = laid::anchor_top(&app, "end-heading").unwrap();
    let expected = top.min(app.preview.markdown.max_scroll());
    assert!((app.preview.markdown.scroll() - expected).abs() < 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_deferred_internal_footnote_jump_keeps_context_and_external_anchor_semantics() {
    let mut text = paragraphs().replace(
        "第 200 段",
        "引用[^1]。

第 200 段",
    );
    text.push_str(
        "
[^1]: 脚注说明。
",
    );
    let (mut app, dir) = open("md-progress-footnote", &text, Some(Duration::ZERO));
    app.jump_to_anchor("fnref-1");
    assert!(app.preview.markdown.pending_anchor.is_some());
    finish(&mut app);
    assert!(app.preview.markdown.pending_anchor.is_none());
    let top = laid::anchor_top(&app, "fnref-1").unwrap();
    let expected =
        (top - app.preview.markdown.area.h / 3.0).clamp(0.0, app.preview.markdown.max_scroll());
    assert!((app.preview.markdown.scroll() - expected).abs() < 1.0);

    // 外部文件请求继续按原语义把锚点放到顶边。离屏测试不验证依赖窗口时钟的高亮。
    let id = app.editor.active().unwrap().id;
    app.preview.markdown.pending_anchor = Some((id, "fnref-1".into()));
    app.scroll_to_pending_anchor();
    assert_eq!(
        app.preview.markdown.scroll(),
        top.min(app.preview.markdown.max_scroll())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn long_toc(marker: &str) -> String {
    format!(
        "{marker}\n\n{}",
        (0..180)
            .map(|i| format!("## 标题 {i}：{}\n\n", "用于检验折行和排版宽度。".repeat(6)))
            .collect::<String>()
    )
}

#[test]
fn choosing_preview_at_a_toc_marker_does_not_lay_out_a_discarded_directory() {
    for (name, marker) in [("single", "[TOC]"), ("double", "[[TOC]]")] {
        let text = long_toc(marker);
        let dir = sample_folder(&format!("md-chosen-toc-{name}"));
        let path = dir.join("CHOSEN.md");
        std::fs::write(&path, &text).unwrap();
        let mut app = app_with(&path, false);
        paint(&mut app);
        app.select(0, 0);
        // 与用户点击三段切换相同，按源码光标定位并立即显示当前叶段的源码。
        app.choose_preview_mode(PreviewMode::Preview);
        app.wait_for_markdown();
        app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
        draw_once(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.pending());
        assert_eq!(laid.live.as_ref().map(|key| key.0), Some(0));
        let marker_block = &laid.blocks[0].1;
        assert!(marker_block.text.contains(marker));
        assert!(!marker_block.text.contains("标题 179"));
        assert!(
            marker_block.memo.len() < 32,
            "源码占位不能保留先排完又丢弃的整份目录缓存"
        );
        assert!(!laid.work.contains_key(&0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn changing_width_discards_the_unfinished_container_layout() {
    let text = long_toc("[TOC]");
    let (mut app, dir) = open("md-progress-width", &text, Some(Duration::ZERO));
    for _ in 0..3 {
        draw_once(&mut app);
    }
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.work.contains_key(&0));
    let width = laid.key.width;
    app.toggle_sidebar();
    draw_once(&mut app);
    assert_ne!(
        app.preview.markdown.layout.as_ref().unwrap().key.width,
        width
    );
    finish(&mut app);

    let (mut sync, sync_dir) = open("md-progress-width-sync", &text, None);
    sync.toggle_sidebar();
    finish(&mut sync);
    same_layout(&app, &sync);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}

#[test]
fn editing_during_a_staged_toc_does_not_reuse_the_old_contents() {
    let text = long_toc("[TOC]");
    let (mut app, dir) = open("md-progress-edit", &text, Some(Duration::ZERO));
    for _ in 0..3 {
        draw_once(&mut app);
    }
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .work
            .contains_key(&0)
    );
    let inserted = "## 新增标题\n\n";
    app.select(7, 7);
    app.run(winc_editor::Command::Insert(inserted.into()));
    app.wait_for_markdown();
    draw_once(&mut app);
    finish(&mut app);

    let mut changed = text;
    changed.insert_str(7, inserted);
    let (mut sync, sync_dir) = open("md-progress-edit-sync", &changed, None);
    finish(&mut sync);
    same_layout(&app, &sync);
    let all = laid::full_text(&app).unwrap();
    assert_eq!(all.matches("新增标题").count(), 2, "正文和目录各出现一次");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}

#[test]
fn leaving_preview_cancels_unfinished_work_and_queued_select_all() {
    let text = long_toc("[TOC]");
    let (mut app, dir) = open("md-progress-leave", &text, Some(Duration::ZERO));
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .work
            .contains_key(&0)
    );
    app.markdown_select_all();
    app.jump_to_anchor("missing-anchor");
    app.choose_preview_mode(PreviewMode::Source);
    draw_once(&mut app);
    assert!(app.preview.markdown.layout.is_none());
    assert!(app.preview.markdown.parsed.is_none());
    assert!(app.preview.markdown.pending_anchor.is_none());

    app.choose_preview_mode(PreviewMode::Split);
    app.wait_for_markdown();
    draw_once(&mut app);
    finish(&mut app);
    assert!(app.preview.markdown.selection.is_none());
    let (mut sync, sync_dir) = open("md-progress-leave-sync", &text, None);
    finish(&mut sync);
    same_layout(&app, &sync);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}
