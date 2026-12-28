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

fn open_loading_image(name: &str, text: &str) -> (App, PathBuf, PathBuf) {
    open_loading_image_with_budget(name, text, None)
}

fn open_loading_image_with_budget(
    name: &str,
    text: &str,
    budget: Option<Duration>,
) -> (App, PathBuf, PathBuf) {
    use crate::app::preview::markdown::ImageSlot;

    let dir = sample_folder(name);
    let path = dir.join("IMAGE.md");
    let image = dir.join("pending.svg");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    app.wait_for_markdown();
    // 首次绘制前占住请求槽位，后续结果完全由测试控制，不启动图片读取线程。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Loading);
    app.preview.markdown.catch_up.budget = budget;
    draw_once(&mut app);
    (app, dir, image)
}

fn ready_image(height: u32) -> crate::app::preview::markdown::ImageSlot {
    crate::app::preview::markdown::ImageSlot::Ready {
        width: 64,
        height,
        density: 1,
        picture: None,
        pixels: Vec::new(),
        // 占住像素任务槽位，避免布局测试发起真正的后台读取或绘制。
        drawing: vec![(1, 1)],
    }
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
    same_laid(laid, other);
}

fn same_laid(laid: &laid::Laid, other: &laid::Laid) {
    assert!(!laid.incomplete() && !laid.pending());
    assert!(!other.incomplete() && !other.pending());
    assert_eq!(laid.chars(), other.chars());
    assert_eq!(laid.text(0, laid.chars()), other.text(0, other.chars()));
    let bits = |values: &[f32]| {
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&laid.tops), bits(&other.tops));
    assert_eq!(laid.starts, other.starts);
    assert_eq!(laid.height.to_bits(), other.height.to_bits());
    let heights = |layout: &laid::Laid| {
        layout
            .blocks
            .iter()
            .map(|entry| entry.block.height.to_bits())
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
fn a_long_list_and_a_single_table_resume_without_changing_the_result() {
    let list = long_list(700);
    let table = format!(
        "<table><tr><th>序号</th><th>说明</th></tr>{}</table>
",
        (0..300)
            .map(|i| format!(
                "<tr><td>{i}</td><td>中文和 English 表格内容，保留自动折行和列宽。</td></tr>"
            ))
            .collect::<String>()
    );
    for (name, text) in [("list", list), ("table", table)] {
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
    let top = laid::anchor_box(&app, "end-heading").unwrap().0;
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
    let top = laid::anchor_box(&app, "fnref-1").unwrap().0;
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

fn long_list(count: usize) -> String {
    (0..count)
        .map(|i| {
            format!(
                "- Parent {i}: {}\n  - Child {i}: {}\n",
                "用于检验折行和排版宽度。".repeat(6),
                "嵌套内容保留分帧排版。".repeat(3)
            )
        })
        .collect()
}

fn layout_buffers(laid: &laid::Laid) -> [*const (); 6] {
    [
        laid.blocks.as_ptr().cast(),
        laid.tops.as_ptr().cast(),
        laid.starts.as_ptr().cast(),
        laid.lines.as_ptr().cast(),
        laid.ranges.as_ptr().cast(),
        laid.sections.as_ptr().cast(),
    ]
}

#[test]
fn unchanged_progress_reuses_document_buffers_and_finishes_identically() {
    let list = format!("{}\n{}", long_list(180), paragraphs());
    for (name, text) in [("paragraphs", paragraphs()), ("list", list)] {
        let (mut app, dir) = open(
            &format!("md-progress-buffers-{name}"),
            &text,
            Some(Duration::ZERO),
        );
        let buffers = layout_buffers(app.preview.markdown.layout.as_ref().unwrap());
        // 普通段落每帧提交新块，长列表只推进内部步骤；两者均应沿用全文管理数据。
        for _ in 0..12 {
            draw_once(&mut app);
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert!(laid.pending() && laid.incomplete(), "{name}");
            assert_eq!(layout_buffers(laid), buffers, "{name}");
        }
        finish(&mut app);
        assert_eq!(
            layout_buffers(app.preview.markdown.layout.as_ref().unwrap()),
            buffers,
            "最后一帧也不能重建全文缓冲：{name}"
        );
        let (mut sync, sync_dir) = open(&format!("md-progress-buffers-sync-{name}"), &text, None);
        finish(&mut sync);
        same_layout(&app, &sync);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&sync_dir);
    }
}

#[test]
fn unrelated_image_results_preserve_unfinished_list_progress() {
    use crate::app::preview::markdown::ImageSlot;

    let text = format!("{}\n{}", long_list(180), paragraphs());
    let (mut app, dir) = open("md-progress-unrelated-image", &text, Some(Duration::ZERO));
    for _ in 0..8 {
        draw_once(&mut app);
    }
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let mut completed = laid.work.get(&0).unwrap().1.memo_keys().len();
    assert!(completed > 2, "先积累足以区分从头开始的列表进度");
    let buffers = layout_buffers(laid);
    // 成功和失败都会进入 loaded 队列；无关图片的任何结果都不能清空列表进度。
    let ready = ImageSlot::Ready {
        width: 160,
        height: 640,
        density: 1,
        picture: None,
        pixels: Vec::new(),
        drawing: Vec::new(),
    };
    for (name, slot) in [("ready", ready), ("failed", ImageSlot::Failed)] {
        let path = dir.join(format!("unrelated-{name}.png"));
        let markdown = &mut app.preview.markdown;
        markdown.images.insert(path.clone(), slot);
        markdown.loaded.push(path);
        draw_once(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.pending() && laid.incomplete());
        assert_eq!(layout_buffers(laid), buffers, "{name}");
        let continued = laid.work.get(&0).unwrap().1.memo_keys().len();
        assert!(continued >= completed, "图片 {name} 后列表从头开始了");
        completed = continued;
    }
    finish(&mut app);
    let (mut sync, sync_dir) = open("md-progress-unrelated-image-sync", &text, None);
    finish(&mut sync);
    same_layout(&app, &sync);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}

#[test]
fn a_shared_image_updates_every_dependent_block_and_reuses_unrelated_text() {
    use crate::app::preview::markdown::ImageSlot;
    use std::sync::Arc;

    let text = "![first image](pending.svg)\n\nUnrelated paragraph stays cached.\n\n![second image](pending.svg)\n";
    let (mut app, dir, image) = open_loading_image("md-progress-shared-image", text);
    let before = app.preview.markdown.layout.as_ref().unwrap().blocks.clone();
    assert_eq!(before.len(), 3);
    assert!(before[0].block.has_images() && before[2].block.has_images());
    assert!(!before[1].block.has_images());

    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_image(96));
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let ready = app.preview.markdown.layout.as_ref().unwrap().blocks.clone();
    for i in [0, 2] {
        assert!(
            ready[i].block.height >= 96.0,
            "同图的每个顶层块都必须更新尺寸"
        );
        assert!(!Arc::ptr_eq(&before[i].block, &ready[i].block));
    }
    assert!(
        Arc::ptr_eq(&before[1].block, &ready[1].block),
        "图片返回不应重排无关段落"
    );

    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_once(&mut app);
    let failed = app.preview.markdown.layout.as_ref().unwrap();
    assert!(failed.blocks[0].block.text.contains("first image"));
    assert!(failed.blocks[2].block.text.contains("second image"));
    // 失败占位保留图片依赖，才能在单张图片重试后局部更新。
    assert!(failed.blocks[0].block.has_images() && failed.blocks[2].block.has_images());
    assert!(Arc::ptr_eq(&ready[1].block, &failed.blocks[1].block));
    assert!(!failed.pending());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_image_can_change_its_items_without_changing_document_positions() {
    use crate::app::preview::markdown::ImageSlot;
    use std::sync::Arc;

    let text = "Before ![small image](pending.svg) after.\n\nTail marker\n";
    let (mut app, dir, image) = open_loading_image("md-progress-same-height-image", text);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let before = laid.blocks.clone();
    let tops: Vec<_> = laid.tops.iter().map(|top| top.to_bits()).collect();
    let starts = laid.starts.clone();
    let height = laid.height.to_bits();
    let chars = laid.chars();
    let image_size = |block: &winc_typeset::LaidBlock| {
        block
            .items
            .iter()
            .find_map(|item| match item {
                winc_typeset::Item::Image { rect, .. } => Some((rect.w, rect.h)),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(image_size(&before[0].block), (0.0, 0.0));

    // 一像素高的行内图片不增加正文行高，但零尺寸占位必须换成可绘制的图片项。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_image(1));
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.pending());
    assert_eq!(laid.height.to_bits(), height);
    assert_eq!(laid.chars(), chars);
    assert_eq!(laid.starts, starts);
    assert_eq!(
        laid.tops
            .iter()
            .map(|top| top.to_bits())
            .collect::<Vec<_>>(),
        tops
    );
    assert_eq!(laid.blocks[0].block.text, before[0].block.text);
    assert!(!Arc::ptr_eq(&laid.blocks[0].block, &before[0].block));
    assert!(Arc::ptr_eq(&laid.blocks[1].block, &before[1].block));
    assert_eq!(image_size(&laid.blocks[0].block), (64.0, 1.0));

    // 短替代文字仍占同一行；这次只改变字符偏移，不能因高度相同而跳过 starts。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.pending() && laid.blocks[0].block.has_images());
    assert!(laid.blocks[0].block.text.contains("small image"));
    assert_eq!(laid.height.to_bits(), height);
    assert_eq!(
        laid.tops
            .iter()
            .map(|top| top.to_bits())
            .collect::<Vec<_>>(),
        tops
    );
    let added = "small image".chars().count();
    assert_eq!(laid.starts[1], starts[1] + added);
    assert_eq!(laid.chars(), chars + added);

    let incremental = app.preview.markdown.layout.take().unwrap();
    app.preview.markdown.memo = Default::default();
    draw_once(&mut app);
    same_laid(&incremental, app.preview.markdown.layout.as_ref().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn out_of_order_image_completions_match_a_fresh_layout() {
    use crate::app::preview::markdown::ImageSlot;
    use std::sync::Arc;

    let image_blocks = [2, 30, 58];
    let alt = "图片失败后出现的替代文字，需要多行显示。".repeat(12);
    let text: String = (0..64)
        .map(|i| {
            if image_blocks.contains(&i) {
                format!("Image {i}: ![{alt}](pending.svg)\n\n")
            } else {
                format!(
                    "Paragraph {i}: {}\n\n",
                    "文档正文与 English words。".repeat(5)
                )
            }
        })
        .collect();
    // 同一组图片分别在一帧中提交、跨帧提交；两种完成顺序都应与全重建逐位一致。
    for (name, budget) in [("one-frame", None), ("many-frames", Some(Duration::ZERO))] {
        let (mut app, dir, image) =
            open_loading_image(&format!("md-progress-image-order-{name}"), &text);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let middle = image_blocks[1];
        let scroll = laid.tops[middle] + laid.pad;
        app.scroll_markdown_to(scroll);
        draw_once(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let top = app.preview.markdown.scroll() - laid.pad;
        let visible = laid.blocks_in(top, top + app.preview.markdown.area.h);
        assert!(visible.contains(&middle));
        assert!(!visible.contains(&image_blocks[0]) && !visible.contains(&image_blocks[2]));
        let before = laid.blocks.clone();
        let starts = laid.starts.clone();

        app.preview
            .markdown
            .images
            .insert(image.clone(), ImageSlot::Failed);
        app.preview.markdown.loaded.push(image);
        app.preview.markdown.catch_up.budget = budget;
        draw_once(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.blocks[middle].block.has_images());
        if budget.is_some() {
            assert!(laid.pending());
            assert!(Arc::ptr_eq(
                &laid.blocks[image_blocks[0]].block,
                &before[image_blocks[0]].block
            ));
            assert!(Arc::ptr_eq(
                &laid.blocks[image_blocks[2]].block,
                &before[image_blocks[2]].block
            ));
            assert_eq!(laid.starts[middle], starts[middle]);
        } else {
            assert!(!laid.pending(), "同一帧先完成可见块，再回到文档前面的图片");
        }
        finish(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        for i in image_blocks {
            assert!(laid.blocks[i].block.text.contains(&alt));
            assert!(laid.blocks[i].block.height > before[i].block.height);
            assert!(laid.blocks[i].block.chars > before[i].block.chars);
        }

        let incremental = app.preview.markdown.layout.take().unwrap();
        app.preview.markdown.memo = Default::default();
        draw_once(&mut app);
        same_laid(&incremental, app.preview.markdown.layout.as_ref().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn an_image_not_yet_reached_by_staged_layout_still_invalidates_its_progress() {
    use crate::app::preview::markdown::ImageSlot;

    let mut text: String = (0..80)
        .map(|i| format!("- Item {i} with unique text\n"))
        .collect();
    text.push_str("- ![late image alternative](pending.svg)\n\nTail marker\n\n");
    text.extend((0..600).map(|i| format!("Distant paragraph {i} with unique text.\n\n")));
    let (mut app, dir, image) =
        open_loading_image_with_budget("md-progress-unreached-image", &text, Some(Duration::ZERO));
    for _ in 0..6 {
        draw_once(&mut app);
    }
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.incomplete() && !laid.blocks[0].block.has_images(),
        "图片尚未进入只读草稿"
    );
    assert!(
        laid.near.is_some(),
        "超过保留阈值，走只保留有效引用的缓存清理路径"
    );
    let work = &laid.work.get(&0).unwrap().1;
    assert!(work.uses_any(std::slice::from_ref(&image)));
    let completed = work.memo_keys().len();
    assert!(completed > 2, "先积累足以辨别重新开始的有效进度");
    let cached = app.preview.markdown.memo.len();

    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_image(96));
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.work.get(&0).unwrap().1.memo_keys().len() < completed,
        "即使块候选为空，work中的未到达图片依赖也必须令旧进度失效"
    );
    assert!(
        app.preview.markdown.memo.len() < cached,
        "重置work丢弃的缓存引用必须清理，即使当前帧没有新建缓存条目"
    );
    finish(&mut app);
    assert!(
        app.preview.markdown.layout.as_ref().unwrap().blocks[0]
            .block
            .has_images()
    );
    // 首次分帧提交之后还会再次收到图片结果，候选必须随完整块加入。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_once(&mut app);
    finish(&mut app);
    let shown = laid::full_text(&app).unwrap();
    assert!(shown.contains("late image alternative") && shown.contains("Tail marker"));
    assert!(
        app.preview.markdown.layout.as_ref().unwrap().blocks[0]
            .block
            .has_images()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shed_image_dependencies_survive_restore_and_later_image_results() {
    use crate::app::preview::markdown::ImageSlot;

    let body: String = (0..600).map(|i| format!("Paragraph {i}.\n\n")).collect();
    let text = format!("{body}![distant image alternative](pending.svg)\n\nTail marker\n");
    let (mut app, dir, image) = open_loading_image("md-progress-distant-image", &text);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let index = laid.blocks.len() - 2;
    assert!(laid.blocks[index].block.is_shed() && laid.blocks[index].block.has_images());

    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_image(96));
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.blocks[index].block.is_shed(),
        "屏外图片更新后仍应释放绘制项"
    );
    assert!(
        laid.blocks[index].block.height >= 96.0,
        "已shed的图片仍需响应返回尺寸"
    );
    let top = laid.tops[index];
    app.scroll_markdown_to(top);
    draw_once(&mut app);
    finish(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.blocks[index].block.is_shed() && laid.blocks[index].block.has_images());

    app.preview
        .markdown
        .images
        .insert(image.clone(), ready_image(160));
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.blocks[index].block.height >= 160.0,
        "refresh_near恢复的块仍需参与图片失效"
    );
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_once(&mut app);
    finish(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.blocks[index]
            .block
            .text
            .contains("distant image alternative")
    );
    assert!(laid.blocks[index].block.has_images());
    assert!(!laid.pending());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_image_invalidates_search_and_selection_when_the_table_finishes() {
    use crate::app::preview::markdown::ImageSlot;

    let alt = "加载失败后的替代文字";
    let rows: String = (0..80).map(|i| format!("| {i} | 表格内容 |\n")).collect();
    let text = format!(
        "| 图片 | 说明 |\n| --- | --- |\n| ![{alt}](pending.svg) | 图片所在行 |\n{rows}\nTail marker\n"
    );
    let (mut app, dir, image) = open_loading_image("md-progress-image-alt", &text);
    let before = laid::full_text(&app).unwrap();
    assert!(!before.contains(alt));
    assert!(app.markdown_find_doc().is_some());
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.pending() && !laid.incomplete(),
        "旧表格仍可显示，重排尚未提交"
    );
    assert_eq!(laid::full_text(&app).unwrap(), before);
    // loaded 所在帧清除缓存还不够：续排时用户可能重新查找、选中旧表格的文字。
    let intermediate = app.markdown_find_doc().unwrap().id;
    app.markdown_select_all();
    assert!(app.preview.markdown.selection.is_some());
    finish(&mut app);
    assert!(app.preview.markdown.selection.is_none());
    let shown = laid::full_text(&app).unwrap();
    assert!(shown.contains(alt));
    let found = app.markdown_find_doc().unwrap();
    assert_ne!(found.id, intermediate, "表格提交新文字后必须重建查找文档");
    assert_eq!(found.text().rope().unwrap().to_string(), shown);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let tail = shown[..shown.find("Tail marker").unwrap()].chars().count();
    assert_eq!(laid.starts[1], tail, "替代文字必须计入后文的字符起点");
    assert_eq!(laid.chars(), shown.chars().count());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn image_height_changes_shed_and_restore_blocks_at_the_viewport() {
    use crate::app::preview::markdown::ImageSlot;

    let body: String = (0..600)
        .map(|i| format!("Paragraph {i} with enough text to keep a layout cache entry.\n\n"))
        .collect();
    let text = format!("![image](pending.svg)\n\n{body}");
    let (mut app, dir, image) = open_loading_image("md-progress-image-shed", &text);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(!laid.pending() && laid.near.is_some());
    let kept: Vec<_> = laid
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, entry)| (!entry.block.is_shed()).then_some(i))
        .collect();
    assert!(!kept.is_empty());
    let cached = app.preview.markdown.memo.len();
    let height = (app.preview.markdown.area.h * 6.0).ceil() as u32;
    app.preview.markdown.images.insert(
        image.clone(),
        ImageSlot::Ready {
            width: 64,
            height,
            density: 1,
            picture: None,
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    );
    app.preview.markdown.loaded.push(image.clone());
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let near = laid.near.as_ref().unwrap();
    let displaced: Vec<_> = kept
        .into_iter()
        .filter(|&i| laid.tops[i] >= near.rows.1 && near.blocks.iter().all(|r| !r.contains(&i)))
        .collect();
    assert!(
        !displaced.is_empty(),
        "图片增高必须把原保留块推到保留范围之外"
    );
    assert!(
        displaced.iter().all(|&i| laid.blocks[i].block.is_shed()),
        "按变化后的坐标查旧范围会漏掉这些块，必须在本帧回收"
    );
    assert!(
        app.preview.markdown.memo.len() < cached,
        "对应排版缓存也应在本帧释放"
    );
    let tall = laid.height;
    // 同图再次变矮，原来已释放的段落进入视口；即使其余待办已空，也必须继续补排。
    app.preview
        .markdown
        .images
        .insert(image.clone(), ImageSlot::Failed);
    app.preview.markdown.loaded.push(image);
    draw_once(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(laid.height < tall - app.preview.markdown.area.h * 3.0);
    assert!(laid.pending(), "新进入范围的已释放块必须安排后续帧");
    finish(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let top = app.preview.markdown.scroll() - laid.pad;
    let mut visible = laid.blocks_in(top, top + app.preview.markdown.area.h);
    assert!(
        visible.clone().any(|i| displaced.contains(&i)),
        "先前被释放的段落应重新进入视口"
    );
    assert!(visible.all(|i| !laid.blocks[i].block.is_shed()));
    assert!(!laid.pending() && !app.preview.markdown.catch_up.pending);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn choosing_preview_at_a_toc_marker_keeps_the_directory_virtualized() {
    for (name, marker) in [("single", "[TOC]"), ("double", "[[TOC]]")] {
        let text = long_toc(marker);
        let dir = sample_folder(&format!("md-chosen-toc-{name}"));
        let path = dir.join("CHOSEN.md");
        std::fs::write(&path, &text).unwrap();
        let mut app = app_with(&path, false);
        paint(&mut app);
        app.select(0, 0);
        // 与用户点击三段切换相同，按源码光标定位到目录，继续按可见条目排版。
        app.choose_preview_mode(PreviewMode::Preview);
        app.wait_for_markdown();
        app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
        draw_once(&mut app);
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(laid.pending());
        assert!(laid.live.is_none());
        assert!(laid.virtual_tocs.contains_key(&0));
        let directory = &laid.blocks[0].block;
        assert!(!directory.text.contains(marker));
        assert!(
            directory.text.contains("标题 179"),
            "逻辑文字应包括屏外条目"
        );
        let painted_entries = directory
            .items
            .iter()
            .filter(|item| matches!(item, winc_typeset::Item::Link { .. }))
            .count();
        assert!(painted_entries < 180, "首帧只应绘制视口附近的目录条目");
        assert!(!laid.work.contains_key(&0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn changing_width_discards_the_unfinished_container_layout() {
    let text = long_list(180);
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
fn editing_during_a_staged_list_does_not_reuse_the_old_contents() {
    let text = long_list(180);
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
    let inserted = "Changed first item";
    let from = text.find("Parent 0").unwrap();
    let to = from + "Parent 0".len();
    app.select(from, to);
    app.run(winc_editor::Command::Insert(inserted.into()));
    app.wait_for_markdown();
    draw_once(&mut app);
    finish(&mut app);

    let mut changed = text;
    changed.replace_range(from..to, inserted);
    let (mut sync, sync_dir) = open("md-progress-edit-sync", &changed, None);
    finish(&mut sync);
    same_layout(&app, &sync);
    let all = laid::full_text(&app).unwrap();
    assert_eq!(all.matches(inserted).count(), 1);
    assert!(!all.contains("Parent 0:"), "未完成列表不能复用修改前的内容");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&sync_dir);
}

#[test]
fn leaving_preview_cancels_unfinished_work_and_queued_select_all() {
    let text = long_list(180);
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
