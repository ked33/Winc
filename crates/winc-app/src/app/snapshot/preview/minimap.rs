//! 预览结构缩略图的真实交互、可编辑性、布局边界和长文缓存回归。

use std::time::Duration;

use winc_config::{MinimapMode, SmoothCaret};

use super::*;
use crate::app::preview::markdown::minimap::{Kind, MARKS_MAX};

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|i| format!("Paragraph {i}: readable text for preview navigation.\n\n"))
        .collect()
}

fn enable(app: &mut App) {
    app.config.minimap_mode = Some(MinimapMode::Fixed);
    app.settings_toggle(Setting::MarkdownMinimap);
    settle(app);
    assert!(app.layout.markdown_minimap.w > 0.0);
    assert!(app.markdown_minimap_view().is_some());
}

fn resize(app: &mut App, width: f32) {
    app.frame.renderer =
        Some(Renderer::offscreen(width, SIZE.1, SCALE, app.palette.frame_bg, None, None).unwrap());
    app.relayout();
    app.clamp_scroll();
    settle(app);
}

#[test]
fn clicking_and_dragging_the_preview_minimap_scrolls_without_changing_the_document() {
    let text = paragraphs(180);
    let (mut app, dir) = live_doc("md-minimap-navigation", &text);
    enable(&mut app);
    app.select(2, 8);
    let selection = app.editor.active().unwrap().selection;
    let map = app.layout.markdown_minimap;
    let x = map.x + map.w / 2.0;
    let max = app.preview.markdown.max_scroll();
    assert!(max > app.preview.markdown.area.h);

    // 单击滑块外的中部，视口移到指针下；静止的移动事件或松开不会再次跳动。
    let mapping = app.markdown_minimap_mapping().unwrap();
    let occupied = (app.preview.markdown.height * mapping.scale).min(map.h);
    let y = map.y + occupied / 2.0;
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.hover, Hover::MarkdownMinimap);
    app.on_mouse_down(MouseButton::Left);
    let middle = app.preview.markdown.scroll();
    assert!((middle - max / 2.0).abs() < 1.0);
    let slider = app.markdown_minimap_view().unwrap();
    assert!((slider.y + slider.h / 2.0 - y).abs() < 0.1);
    app.on_mouse_move(x, y);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    assert_eq!(app.preview.markdown.scroll(), middle);
    assert!(app.live_caret_shown());

    super::click(&mut app, (x, map.bottom() - 1.0));
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    paint(&mut app);
    let slider = app.markdown_minimap_view().unwrap();
    let grabbed = slider.y + slider.h / 3.0;
    app.on_mouse_move(x, grabbed);
    app.on_mouse_down(MouseButton::Left);
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    app.on_mouse_move(x, map.y + occupied / 2.0);
    assert!(app.preview.markdown.scroll() > 0.0 && app.preview.markdown.scroll() < max);
    app.on_mouse_move(x, map.y - 20.0);
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    app.on_mouse_move(x, map.bottom() + 20.0);
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    app.on_mouse_up(MouseButton::Left);
    super::click(&mut app, (x, map.y + 1.0));
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    assert_eq!(app.editor.active().unwrap().selection, selection);
    assert_eq!(doc_text(&app), text);

    // 手动滚动只消费旧的跟随请求；之后真实移动光标或输入仍应把编辑位置滚入视口。
    super::click(&mut app, (x, map.bottom() - 1.0));
    paint(&mut app);
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    app.run(winc_editor::Command::MoveLeft {
        word: false,
        extend: false,
    });
    paint(&mut app);
    assert!(app.preview.markdown.scroll() < app.preview.markdown.area.h);
    assert_eq!(app.editor.active().unwrap().selection.head, 2);
    super::click(&mut app, (x, map.bottom() - 1.0));
    paint(&mut app);
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    app.run(winc_editor::Command::Insert("x".into()));
    paint(&mut app);
    assert!(app.preview.markdown.scroll() < app.preview.markdown.area.h);
    let mut edited = text;
    edited.insert(2, 'x');
    assert_eq!(doc_text(&app), edited);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_minimap_resizes_and_stays_independent_of_the_source_minimap() {
    let (mut app, dir) = live_doc("md-minimap-layout", &paragraphs(40));
    let full = app.layout.markdown_content();
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    enable(&mut app);
    let map = app.layout.markdown_minimap;
    let content = app.layout.markdown_content();
    assert!(content.w < full.w);
    assert!(content.right() <= map.x);
    assert!(map.right() <= app.layout.editor.right());

    // 窄窗口自动隐藏但保留偏好，重新放宽后无需再次打开。
    resize(&mut app, 600.0);
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    assert_eq!(app.config.markdown_minimap, Some(true));
    assert!(app.markdown_minimap_view().is_none());
    resize(&mut app, SIZE.0);
    assert!(app.layout.markdown_minimap.w > 0.0);
    app.settings_toggle(Setting::MarkdownMinimap);
    settle(&mut app);
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    assert_eq!(app.layout.markdown_content(), full);

    // 分栏中左侧可单独打开源码缩略图，右侧不挤入第二张结构缩略图。
    app.settings_toggle(Setting::MarkdownMinimap);
    app.settings_toggle(Setting::Minimap);
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    assert!(app.layout.minimap.w > 0.0);
    assert_eq!(app.config.markdown_minimap, Some(true));
    app.set_preview_mode(PreviewMode::Source);
    settle(&mut app);
    assert_eq!(app.layout.markdown_minimap.w, 0.0);
    assert!(app.layout.minimap.w > 0.0);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert!(app.layout.markdown_minimap.w > 0.0);
    assert_eq!(app.layout.minimap.w, 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn toggling_a_wide_preview_rebuilds_the_minimap_without_changing_text_width() {
    let (mut app, dir) = live_doc("md-minimap-cold-toggle", &paragraphs(60));
    app.config.markdown_text_width = Some(winc_config::TextWidth::Standard);
    resize(&mut app, 1800.0);
    let width = app.preview.markdown.layout.as_ref().unwrap().key.width;
    let area = app.layout.markdown_content();
    assert!(app.preview.markdown.minimap.scene().is_empty());
    for _ in 0..2 {
        enable(&mut app);
        assert_eq!(
            app.preview.markdown.layout.as_ref().unwrap().key.width,
            width
        );
        assert!(!app.preview.markdown.minimap.scene().is_empty());
        assert!(app.layout.markdown_content().w < area.w);
        let map = app.layout.markdown_minimap;
        let slider = app.markdown_minimap_view().unwrap();
        let x = map.x + map.w / 2.0;
        app.on_mouse_move(x, slider.y + 1.0);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_move(x, map.bottom() + 20.0);
        app.on_mouse_up(MouseButton::Left);
        assert!((app.preview.markdown.scroll() - app.preview.markdown.max_scroll()).abs() < 0.1);
        app.settings_toggle(Setting::MarkdownMinimap);
        settle(&mut app);
        assert_eq!(app.layout.markdown_content(), area);
        assert!(app.preview.markdown.minimap.scene().is_empty());
        assert_eq!(
            app.preview.markdown.layout.as_ref().unwrap().key.width,
            width
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_minimap_tracks_structures_and_heading_folds() {
    let dir = sample_folder("md-minimap-structures");
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    let text = "# Structures\n\n正文内容\n\n```rust\nfn main() {}\n```\n\n| Key | Value |\n|---|---|\n| A | B |\n\n![logo](logo.svg)\n\n# After\n\n保留的正文\n";
    let path = dir.join("STRUCTURES.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    enable(&mut app);
    let has = |app: &App, kind| {
        app.preview
            .markdown
            .minimap
            .scene()
            .iter()
            .any(|m| m.kind == kind)
    };
    for kind in [Kind::Text, Kind::Code, Kind::Table, Kind::Image] {
        assert!(has(&app, kind), "{kind:?}");
    }
    let full = app.preview.markdown.height;
    let revision = app.preview.markdown.minimap.revision;
    app.toggle_heading_fold("structures");
    settle(&mut app);
    assert!(app.preview.markdown.height < full);
    assert!(app.preview.markdown.minimap.revision > revision);
    assert!(has(&app, Kind::Text));
    for kind in [Kind::Code, Kind::Table, Kind::Image] {
        assert!(!has(&app, kind), "折叠后不应保留 {kind:?}");
    }
    app.toggle_heading_fold("structures");
    settle(&mut app);
    assert_eq!(app.preview.markdown.height, full);
    for kind in [Kind::Text, Kind::Code, Kind::Table, Kind::Image] {
        assert!(has(&app, kind), "展开后应恢复 {kind:?}");
    }
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn long_preview_minimap_reuses_its_overview_while_nearby_blocks_are_rebuilt() {
    let text = paragraphs(900);
    let (mut app, dir) = live_doc("md-minimap-shed-cache", &text);
    enable(&mut app);
    let shed = |app: &App| {
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .blocks
            .iter()
            .any(|(_, block)| block.is_shed())
    };
    assert!(shed(&app), "样本必须进入长文释放绘制项的路径");
    let minimap = &app.preview.markdown.minimap;
    assert!(!minimap.scene().is_empty() && minimap.scene().len() <= MARKS_MAX);
    let height = app.preview.markdown.layout.as_ref().unwrap().height;
    assert!(
        minimap
            .scene()
            .iter()
            .any(|mark| mark.rect.y > height * 0.9)
    );
    let revision = minimap.revision;
    let scene = minimap.scene().to_vec();
    let max = app.preview.markdown.max_scroll();
    for share in [1.0, 0.5, 0.0, 0.75, 0.0] {
        app.scroll_markdown_to(max * share);
        paint(&mut app);
        assert_eq!(app.preview.markdown.minimap.revision, revision);
        let now = app.preview.markdown.minimap.scene().to_vec();
        assert_eq!(now, scene, "滚动只复用结构场景，不应重扫整篇");
        assert!(shed(&app));
    }
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_remains_editable_with_smooth_caret_when_the_minimap_is_enabled() {
    let (mut app, dir) = live_doc("md-minimap-editing", "alpha\n\nbeta\n");
    enable(&mut app);
    app.config.ui_animations = Some(true);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_caret_enabled = Some(true);
    app.config.smooth_caret_movement = Some(SmoothCaret::Gliding);
    app.focus = Focus::Editor;
    app.window.focused = true;
    app.blink.visible = true;
    app.start_live_editing();
    put_caret(&mut app, "alpha", true);
    let before = app.ime.cursor.unwrap();
    app.run(winc_editor::Command::Insert("xyz".into()));
    paint(&mut app);
    assert_eq!(doc_text(&app), "alphaxyz\n\nbeta\n");
    let target = app.ime.cursor.unwrap();
    assert!(target.x > before.x && (target.y - before.y).abs() < 0.1);
    app.motion
        .caret_motion
        .as_mut()
        .expect("预览光标继续平滑移动")
        .freeze(Duration::ZERO);
    paint(&mut app);
    assert_eq!(app.ime.cursor, Some(target));
    assert!(app.animating());
    assert!(near(
        pixel(&app, (before.x.round(), before.y + before.h / 2.0)),
        app.palette.caret
    ));
    assert!(app.layout.markdown_minimap.w > 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cold_long_minimap_keeps_shed_blocks_and_covers_the_document_tail() {
    let (mut app, dir) = live_doc("md-minimap-cold-long", &paragraphs(900));
    app.config.markdown_text_width = Some(winc_config::TextWidth::Standard);
    resize(&mut app, 1800.0);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let width = laid.key.width;
    let last = laid
        .blocks
        .iter()
        .rposition(|(_, block)| block.is_shed())
        .unwrap();
    let kept = std::sync::Arc::clone(&laid.blocks[last].1);
    enable(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(laid.key.width, width);
    assert!(
        std::sync::Arc::ptr_eq(&kept, &laid.blocks[last].1),
        "冷启概览不应强制恢复整篇排版项"
    );
    let map = &app.preview.markdown.minimap;
    assert!(map.scene().len() <= MARKS_MAX);
    assert!(
        map.scene()
            .iter()
            .any(|mark| mark.rect.y > laid.height * 0.95)
    );
    assert!(
        map.scene()
            .iter()
            .all(|mark| mark.rect.h < laid.key.base * 2.0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn minimap_scroll_moves_its_window_without_rescaling_the_content() {
    let (mut app, dir) = live_doc("md-minimap-fixed-scale", &paragraphs(900));
    enable(&mut app);
    let before = app.markdown_minimap_mapping().unwrap();
    let revision = app.preview.markdown.minimap.revision;
    assert_eq!(before.first, 0.0);
    let max = app.preview.markdown.max_scroll();
    app.scroll_markdown_to(max);
    paint(&mut app);
    let after = app.markdown_minimap_mapping().unwrap();
    assert_eq!(before.scale, after.scale);
    assert_eq!(before.slider.h, after.slider.h);
    assert!(after.first > 0.0);
    assert!((after.slider.bottom() - app.layout.markdown_minimap.bottom()).abs() < 0.1);
    assert_eq!(app.preview.markdown.minimap.revision, revision);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let visible = app
        .preview
        .markdown
        .minimap
        .visible(
            after.first - laid.pad,
            after.first - laid.pad + after.visible,
        )
        .count();
    assert!(visible > 0 && visible < app.preview.markdown.minimap.scene().len());
    let _ = std::fs::remove_dir_all(&dir);
}

fn draw_minimap_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn pending_image_preview(
    name: &str,
    text: &str,
    budget: Option<Duration>,
) -> (App, PathBuf, PathBuf) {
    use crate::app::preview::markdown::ImageSlot;

    let dir = sample_folder(name);
    let path = dir.join("MINIMAP.md");
    let image = dir.join("pending.svg");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.config.markdown_minimap = Some(true);
    app.config.minimap_mode = Some(MinimapMode::Fit);
    app.set_preview_mode(PreviewMode::Preview);
    app.wait_for_markdown();
    // 结果由测试注入；首次绘制前占住槽位，不读取本地图片或发起网络请求。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Loading);
    app.preview.markdown.catch_up.budget = budget;
    draw_minimap_once(&mut app);
    assert!(app.layout.markdown_minimap.w > 0.0);
    (app, dir, image)
}

fn ready_minimap_image(height: u32) -> crate::app::preview::markdown::ImageSlot {
    crate::app::preview::markdown::ImageSlot::Ready {
        width: 64,
        height,
        density: 1,
        picture: None,
        pixels: Vec::new(),
        drawing: vec![(1, 1)],
    }
}

fn mark_bits(mark: &crate::app::preview::markdown::minimap::Mark) -> ([u32; 8], u8, bool) {
    let rect = mark.rect;
    let color = mark.color;
    (
        [
            rect.x, rect.y, rect.w, rect.h, color.r, color.g, color.b, color.a,
        ]
        .map(f32::to_bits),
        mark.kind as u8,
        mark.outline,
    )
}

fn assert_minimap_matches_full(app: &mut App) {
    use crate::app::preview::markdown::minimap::Minimap;

    let area = app.layout.markdown_minimap;
    let mapping = app.markdown_minimap_mapping().unwrap();
    let mut renderer = app.frame.renderer.take().unwrap();
    assert!(renderer.draw(|frame| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        let mut full = Minimap::default();
        // 沿用完整构建和排序路径作对照，不复用增量接口或其槽位索引。
        full.begin(laid.key, laid.blocks.len());
        for (i, (hash, block)) in laid.blocks.iter().enumerate() {
            if laid.resolved(i) {
                full.add(
                    i,
                    *hash,
                    laid.tops[i],
                    block,
                    Kind::of(&parsed.blocks[i]),
                    frame,
                );
            }
        }
        full.finish();
        let current = &app.preview.markdown.minimap;
        let mut actual: Vec<_> = current.scene().iter().map(mark_bits).collect();
        let mut expected: Vec<_> = full.scene().iter().map(mark_bits).collect();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected, "增量概览不能遗漏、重复或移动未变化的轮廓");
        if mapping.fit {
            let actual = current.fit_image(area, &mapping, laid.pad, frame.scale());
            let expected = full.fit_image(area, &mapping, laid.pad, frame.scale());
            assert_eq!(
                (actual.width, actual.height),
                (expected.width, expected.height)
            );
            assert_eq!(
                actual.rgba, expected.rgba,
                "不同轮廓存储顺序不能改变聚合像素"
            );
        } else {
            let first = mapping.first - laid.pad;
            let mut actual: Vec<_> = current
                .visible(first, first + mapping.visible)
                .map(mark_bits)
                .collect();
            let mut expected: Vec<_> = full
                .visible(first, first + mapping.visible)
                .map(mark_bits)
                .collect();
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected, "切换固定模式后必须建立完整的可见范围索引");
        }
    }));
    app.frame.renderer = Some(renderer);
}

fn update_deferred_minimap(
    app: &mut App,
    minimap: &mut crate::app::preview::markdown::minimap::Minimap,
    completed: &[usize],
) {
    let mut renderer = app.frame.renderer.take().unwrap();
    assert!(renderer.draw(|frame| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        assert!(!minimap.update(laid, parsed, completed, None, frame, true));
    }));
    app.frame.renderer = Some(renderer);
}

fn enable_fit(app: &mut App) {
    app.config.minimap_mode = None;
    app.settings_toggle(Setting::MarkdownMinimap);
    settle(app);
    assert!(app.markdown_minimap_mapping().unwrap().fit);
}

#[test]
fn fit_minimap_updates_repeated_same_height_images_and_preserves_identical_pixels() {
    use crate::app::preview::markdown::ImageSlot;
    use crate::app::preview::markdown::minimap::Minimap;

    let indices = [2, 30, 58];
    let text: String = (0..64)
        .map(|i| {
            if indices.contains(&i) {
                "Before ![small image](pending.svg) after.\n\n".to_owned()
            } else {
                format!("Paragraph {i}: {}\n\n", "正文 English words。".repeat(6))
            }
        })
        .collect();
    let (mut app, dir, image) = pending_image_preview("md-minimap-incremental-images", &text, None);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(laid.blocks[indices[0]].0, laid.blocks[indices[1]].0);
    assert_eq!(laid.blocks[indices[1]].0, laid.blocks[indices[2]].0);
    let height = laid.height.to_bits();
    let scroll = laid.tops[indices[1]] + laid.pad;
    app.scroll_markdown_to(scroll);
    draw_minimap_once(&mut app);
    assert_minimap_matches_full(&mut app);
    let initial_work = app.preview.markdown.minimap.fit_work();
    let area = app.layout.markdown_minimap;
    let mapping = app.markdown_minimap_mapping().unwrap();
    let mut deferred = Minimap::default();
    let mut renderer = app.frame.renderer.take().unwrap();
    assert!(renderer.draw(|frame| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        deferred.ensure(laid, parsed, frame, true);
        drop(deferred.fit_image(area, &mapping, laid.pad, frame.scale()));
    }));
    app.frame.renderer = Some(renderer);
    let deferred_work = deferred.fit_work();

    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_minimap_image(1));
    app.preview.markdown.loaded.push(image.clone());
    app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
    draw_minimap_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.pending(), "先提交中间可见的图片，其余槽位等待下一帧");
    assert_eq!(laid.height.to_bits(), height);
    let image_width = |i: usize| {
        laid.blocks[i]
            .1
            .items
            .iter()
            .find_map(|item| match item {
                winc_typeset::Item::Image { rect, .. } => Some(rect.w),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(image_width(indices[1]), 64.0);
    assert_eq!(image_width(indices[0]), 0.0);
    assert_eq!(image_width(indices[2]), 0.0);
    let ready_work = app.preview.markdown.minimap.fit_work();
    assert_eq!(ready_work.full_builds, initial_work.full_builds);
    assert_eq!(ready_work.partial_builds, initial_work.partial_builds + 1);
    assert!(ready_work.rows > 0 && ready_work.rows < (area.h * SCALE).ceil() as usize);
    update_deferred_minimap(&mut app, &mut deferred, &[indices[1]]);
    assert_minimap_matches_full(&mut app);
    app.preview.markdown.catch_up.budget = None;
    draw_minimap_once(&mut app);
    assert!(!app.preview.markdown.layout.as_ref().unwrap().pending());
    update_deferred_minimap(&mut app, &mut deferred, &[indices[0], indices[2]]);
    // 两批场景更新之间不读取 deferred 位图，所有旧、新行都必须合并到下一次 prepare。
    assert_eq!(
        deferred.fit_work().partial_builds,
        deferred_work.partial_builds
    );
    let mut renderer = app.frame.renderer.take().unwrap();
    assert!(renderer.draw(|frame| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let actual = deferred.fit_image(area, &mapping, laid.pad, frame.scale());
        let expected =
            app.preview
                .markdown
                .minimap
                .fit_image(area, &mapping, laid.pad, frame.scale());
        assert_eq!(actual.rgba, expected.rgba);
        let work = deferred.fit_work();
        assert_eq!(work.full_builds, deferred_work.full_builds);
        assert_eq!(work.partial_builds, deferred_work.partial_builds + 1);
        assert!(work.rows > 0 && work.rows < actual.height as usize);
    }));
    app.frame.renderer = Some(renderer);
    assert_minimap_matches_full(&mut app);

    // 重复收到同尺寸同内容的结果仍会重排图片块，但不能令场景或整图缓存失效。
    let revision = app.preview.markdown.minimap.revision;
    let builds = app.preview.markdown.minimap.fit_revision();
    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_minimap_image(1));
    app.preview.markdown.loaded.push(image.clone());
    draw_minimap_once(&mut app);
    assert_eq!(app.preview.markdown.minimap.revision, revision);
    assert_eq!(app.preview.markdown.minimap.fit_revision(), builds);
    assert_eq!(app.preview.markdown.minimap.fit_work().rows, 0);
    assert_minimap_matches_full(&mut app);

    let before_failed = app.preview.markdown.minimap.fit_work();
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_minimap_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(laid.height.to_bits(), height);
    assert!(
        indices
            .iter()
            .all(|&i| laid.blocks[i].1.text.contains("small image"))
    );
    let failed_work = app.preview.markdown.minimap.fit_work();
    assert_eq!(failed_work.full_builds, before_failed.full_builds);
    assert_eq!(failed_work.partial_builds, before_failed.partial_builds + 1);
    assert!(failed_work.rows > 0 && failed_work.rows < (area.h * SCALE).ceil() as usize);
    assert_minimap_matches_full(&mut app);

    // 模式切换不改正文或布局条件；ensure 必须把已有增量场景转换为固定模式查询索引。
    for mode in [MinimapMode::Fixed, MinimapMode::Fit] {
        app.config.minimap_mode = Some(mode);
        draw_minimap_once(&mut app);
        assert_eq!(
            app.markdown_minimap_mapping().unwrap().fit,
            mode == MinimapMode::Fit
        );
        assert_minimap_matches_full(&mut app);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn progressive_fit_minimap_repositions_completed_blocks_when_images_change_height() {
    use crate::app::preview::markdown::ImageSlot;

    let mut text = "Before ![small image](pending.svg) after.\n\n".to_owned();
    text.push_str(&paragraphs(120));
    text.push_str("Before ![small image](pending.svg) after.\n\nTail marker\n");
    let (mut app, dir, image) =
        pending_image_preview("md-minimap-progressive-images", &text, Some(Duration::ZERO));
    for _ in 0..5 {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.pending() && laid.incomplete());
        assert_minimap_matches_full(&mut app);
        draw_minimap_once(&mut app);
    }
    let before = app.preview.markdown.layout.as_ref().unwrap().tops[1];
    let before_growth = app.preview.markdown.minimap.fit_work().full_builds;
    // 悬停时必须立即刷新，独立验证渐进排版期间图片增高的几何回退。
    let hover = app.pointer.hover;
    app.pointer.hover = Hover::MarkdownMinimap;
    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_minimap_image(96));
    app.preview.markdown.loaded.push(image.clone());
    draw_minimap_once(&mut app);
    assert!(app.preview.markdown.layout.as_ref().unwrap().tops[1] > before);
    assert_eq!(
        app.preview.markdown.minimap.fit_work().full_builds,
        before_growth + 1,
        "图片增高改变全文适应比例，必须回退完整位图重建"
    );
    assert_minimap_matches_full(&mut app);

    app.pointer.hover = hover;
    app.preview.markdown.catch_up.budget = None;
    draw_minimap_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.pending() && !laid.incomplete());
    assert!(laid.blocks[0].1.height >= 96.0);
    assert!(!app.preview.markdown.minimap.fit_work().deferred);
    let settled = app.preview.markdown.minimap.fit_revision();
    assert_minimap_matches_full(&mut app);
    assert_eq!(
        app.preview.markdown.minimap.fit_revision(),
        settled,
        "完成帧应已生成最新位图，读取对照结果不能补做刷新"
    );

    let before_shrink = app.preview.markdown.minimap.fit_work().full_builds;
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_minimap_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.pending());
    assert!(laid.blocks[0].1.text.contains("small image"));
    assert_eq!(laid.tops[1].to_bits(), before.to_bits());
    assert_eq!(
        app.preview.markdown.minimap.fit_work().full_builds,
        before_shrink + 1,
        "图片变矮后仍按新几何完整重建，不能沿用旧比例的脏行"
    );
    assert_minimap_matches_full(&mut app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cold_fit_minimap_includes_a_visible_draft_until_its_first_update() {
    use crate::app::preview::markdown::minimap::Minimap;

    let mut text: String = (0..100)
        .map(|i| format!("- Item {i}: visible unfinished list text.\n"))
        .collect();
    text.push_str("\nTail marker\n");
    let (mut app, dir, _) =
        pending_image_preview("md-minimap-cold-draft", &text, Some(Duration::ZERO));
    for _ in 0..3 {
        draw_minimap_once(&mut app);
    }
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.pending() && laid.incomplete());
    assert!(!laid.resolved(0));
    assert!(
        laid.blocks[0]
            .1
            .items
            .iter()
            .any(|item| matches!(item, winc_typeset::Item::Text { text, .. } if !text.is_empty())),
        "样本必须包含未提交列表的可见文字草稿"
    );

    let area = app.layout.markdown_minimap;
    let mapping = app.markdown_minimap_mapping().unwrap();
    let mut renderer = app.frame.renderer.take().unwrap();
    assert!(renderer.draw(|frame| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        let mut with_drafts = Minimap::default();
        let mut resolved = Minimap::default();
        with_drafts.begin(laid.key, laid.blocks.len());
        resolved.begin(laid.key, laid.blocks.len());
        for (i, (hash, block)) in laid.blocks.iter().enumerate() {
            let kind = Kind::of(&parsed.blocks[i]);
            with_drafts.add(i, *hash, laid.tops[i], block, kind, frame);
            if laid.resolved(i) {
                resolved.add(i, *hash, laid.tops[i], block, kind, frame);
            }
        }
        with_drafts.finish();
        resolved.finish();
        assert!(
            with_drafts.scene().len() > resolved.scene().len(),
            "未完成草稿必须实际贡献缩略图轮廓，不能只比较两个空场景"
        );

        let mut cold = Minimap::default();
        cold.ensure(laid, parsed, frame, true);
        let same_scene = |actual: &Minimap, expected: &Minimap| {
            let mut actual: Vec<_> = actual.scene().iter().map(mark_bits).collect();
            let mut expected: Vec<_> = expected.scene().iter().map(mark_bits).collect();
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected);
        };
        same_scene(&cold, &with_drafts);
        {
            let actual = cold.fit_image(area, &mapping, laid.pad, frame.scale());
            let expected = with_drafts.fit_image(area, &mapping, laid.pad, frame.scale());
            assert_eq!(actual.rgba, expected.rgba);
        }
        // 没有新块完成前只切换模式，冷初始化收录的草稿不能提前消失。
        cold.ensure(laid, parsed, frame, false);
        same_scene(&cold, &with_drafts);
        cold.ensure(laid, parsed, frame, true);
        same_scene(&cold, &with_drafts);
        {
            let actual = cold.fit_image(area, &mapping, laid.pad, frame.scale());
            let expected = with_drafts.fit_image(area, &mapping, laid.pad, frame.scale());
            assert_eq!(actual.rgba, expected.rgba);
        }
        // 直接以空完成列表触发接口，隔离验证冷草稿标记强制第一次更新走完整重建。
        assert!(cold.update(laid, parsed, &[], None, frame, true));
        same_scene(&cold, &resolved);
        {
            let actual = cold.fit_image(area, &mapping, laid.pad, frame.scale());
            let expected = resolved.fit_image(area, &mapping, laid.pad, frame.scale());
            assert_eq!(actual.rgba, expected.rgba);
        }
        assert!(!cold.update(laid, parsed, &[], None, frame, true));
    }));
    app.frame.renderer = Some(renderer);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_preview_shows_the_tail_and_reuses_its_image_while_scrolling() {
    let (mut app, dir) = live_doc("md-minimap-fit-cache", &paragraphs(900));
    enable_fit(&mut app);
    let area = app.layout.markdown_minimap;
    let map = app.markdown_minimap_mapping().unwrap();
    assert_eq!(map.first, 0.0);
    assert!(map.scale < map.width_scale);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!((laid.height + laid.pad * 2.0) * map.scale <= area.h + 0.1);
    let last = app.preview.markdown.minimap.scene().last().unwrap();
    let tail_y = ((last.rect.y + laid.pad) * map.scale).clamp(0.0, area.h - 1.0);
    let image = app
        .preview
        .markdown
        .minimap
        .fit_image(area, &map, laid.pad, SCALE);
    let row = (tail_y / area.h * image.height as f32) as usize;
    let stride = image.width as usize * 4;
    assert!(
        image.rgba[row * stride..(row + 1) * stride]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0)
    );
    drop(image);
    let builds = app.preview.markdown.minimap.fit_revision();
    let scene_revision = app.preview.markdown.minimap.revision;
    let max = app.preview.markdown.max_scroll();
    for share in [1.0, 0.5, 0.0, 0.75, 0.0] {
        app.scroll_markdown_to(max * share);
        paint(&mut app);
        let map = app.markdown_minimap_mapping().unwrap();
        assert_eq!(map.first, 0.0);
        assert_eq!(app.preview.markdown.minimap.fit_revision(), builds);
        assert_eq!(app.preview.markdown.minimap.revision, scene_revision);
    }
    app.blink.visible = !app.blink.visible;
    paint(&mut app);
    assert_eq!(app.preview.markdown.minimap.fit_revision(), builds);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_preview_rebuilds_after_edit_resize_and_heading_fold() {
    let text = format!("# Fold\n\n{}# Tail\n\nEnding\n", paragraphs(100));
    let (mut app, dir) = live_doc("md-minimap-fit-invalidation", &text);
    enable_fit(&mut app);
    put_caret(&mut app, "Ending", true);
    settle(&mut app);
    let before_edit = app.preview.markdown.minimap.fit_revision();
    app.run(winc_editor::Command::Insert(" changed".into()));
    settle(&mut app);
    assert!(app.preview.markdown.minimap.fit_revision() > before_edit);

    let before_resize = app.preview.markdown.minimap.fit_revision();
    app.frame.renderer = Some(
        Renderer::offscreen(
            SIZE.0,
            SIZE.1 - 120.0,
            SCALE,
            app.palette.frame_bg,
            None,
            None,
        )
        .unwrap(),
    );
    app.relayout();
    app.clamp_scroll();
    settle(&mut app);
    assert!(app.preview.markdown.minimap.fit_revision() > before_resize);

    let before_fold = app.preview.markdown.minimap.fit_revision();
    app.toggle_heading_fold("fold");
    settle(&mut app);
    assert!(app.preview.markdown.minimap.fit_revision() > before_fold);
    let map = app.markdown_minimap_mapping().unwrap();
    assert_eq!(map.first, 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_preview_small_thumb_reaches_both_document_ends() {
    let (mut app, dir) = live_doc("md-minimap-fit-thumb", &paragraphs(900));
    enable_fit(&mut app);
    let area = app.layout.markdown_minimap;
    let max = app.preview.markdown.max_scroll();
    let slider = app.markdown_minimap_view().unwrap();
    assert!(slider.h >= 12.0 && slider.h < area.h / 10.0);
    let x = area.x + area.w / 2.0;
    app.on_mouse_move(x, slider.y + slider.h / 2.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(x, area.bottom() + 20.0);
    assert!((app.preview.markdown.scroll() - max).abs() < 0.1);
    app.on_mouse_move(x, area.y - 20.0);
    assert_eq!(app.preview.markdown.scroll(), 0.0);
    app.on_mouse_up(MouseButton::Left);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fit_preview_caret_movement_without_content_changes_reuses_the_image() {
    let (mut app, dir) = live_doc(
        "md-minimap-fit-caret",
        "alpha beta gamma\n\nsecond paragraph\n",
    );
    enable_fit(&mut app);
    app.start_live_editing();
    put_caret(&mut app, "alpha", false);
    let revision = app.preview.markdown.minimap.revision;
    let builds = app.preview.markdown.minimap.fit_revision();
    app.run(winc_editor::Command::MoveRight {
        word: false,
        extend: false,
    });
    settle(&mut app);
    assert_eq!(app.editor.active().unwrap().selection.head, 1);
    assert_eq!(app.preview.markdown.minimap.revision, revision);
    assert_eq!(app.preview.markdown.minimap.fit_revision(), builds);
    let _ = std::fs::remove_dir_all(&dir);
}
