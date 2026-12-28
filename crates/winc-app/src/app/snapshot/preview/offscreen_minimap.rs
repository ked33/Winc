//! 完整预览中的空闲排版必须逐步补全缩略图，不依赖分栏或普通重绘推进。

use std::time::{Duration, Instant};

use super::*;
use crate::app::preview::markdown::idle::INTERACTIVE;
use crate::app::preview::markdown::laid::Laid;
use crate::app::preview::markdown::minimap::Kind;
use winc_config::MinimapMode;
use winc_preview::markdown::Block;

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn layout(app: &App) -> &Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn idle_once(app: &mut App, clock: &mut Instant) {
    if let Some(due) = app.markdown_idle_tick(*clock) {
        assert!(due > *clock);
        *clock = due;
        assert!(app.markdown_idle_tick(*clock).is_none());
    }
    assert!(app.preview.markdown.idle.ready());
    draw_once(app);
    app.preview
        .markdown
        .idle
        .finish_frame(*clock, Duration::from_millis(1));
}

fn pixels(app: &App) -> Vec<u8> {
    let map = app.markdown_minimap_mapping().unwrap();
    assert!(map.fit);
    app.preview
        .markdown
        .minimap
        .fit_image(app.layout.markdown_minimap, &map, layout(app).pad, SCALE)
        .rgba
        .clone()
}

