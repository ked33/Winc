//! 跨标签预览缓存：复用完整或部分完成的排版，失效时保留正确性，不保留后台工作。

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::app::preview::markdown::{ImageSlot, laid};
use crate::keymap::Action;

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|i| format!("第 {i:03} 段：缓存中的中文与 English 正文。\n\n"))
        .collect()
}

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn finish(app: &mut App) {
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..8 {
        draw_once(app);
        if app
            .preview
            .markdown
            .layout
            .as_ref()
            .is_some_and(|layout| !layout.pending() && !layout.incomplete())
        {
            return;
        }
    }
    panic!("恢复正常预算后预览仍未完成");
}

fn open(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("FIRST.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.markdown_minimap = Some(true);
    app.config.minimap_mode = Some(winc_config::MinimapMode::Fit);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    finish(&mut app);
    (app, dir)
}

fn switch_to(app: &mut App, id: DocumentId) {
    app.activate_tab(app.editor.index_of(id).unwrap());
    app.advance_markdown();
}

fn second_tab(app: &mut App, dir: &Path) -> DocumentId {
    let path = dir.join("SECOND.md");
    std::fs::write(&path, "# Second\n\n另一个标签的正文。\n").unwrap();
    app.open_path(&path);
    paint(app);
    app.set_preview_mode(PreviewMode::Preview);
    finish(app);
    app.editor.active().unwrap().id
}

fn layout(app: &App) -> &laid::Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn fingerprint(app: &App) -> (Vec<u32>, Vec<usize>, u32, String) {
    let layout = layout(app);
    (
        layout.tops.iter().map(|value| value.to_bits()).collect(),
        layout.starts.clone(),
        layout.height.to_bits(),
        layout.text(0, layout.chars()),
    )
}

#[test]
fn returning_to_a_long_document_reuses_its_trimmed_layout_and_minimap() {
    let (mut app, dir) = open("md-cache-roundtrip", &paragraphs(600));
    assert!(app.config.markdown_keep_preview_cache.is_none());
    let first = app.editor.active().unwrap().id;
    app.scroll_markdown_to(300.0);
    finish(&mut app);
    let scroll = app.preview.markdown.scroll();
    let selection = app.editor.active().unwrap().selection;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let capture_blocks = |app: &App| {
        let laid = layout(app);
        let visible_start = app.preview.markdown.scroll() - laid.pad;
        let visible_end = visible_start + app.preview.markdown.area.h;
        let blocks: Vec<_> = laid
            .blocks
            .iter()
            .zip(&laid.tops)
            .map(|(entry, &top)| {
                let block = &entry.block;
                let visible = top < visible_end && top + block.height > visible_start;
                (Arc::clone(block), visible)
            })
            .collect();
        assert!(blocks.iter().any(|(_, visible)| *visible));
        assert!(
            blocks
                .iter()
                .all(|(block, visible)| !*visible || !block.is_shed())
        );
        assert!(blocks.iter().any(|(block, _)| block.is_shed()));
        blocks
    };
    let assert_blocks = |app: &App, saved: &[(Arc<winc_typeset::LaidBlock>, bool)]| {
        let laid = layout(app);
        assert!(!laid.pending());
        assert_eq!(laid.blocks.len(), saved.len());
        for (i, (entry, (old, visible))) in laid.blocks.iter().zip(saved).enumerate() {
            let now = &entry.block;
            if *visible || old.is_shed() {
                assert!(Arc::ptr_eq(now, old), "第 {i} 块未复用本次离开前的布局");
            } else {
                // 缓存可释放仅因光标、选区而保留的视口外绘制项。
                assert!(
                    Arc::ptr_eq(now, old) || now.is_shed(),
                    "第 {i} 块既未复用本次离开前的布局，也未裁剪"
                );
            }
        }
    };
    let mut blocks = capture_blocks(&app);
    let before = fingerprint(&app);
    let scene = app.preview.markdown.minimap.scene().to_vec();
    let revision = app.preview.markdown.minimap.revision;
    let builds = app.preview.markdown.minimap.fit_work().full_builds;
    assert!(!scene.is_empty());
    let assert_minimap = |app: &App| {
        let now = app.preview.markdown.minimap.scene();
        assert_eq!(now.len(), scene.len(), "缓存恢复应保留全部缩略图标记");
        let different = now.iter().zip(&scene).position(|(now, old)| now != old);
        assert_eq!(different, None, "缩略图标记发生变化的首个位置");
        assert_eq!(app.preview.markdown.minimap.revision, revision);
        assert_eq!(app.preview.markdown.minimap.fit_work().full_builds, builds);
    };
    app.preview.markdown.selection = Some((2, 8));
    let second = second_tab(&mut app, &dir);
    assert!(app.preview.markdown.selection.is_none());
    assert!(app.preview.markdown_cache.contains(first));

    for _ in 0..2 {
        app.preview.markdown.selection = Some((1, 4));
        switch_to(&mut app, first);
        assert!(app.preview.markdown.selection.is_none());
        assert!(!app.preview.markdown_cache.contains(first));
        assert!(Arc::ptr_eq(
            &parsed,
            app.preview.markdown.parsed.as_ref().unwrap()
        ));
        assert_blocks(&app, &blocks);
        draw_once(&mut app);
        assert_eq!(fingerprint(&app), before);
        assert!((app.preview.markdown.scroll() - scroll).abs() < 1.0);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert_minimap(&app);

        // 源码模式的 relayout 也不能在保存缓存前清掉缩略图。
        let source_blocks = capture_blocks(&app);
        app.set_preview_mode(PreviewMode::Source);
        app.advance_markdown();
        assert!(app.preview.markdown_cache.contains(first));
        assert!(app.preview.markdown.parsed.is_none());
        app.set_preview_mode(PreviewMode::Preview);
        app.advance_markdown();
        assert!(!app.preview.markdown_cache.contains(first));
        assert!(Arc::ptr_eq(
            &parsed,
            app.preview.markdown.parsed.as_ref().unwrap()
        ));
        assert_blocks(&app, &source_blocks);
        draw_once(&mut app);
        assert_eq!(fingerprint(&app), before);
        assert_minimap(&app);
        // 后续标签往返仍使用同一基线阅读位置。
        app.scroll_markdown_to(scroll);
        draw_once(&mut app);
        assert_minimap(&app);
        // 模式定位、滚动可能补排已裁剪块；下次恢复应复用这次离开前的结果。
        blocks = capture_blocks(&app);
        app.preview.markdown.selection = Some((2, 8));
        switch_to(&mut app, second);
        finish(&mut app);
        assert!(app.preview.markdown.selection.is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn editing_an_inactive_document_rejects_its_old_parse_and_layout() {
    let text = paragraphs(40);
    let (mut app, dir) = open("md-cache-revision", &text);
    let first = app.editor.active().unwrap().id;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    second_tab(&mut app, &dir);
    assert!(app.preview.markdown_cache.contains(first));
    let added = "# Added while inactive\n\n";
    let doc = app.editor.document_mut(first).unwrap();
    doc.selection = winc_core::Selection::point(0);
    doc.execute(Command::Insert(added.into()), 20, 4);
    switch_to(&mut app, first);
    finish(&mut app);
    assert!(!Arc::ptr_eq(
        &parsed,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    assert_eq!(doc_text(&app), format!("{added}{text}"));
    assert!(fingerprint(&app).3.contains("Added while inactive"));
    assert!(!app.preview.markdown_cache.contains(first));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changing_an_inactive_documents_path_rejects_its_cache_without_a_revision_change() {
    let text = paragraphs(40);
    let (mut app, dir) = open("md-cache-path", &text);
    let first = app.editor.active().unwrap().id;
    let revision = app.editor.active().unwrap().revision;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let block = Arc::clone(&layout(&app).blocks[0].block);
    second_tab(&mut app, &dir);
    assert!(app.preview.markdown_cache.contains(first));

    let renamed = dir.join("RENAMED.md");
    std::fs::write(&renamed, &text).unwrap();
    // 模拟后台另存为、移动的元数据变化：正文和 revision 都未改变。
    app.editor.document_mut(first).unwrap().path = Some(renamed.clone());
    assert_eq!(app.editor.document(first).unwrap().revision, revision);
    switch_to(&mut app, first);
    finish(&mut app);

    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_ref(), Some(&renamed));
    assert_eq!(doc.revision, revision);
    assert_eq!(doc_text(&app), text);
    assert!(!Arc::ptr_eq(
        &parsed,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    assert!(!Arc::ptr_eq(&block, &layout(&app).blocks[0].block));
    assert!(fingerprint(&app).3.contains("第 039 段"));
    assert!(!app.preview.markdown_cache.contains(first));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changed_width_theme_and_size_keep_the_parse_but_rebuild_cached_layout() {
    let (mut app, dir) = open("md-cache-appearance", &paragraphs(40));
    let first = app.editor.active().unwrap().id;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let second = second_tab(&mut app, &dir);
    for change in 0..3 {
        switch_to(&mut app, first);
        finish(&mut app);
        let old_key = layout(&app).key;
        let old_block = Arc::clone(&layout(&app).blocks[0].block);
        switch_to(&mut app, second);
        finish(&mut app);
        match change {
            0 => {
                app.frame.renderer = Some(offscreen(&app, (850.0, SIZE.1), SCALE));
                app.relayout();
            }
            1 => app.set_theme_choice(winc_config::ThemeChoice::Dark),
            _ => {
                let mut config = app.config.clone();
                config.markdown_size = Some(old_key.base + 3.0);
                app.adopt_config(config);
            }
        }
        finish(&mut app);
        switch_to(&mut app, first);
        finish(&mut app);
        assert!(Arc::ptr_eq(
            &parsed,
            app.preview.markdown.parsed.as_ref().unwrap()
        ));
        assert!(!Arc::ptr_eq(&old_block, &layout(&app).blocks[0].block));
        match change {
            0 => assert!(layout(&app).key.width < old_key.width),
            1 => assert_ne!(layout(&app).key.background, old_key.background),
            _ => assert_eq!(layout(&app).key.base, old_key.base + 3.0),
        }
        assert!(fingerprint(&app).3.contains("第 039 段"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_and_closing_documents_release_their_cached_entries() {
    let (mut app, dir) = open("md-cache-lifetime", &paragraphs(20));
    let first = app.editor.active().unwrap().id;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let second = second_tab(&mut app, &dir);
    assert!(app.preview.markdown_cache.contains(first));
    app.settings_toggle(Setting::MarkdownKeepPreviewCache);
    assert_eq!(app.config.markdown_keep_preview_cache, Some(false));
    assert_eq!(app.preview.markdown_cache.len(), 0);
    switch_to(&mut app, first);
    finish(&mut app);
    assert!(!Arc::ptr_eq(
        &parsed,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    switch_to(&mut app, second);
    finish(&mut app);
    assert_eq!(app.preview.markdown_cache.len(), 0);

    app.settings_toggle(Setting::MarkdownKeepPreviewCache);
    assert_eq!(app.config.markdown_keep_preview_cache, Some(true));
    switch_to(&mut app, first);
    finish(&mut app);
    let current = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    switch_to(&mut app, second);
    finish(&mut app);
    assert!(app.preview.markdown_cache.contains(first));
    app.close_documents(&[first]);
    assert!(app.editor.document(first).is_none());
    assert!(!app.preview.markdown_cache.contains(first));
    app.open_path(&dir.join("FIRST.md"));
    app.set_preview_mode(PreviewMode::Preview);
    finish(&mut app);
    assert_ne!(app.editor.active().unwrap().id, first);
    assert!(!Arc::ptr_eq(
        &current,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cached_image_blocks_retry_failures_reload_changed_sizes_and_release_pixels() {
    let source = "before text\n\n![local](changing.png)\n\nafter text\n";
    let (mut app, dir) = open("md-cache-images", source);
    settle(&mut app);
    let first = app.editor.active().unwrap().id;
    let path = dir.join("changing.png");
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    let plain = layout(&app)
        .blocks
        .iter()
        .position(|entry| entry.block.text.contains("after text"))
        .unwrap();
    let kept = Arc::clone(&layout(&app).blocks[plain].block);
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let second = second_tab(&mut app, &dir);

    for height in [60u32, 180] {
        let png = winc_editor::paste::encode_png(
            40,
            height as usize,
            &vec![200; 40 * height as usize * 4],
        )
        .unwrap();
        std::fs::write(&path, png).unwrap();
        switch_to(&mut app, first);
        assert!(app.preview.markdown.images.is_empty());
        assert!(app.preview.markdown.urls.is_empty());
        assert!(Arc::ptr_eq(
            &parsed,
            app.preview.markdown.parsed.as_ref().unwrap()
        ));
        assert_eq!(layout(&app).remaining(), 1, "只失效含图片的顶层块");
        assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[plain].block));
        finish(&mut app);
        settle(&mut app);
        assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[plain].block));
        let Some(ImageSlot::Ready {
            width,
            height: actual_height,
            pixels,
            ..
        }) = app.preview.markdown.images.get(&path)
        else {
            panic!("本地图片未重新加载")
        };
        assert_eq!((*width, *actual_height), (40, height));
        let old_pixels: Vec<_> = pixels.iter().map(Arc::downgrade).collect();
        assert!(!old_pixels.is_empty(), "可见图片已生成显示像素");
        switch_to(&mut app, second);
        finish(&mut app);
        assert!(old_pixels.iter().all(|pixels| pixels.upgrade().is_none()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unfinished_layout_keeps_completed_blocks_and_resumes_its_remaining_work() {
    let dir = sample_folder("md-cache-incomplete");
    let path = dir.join("FIRST.md");
    std::fs::write(&path, paragraphs(600)).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
    draw_once(&mut app);
    assert!(layout(&app).pending() && layout(&app).incomplete());
    let first = app.editor.active().unwrap().id;
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let kept = Arc::clone(&layout(&app).blocks[0].block);
    assert!(layout(&app).resolved(0) && !kept.items.is_empty());
    let before = fingerprint(&app);
    let remaining = layout(&app).remaining();
    second_tab(&mut app, &dir);
    assert!(app.preview.markdown_cache.contains(first));
    switch_to(&mut app, first);
    assert!(Arc::ptr_eq(
        &parsed,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    assert!(layout(&app).pending() && layout(&app).incomplete());
    assert_eq!(layout(&app).remaining(), remaining);
    assert_eq!(fingerprint(&app), before);
    assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
    assert!(app.preview.markdown.catch_up.pending);
    assert!(app.preview.markdown.minimap.scene().is_empty());
    finish(&mut app);
    assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
    assert!(fingerprint(&app).3.contains("第 599 段"));
    let resumed = fingerprint(&app);
    app.preview.markdown.layout = None;
    app.preview.markdown.memo = Default::default();
    finish(&mut app);
    assert_eq!(fingerprint(&app), resumed, "续排结果应与重新排版一致");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn caching_partial_containers_drops_temporary_work_and_drafts_but_keeps_finished_blocks() {
    let list: String = (0..100)
        .map(|i| format!("- Item {i} with unique text\n"))
        .collect();
    let table = format!(
        "<table>{}</table>",
        (0..100)
            .map(|i| format!("<tr><td>Cell {i}</td><td>Unique value {i}</td></tr>"))
            .collect::<String>()
    );
    for (name, container) in [("list", list), ("table", table)] {
        let dir = sample_folder(&format!("md-cache-partial-{name}"));
        let path = dir.join("FIRST.md");
        let text = format!("Finished paragraph.\n\n{container}\n\nTail marker.\n");
        std::fs::write(&path, &text).unwrap();
        let mut app = app_with(&path, false);
        app.config.ui_animations = Some(false);
        app.config.markdown_minimap = Some(true);
        paint(&mut app);
        app.set_preview_mode(PreviewMode::Preview);
        app.wait_for_markdown();
        app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
        for _ in 0..6 {
            draw_once(&mut app);
        }
        let first = app.editor.active().unwrap().id;
        let kept = Arc::clone(&layout(&app).blocks[0].block);
        assert!(layout(&app).resolved(0) && !kept.items.is_empty());
        let container = *layout(&app).work.keys().next().unwrap();
        assert!(layout(&app).unresolved[container]);
        assert!(!layout(&app).work[&container].1.memo_keys().is_empty());
        let draft = Arc::downgrade(&layout(&app).blocks[container].block);
        if name == "list" {
            assert!(!draft.upgrade().unwrap().items.is_empty());
        }
        let remaining = layout(&app).remaining();
        let before = fingerprint(&app);
        let memo_count = app.preview.markdown.memo.len();

        second_tab(&mut app, &dir);
        assert!(draft.upgrade().is_none(), "缓存不持有未完成容器的草稿");
        switch_to(&mut app, first);
        assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
        assert!(layout(&app).work.is_empty(), "不保留临时测量和绘制输出");
        assert_eq!(layout(&app).remaining(), remaining);
        assert_eq!(fingerprint(&app), before);
        assert!(layout(&app).blocks[container].block.items.is_empty());
        assert!(app.preview.markdown.memo.len() < memo_count);
        assert!(app.preview.markdown.minimap.scene().is_empty());
        assert!(app.preview.markdown.catch_up.pending);

        finish(&mut app);
        assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[0].block));
        assert!(fingerprint(&app).3.contains("Tail marker."));
        let resumed = fingerprint(&app);
        app.preview.markdown.layout = None;
        app.preview.markdown.memo = Default::default();
        finish(&mut app);
        assert_eq!(fingerprint(&app), resumed, "{name} 续排应与重新排版一致");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn returning_in_one_pane_does_not_replace_the_other_panes_active_layout() {
    let (mut app, dir) = open("md-cache-panes", &paragraphs(40));
    let first = app.editor.active().unwrap().id;
    app.set_text_width(winc_config::TextWidth::Full);
    app.run_action(Action::SplitRight);
    paint(&mut app);
    let [left, right] = app.panes.rects[..] else {
        panic!("未建立两个窗格")
    };
    let divider = app.panes.dividers[0].line;
    let y = divider.y + 80.0;
    app.on_mouse_move(divider.x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(divider.x - 80.0, y);
    app.on_mouse_up(MouseButton::Left);
    finish(&mut app);
    let (left_block, left_width) = app.with_pane(left.id, |app| {
        finish(app);
        (
            Arc::clone(&layout(app).blocks[0].block),
            layout(app).key.width,
        )
    });
    app.focus_pane(right.id);
    finish(&mut app);
    let right_block = Arc::clone(&layout(&app).blocks[0].block);
    let right_width = layout(&app).key.width;
    assert_ne!(left_width, right_width);
    second_tab(&mut app, &dir);
    app.with_pane(left.id, |app| {
        assert_eq!(app.editor.active().unwrap().id, first);
        assert!(Arc::ptr_eq(&left_block, &layout(app).blocks[0].block));
    });
    switch_to(&mut app, first);
    draw_once(&mut app);
    assert!(Arc::ptr_eq(&right_block, &layout(&app).blocks[0].block));
    assert_eq!(layout(&app).key.width, right_width);
    app.with_pane(left.id, |app| {
        assert!(Arc::ptr_eq(&left_block, &layout(app).blocks[0].block));
        assert_eq!(layout(app).key.width, left_width);
    });
    assert!(!app.preview.markdown_cache.contains(first));
    let _ = std::fs::remove_dir_all(&dir);
}
