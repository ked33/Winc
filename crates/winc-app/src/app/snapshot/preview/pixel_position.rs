//! 小数阅读位置在补排帧与普通帧之间保持相同的正文像素和命中坐标。

use std::time::{Duration, Instant};

use super::*;
use crate::app::preview::markdown::laid::{self, Laid};

fn document() -> String {
    (0..640)
        .map(|i| {
            format!(
                "Paragraph {i:03}: {}\n\n",
                "中文与 English 内容需要保留正确换行和字符偏移。".repeat(8)
            )
        })
        .collect()
}

fn layout(app: &App) -> &Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn draw_once(app: &mut App, scrolled: bool) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    if scrolled {
        assert!(app.draw_scrolled(&mut renderer));
    } else {
        assert!(renderer.draw(|frame| view::draw(app, frame)));
    }
    app.frame.renderer = Some(renderer);
}

fn settle_window(app: &mut App) {
    app.wait_for_markdown();
    for _ in 0..16 {
        draw_once(app, true);
        if !layout(app).pending() && !app.preview.markdown.catch_up.pending {
            return;
        }
    }
    panic!("像素对照前当前窗口必须完成补排");
}

fn open(name: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("PIXELS.md");
    std::fs::write(&path, document()).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_size = Some(15.5);
    app.config.markdown_stop_offscreen_layout = Some(true);
    app.config.markdown_minimap = Some(false);
    app.config.markdown_toc = Some(false);
    app.pointer.mouse = (-100.0, -100.0);
    app.pointer.hover = Hover::None;
    app.blink.visible = false;
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle_window(&mut app);
    app.window.focused = true;
    (app, dir)
}

fn text_pixels(app: &App) -> Vec<u32> {
    let laid = layout(app);
    let area = app.preview.markdown.area;
    // 排除随全文估高改变的滚动条、目录与窗口装饰，只比较可见正文。
    let rect = Rect::new(
        laid.left + 4.0,
        area.y + 40.0,
        laid.key.width - 8.0,
        area.h - 80.0,
    );
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let x0 = (rect.x * SCALE).ceil() as usize;
    let x1 = (rect.right() * SCALE).floor() as usize;
    let y0 = (rect.y * SCALE).ceil() as usize;
    let y1 = (rect.bottom() * SCALE).floor() as usize;
    (y0..y1)
        .flat_map(|y| {
            let row = y * image.width as usize;
            image.pixels[row + x0..row + x1].iter().copied()
        })
        .collect()
}

fn assert_same_pixels(actual: &[u32], expected: &[u32]) {
    assert_eq!(actual.len(), expected.len());
    let first = actual
        .iter()
        .zip(expected)
        .position(|(actual, expected)| actual != expected);
    assert_eq!(first, None, "正文像素不能因是否发生补排而改变位置");
}

#[test]
fn fractional_preview_positions_draw_and_hit_the_same_with_or_without_frame_swapping() {
    let (mut app, dir) = open("md-fractional-frame-position");
    let top = layout(&app).tops[8] + layout(&app).pad;
    app.scroll_markdown_to(top);
    settle_window(&mut app);
    let base = app.preview.markdown.scroll().floor();
    for fraction in [0.375, 0.625] {
        app.scroll_markdown_to(base + fraction);
        // 同帧补排恢复小数位置后，正文直接按该位置绘制；不能在下一普通帧再取整。
        draw_once(&mut app, false);
        let expected = text_pixels(&app);
        assert!(
            expected
                .iter()
                .any(|&px| !near(px, app.palette.markdown_bg()))
        );
        let area = app.preview.markdown.area;
        let point = (layout(&app).left + 30.0, area.y + area.h / 2.0);
        let source = laid::source_at(&app, point.0, point.1).unwrap();
        for _ in 0..3 {
            draw_once(&mut app, true);
            assert_same_pixels(&text_pixels(&app), &expected);
            assert_eq!(laid::source_at(&app, point.0, point.1), Some(source));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn idle_height_corrections_and_quiet_frames_keep_the_same_text_pixels() {
    let (mut app, dir) = open("md-idle-pixel-position");
    let block = layout(&app).blocks.len() / 2;
    let lower = layout(&app).tops[block + 40] + layout(&app).pad;
    app.scroll_markdown_to(lower);
    settle_window(&mut app);
    let mut clock = Instant::now();
    assert!(app.markdown_idle_tick(clock).is_some());
    app.preview.markdown.idle.interrupt(clock);
    let upper = layout(&app).tops[block] + layout(&app).pad;
    app.scroll_markdown_to(upper.floor() + 0.375);
    settle_window(&mut app);
    for _ in 0..3 {
        let waiting = layout(&app).unresolved.clone();
        let top = layout(&app).tops[block];
        let expected = text_pixels(&app);
        if let Some(due) = app.markdown_idle_tick(clock) {
            assert!(due > clock);
            clock = due;
            assert!(app.markdown_idle_tick(clock).is_none());
        }
        assert!(app.preview.markdown.idle.ready());
        draw_once(&mut app, true);
        app.preview
            .markdown
            .idle
            .finish_frame(clock, Duration::from_millis(1));
        assert!(
            waiting[..block]
                .iter()
                .enumerate()
                .any(|(i, &waiting)| waiting && layout(&app).resolved(i))
        );
        assert_ne!(layout(&app).tops[block], top, "应实际校正上方估高");
        assert_same_pixels(&text_pixels(&app), &expected);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        let remaining = layout(&app).remaining();
        for _ in 0..2 {
            draw_once(&mut app, true);
            assert_same_pixels(&text_pixels(&app), &expected);
            assert_eq!(layout(&app).remaining(), remaining);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