fn open_source(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("IDLE-MINIMAP.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_stop_offscreen_layout = Some(true);
    paint(&mut app);
    app.config.markdown_minimap = Some(true);
    app.config.minimap_mode = Some(MinimapMode::Fit);
    (app, dir)
}

fn settle_window(app: &mut App) {
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..16 {
        draw_once(app);
        if !layout(app).pending() && !app.preview.markdown.catch_up.pending {
            break;
        }
    }
    assert!(!layout(app).pending());
    assert!(!app.preview.markdown.catch_up.pending);
    assert!(app.layout.markdown_minimap.w > 0.0);
    assert!(layout(app).has_idle_work());
    app.window.focused = true;
}

fn open_full_preview(name: &str, text: &str) -> (App, PathBuf) {
    let (mut app, dir) = open_source(name, text);
    app.set_preview_mode(PreviewMode::Preview);
    settle_window(&mut app);
    (app, dir)
}

fn ordinary_frames_keep_idle_progress(app: &mut App) {
    let remaining = layout(app).remaining();
    let revision = app.preview.markdown.minimap.revision;
    for _ in 0..3 {
        draw_once(app);
        assert_eq!(layout(app).remaining(), remaining);
        assert_eq!(app.preview.markdown.minimap.revision, revision);
        assert!(!layout(app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert!(!app.preview.markdown.idle.ready());
    }
}

fn paragraphs(from: usize, count: usize) -> String {
    (from..from + count)
        .map(|i| {
            format!(
                "Paragraph {i:03}: {}\n\n",
                "Readable text gradually fills the distant preview. ".repeat(3)
            )
        })
        .collect()
}

fn finish_idle_text(app: &mut App, clock: &mut Instant) {
    let before = pixels(app);
    while layout(app).has_idle_work() {
        let remaining = layout(app).remaining();
        idle_once(app, clock);
        assert!(layout(app).remaining() < remaining);
        assert!(!app.preview.markdown.catch_up.pending);
    }
    let map = &app.preview.markdown.minimap;
    assert!(!map.fit_work().deferred);
    let builds = map.fit_revision();
    assert_ne!(pixels(app), before);
    assert_eq!(map.fit_revision(), builds, "最后一帧应已提交位图");
    let laid = layout(app);
    assert!(
        map.scene()
            .iter()
            .any(|mark| mark.rect.y > laid.height * 0.95)
    );
    assert!(
        app.markdown_idle_tick(*clock + Duration::from_secs(5))
            .is_none()
    );
    assert!(!app.preview.markdown.idle.ready());
}

#[test]
fn choosing_preview_from_source_keeps_offscreen_text_queued_across_caret_relayout() {
    let mut text = paragraphs(0, 180);
    let image = text.len();
    text.push_str("![Deferred](https://example.invalid/deferred.png)\n\nVisible tail");
    let (mut app, dir) = open_source("md-minimap-source-first", &text);
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Source
    );
    app.choose_preview_mode(PreviewMode::Preview);
    settle_window(&mut app);
    assert!(layout(&app).live.is_some());
    let mut clock = Instant::now();
    app.preview.markdown.idle.interrupt(clock);
    let remaining = layout(&app).remaining();
    idle_once(&mut app, &mut clock);
    assert!((1..=INTERACTIVE.limit).contains(&(remaining - layout(&app).remaining())));

    // 视口已稳定，移动光标会更换活动叶段的排版键，离屏占位仍须留在待办中。
    app.select(1, 1);
    settle_window(&mut app);
    clock += Duration::from_secs(2);
    finish_idle_text(&mut app, &mut clock);
    let laid = layout(&app);
    let image = laid.ranges.iter().position(|r| r.contains(&image)).unwrap();
    assert!(!laid.resolved(image));
    assert!(app.preview.markdown.images.is_empty());
    let tail = &laid.blocks.last().unwrap().block;
    assert!(tail.text.contains("Visible tail"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn returning_from_source_resumes_a_partly_built_preview_minimap() {
    let (mut app, dir) = open_full_preview("md-minimap-source-return", &paragraphs(0, 240));
    let mut clock = Instant::now();
    idle_once(&mut app, &mut clock);
    let laid = layout(&app);
    assert!(laid.live.is_none() && !laid.pending() && laid.incomplete());
    let remaining = laid.remaining();
    let kept = std::sync::Arc::clone(&laid.blocks[1].block);
    let id = app.editor.active().unwrap().id;
    app.choose_preview_mode(PreviewMode::Source);
    draw_once(&mut app);
    assert!(app.preview.markdown_cache.contains(id));
    assert!(app.markdown_idle_tick(clock).is_none());

    // 从阅读状态切回可编辑预览，光标定位会触发一次同宽重排。
    app.choose_preview_mode(PreviewMode::Preview);
    settle_window(&mut app);
    let laid = layout(&app);
    assert!(laid.live.is_some());
    assert!(std::sync::Arc::ptr_eq(&kept, &laid.blocks[1].block));
    assert!(laid.remaining() <= remaining);
    ordinary_frames_keep_idle_progress(&mut app);
    finish_idle_text(&mut app, &mut clock);
    assert!(!layout(&app).incomplete());
    assert_eq!(layout(&app).remaining(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn idle_text_updates_the_full_preview_minimap_before_offscreen_drawing_is_released() {
    let (mut app, dir) = open_full_preview("md-idle-full-preview-minimap", &paragraphs(0, 480));
    let initial_pixels = pixels(&app);
    let mut clock = Instant::now();
    for _ in 0..3 {
        let waiting = layout(&app).unresolved.clone();
        let remaining = layout(&app).remaining();
        let marks = app.preview.markdown.minimap.scene().len();
        let revision = app.preview.markdown.minimap.revision;
        idle_once(&mut app, &mut clock);
        assert!(layout(&app).remaining() < remaining);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert!(app.preview.markdown.minimap.revision > revision);
        assert!(app.preview.markdown.minimap.scene().len() > marks);
        let prepared: Vec<_> = waiting
            .iter()
            .enumerate()
            .filter_map(|(i, &waiting)| (waiting && layout(&app).resolved(i)).then_some(i))
            .collect();
        assert!(!prepared.is_empty());
        for i in prepared {
            let laid = layout(&app);
            let block = &laid.blocks[i].block;
            assert!(block.is_shed());
            assert!(!block.text.is_empty());
            assert!(app.preview.markdown.minimap.scene().iter().any(|mark| {
                mark.rect.y >= laid.tops[i] && mark.rect.y < laid.tops[i] + block.height
            }));
        }
    }
    // 内存测试推进的是空闲许可时钟；显式读取最新位图，避免受真实 50 ms 刷新节流影响。
    let completed_pixels = pixels(&app);
    assert_ne!(completed_pixels, initial_pixels);
    ordinary_frames_keep_idle_progress(&mut app);
    assert_eq!(pixels(&app), completed_pixels);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn idle_markdown_and_html_tables_fill_the_minimap_without_scrolling_near_them() {
    let mut text = paragraphs(0, 160);
    text.push_str("| Markdown key | Markdown value |\n|---|---|\n");
    for row in 0..9 {
        text.push_str(&format!("| Entry {row} | Readable value {row} |\n"));
    }
    text.push_str("\n\n");
    text.push_str(&paragraphs(160, 160));
    let long_cell = "Idle HTML text fills a distant table cell. ".repeat(40);
    assert!((1025..=2048).contains(&long_cell.len()));
    text.push_str(&format!(
        "<table>\n<tr><th>HTML key</th><th>HTML value</th></tr>\n<tr><td>Long cell</td><td>{long_cell}</td></tr>\n</table>\n\n"
    ));
    text.push_str(&paragraphs(320, 160));
    let (mut app, dir) = open_full_preview("md-idle-table-minimap", &text);
    let tables: Vec<_> = app
        .preview
        .markdown
        .parsed
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(i, block)| match block {
            Block::Table(_, rows, _) => {
                let cells = rows.iter().flatten().count();
                let bytes: usize = rows.iter().flatten().map(|cell| cell.text.len()).sum();
                let longest = rows.iter().flatten().map(|cell| cell.text.len()).max();
                assert!(bytes < 16 * 1024);
                Some((i, cells, longest.unwrap()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 2);
    assert!((16..64).contains(&tables[0].1));
    assert!(tables[0].2 < 1024);
    assert!(tables[1].1 < 16);
    assert!((1025..=2048).contains(&tables[1].2));
    for &(i, ..) in &tables {
        assert!(!layout(&app).resolved(i));
        assert!(layout(&app).tops[i] > app.preview.markdown.area.h * 4.0);
    }
    assert!(
        app.preview
            .markdown
            .minimap
            .scene()
            .iter()
            .all(|mark| mark.kind != Kind::Table)
    );
    let initial_pixels = pixels(&app);
    let initial_scroll = app.preview.markdown.scroll();
    let mut clock = Instant::now();
    let mut checked = [false; 2];
    // 每个许可只承诺推进有界工作，不要求一个工作片内完成整张表格或整个批次。
    // 上限覆盖逐段/逐格让出的慢执行环境；正常批量推进会提前退出。
    for _ in 0..1024 {
        if checked.iter().all(|&done| done) {
            break;
        }
        assert!(
            layout(&app).has_idle_work(),
            "未完成的安全表格不能被永久跳过"
        );
        let revision = app.preview.markdown.minimap.revision;
        let before_pixels = pixels(&app);
        idle_once(&mut app, &mut clock);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert!(!app.preview.markdown.idle.ready());
        assert_eq!(app.preview.markdown.scroll(), initial_scroll);
        for (table, &(i, ..)) in tables.iter().enumerate() {
            if checked[table] || !layout(&app).resolved(i) {
                continue;
            }
            let laid = layout(&app);
            let block = &laid.blocks[i].block;
            assert!(block.is_shed());
            assert!(
                block
                    .text
                    .contains(if table == 0 { "Markdown" } else { "Idle HTML" })
            );
            let marks: Vec<_> = app
                .preview
                .markdown
                .minimap
                .scene()
                .iter()
                .filter(|mark| {
                    mark.kind == Kind::Table
                        && mark.rect.y >= laid.tops[i]
                        && mark.rect.y < laid.tops[i] + block.height
                })
                .collect();
            // 细线以外还必须有文字；外框证明摘要来自释放前的真实绘制项。
            assert!(marks.iter().any(|mark| {
                !mark.outline
                    && mark.rect.w > laid.key.base * 0.25
                    && mark.rect.h > laid.key.base * 0.25
            }));
            assert!(marks.iter().any(|mark| mark.outline));
            assert!(app.preview.markdown.minimap.revision > revision);
            assert_ne!(pixels(&app), before_pixels);
            checked[table] = true;
        }
        // 分片进度也不能通过普通重绘偷偷推进，只有下一次空闲许可可继续。
        ordinary_frames_keep_idle_progress(&mut app);
    }
    assert!(
        checked.iter().all(|&done| done),
        "安全表格必须最终完成并出现在缩略图中"
    );
    let completed_pixels = pixels(&app);
    assert_ne!(completed_pixels, initial_pixels);
    ordinary_frames_keep_idle_progress(&mut app);
    assert_eq!(pixels(&app), completed_pixels);
    let _ = std::fs::remove_dir_all(&dir);
}
