//! 完整预览中的空闲排版必须逐步补全缩略图，不依赖分栏或普通重绘推进。

use std::time::{Duration, Instant};

use super::*;
use crate::app::preview::markdown::laid::Laid;
use winc_config::MinimapMode;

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

#[test]
fn idle_text_updates_the_full_preview_minimap_before_offscreen_drawing_is_released() {
    let dir = sample_folder("md-idle-full-preview-minimap");
    let path = dir.join("IDLE-MINIMAP.md");
    let text: String = (0..480)
        .map(|i| {
            format!(
                "Paragraph {i:03}: {}\n\n",
                "Readable text gradually fills the distant preview. ".repeat(3)
            )
        })
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_stop_offscreen_layout = Some(true);
    paint(&mut app);
    app.config.markdown_minimap = Some(true);
    app.config.minimap_mode = Some(MinimapMode::Fit);
    app.set_preview_mode(PreviewMode::Preview);
    app.wait_for_markdown();
    app.preview.markdown.catch_up.budget = None;
    for _ in 0..16 {
        draw_once(&mut app);
        if !layout(&app).pending() && !app.preview.markdown.catch_up.pending {
            break;
        }
    }
    assert!(!layout(&app).pending());
    assert!(!app.preview.markdown.catch_up.pending);
    assert!(app.layout.markdown_minimap.w > 0.0);
    assert!(layout(&app).has_idle_work());
    app.window.focused = true;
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
    let remaining = layout(&app).remaining();
    let revision = app.preview.markdown.minimap.revision;
    for _ in 0..3 {
        draw_once(&mut app);
        assert_eq!(layout(&app).remaining(), remaining);
        assert_eq!(app.preview.markdown.minimap.revision, revision);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
    }
    assert_eq!(pixels(&app), completed_pixels);
    let _ = std::fs::remove_dir_all(&dir);
}
