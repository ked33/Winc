//! 完整预览的混合内容空闲预排、轻重工作顺序和折叠内容边界。

use std::time::{Duration, Instant};

use super::*;
use crate::app::preview::markdown::idle::{Batch, IDLE};
use crate::app::preview::markdown::laid::Laid;
use crate::app::preview::markdown::minimap::Kind;
use winc_config::MinimapMode;
use winc_preview::markdown::Block;

fn layout(app: &App) -> &Laid {
    app.preview.markdown.layout.as_ref().unwrap()
}

fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|i| {
            format!(
                "Gap {i}: {}\n\n",
                "Ordinary text before distant content. ".repeat(4)
            )
        })
        .collect()
}

fn open(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("IDLE-CONTENT.md");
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
    assert!(layout(&app).has_idle_work());
    assert!(app.layout.markdown_minimap.w > 0.0);
    app.window.focused = true;
    (app, dir)
}

fn grant_idle(app: &mut App, clock: &mut Instant) {
    if let Some(due) = app.markdown_idle_tick(*clock) {
        assert!(due > *clock);
        *clock = due;
        assert!(app.markdown_idle_tick(*clock).is_none());
    }
    assert!(app.preview.markdown.idle.ready());
}

fn idle_once(app: &mut App, clock: &mut Instant) {
    grant_idle(app, clock);
    draw_once(app);
    app.preview
        .markdown
        .idle
        .finish_frame(*clock, Duration::from_millis(1));
    assert!(!app.preview.markdown.idle.ready());
    assert!(!layout(app).pending());
    assert!(!app.preview.markdown.catch_up.pending);
}

fn ordinary_frames_do_not_advance(app: &mut App) {
    let unresolved = layout(app).unresolved.clone();
    let remaining = layout(app).remaining();
    let revision = app.preview.markdown.minimap.revision;
    for _ in 0..2 {
        draw_once(app);
        assert_eq!(layout(app).unresolved, unresolved);
        assert_eq!(layout(app).remaining(), remaining);
        assert_eq!(app.preview.markdown.minimap.revision, revision);
        assert!(!layout(app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert!(!app.preview.markdown.idle.ready());
    }
}

fn cancel_granted_idle(app: &mut App, clock: &mut Instant) {
    // 跨过上次输入的低速期，明确检查尚未绘制的空闲许可。
    *clock += Duration::from_secs(2);
    grant_idle(app, clock);
    app.preview.markdown.idle.interrupt(*clock);
    assert!(!app.preview.markdown.idle.ready());
    ordinary_frames_do_not_advance(app);
}

fn pixels(app: &App) -> Vec<u8> {
    let map = app.markdown_minimap_mapping().unwrap();
    assert!(map.fit);
    // 许可使用可控时钟；显式读取最新位图不依赖真实的刷新节流间隔。
    app.preview
        .markdown
        .minimap
        .fit_image(app.layout.markdown_minimap, &map, layout(app).pad, SCALE)
        .rgba
        .clone()
}

#[test]
fn idle_mixed_content_fills_the_minimap_and_keeps_closed_bodies_unloaded() {
    let mut text = paragraphs(96);
    text.push_str(
        "> Visible quote body.\n>\n> Another quote paragraph.\n\n\
         - [ ] Pending task\n- [x] Finished task\n\n\
         <details open>\n<summary>Expanded summary</summary>\n\nExpanded body text.\n\n</details>\n\n\
         ```rust\n/* multi\nline */\nlet value = 3;\n```\n\n\
         $$\nx^2+y^2=z^2\n$$\n\n\
         <details>\n<summary>Closed safe summary</summary>\n\n\
         ![Hidden remote](https://example.invalid/idle-hidden-body.png)\n\n\
         ```mermaid\ngraph TD; HIDDEN_BODY_A --> HIDDEN_BODY_B\n```\n\n</details>\n\n",
    );
    let (mut app, dir) = open("md-idle-mixed-content", &text);
    let parsed = app.preview.markdown.parsed.as_ref().unwrap();
    let mut closed = None;
    let targets: Vec<_> = parsed
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(i, block)| {
            let label = match block {
                Block::Quote(..) => "Visible quote body",
                Block::List(_, items) => {
                    assert!(items.iter().all(|item| item.task.is_some()));
                    "Finished task"
                }
                Block::Details { open: true, .. } => "Expanded body text",
                Block::Code { lang, .. } => {
                    assert_eq!(lang, "rust");
                    "let value = 3;"
                }
                Block::Math(..) => "",
                Block::Details {
                    open: false,
                    blocks,
                    ..
                } => {
                    assert!(blocks.iter().any(|block| {
                        matches!(block, Block::Paragraph(inline) if !inline.images.is_empty())
                    }));
                    assert!(blocks.iter().any(|block| {
                        matches!(block, Block::Code { lang, .. } if lang == "mermaid")
                    }));
                    closed = Some(i);
                    "Closed safe summary"
                }
                _ => return None,
            };
            Some((i, label))
        })
        .collect();
    assert_eq!(targets.len(), 6);
    let closed = closed.unwrap();
    for &(i, _) in &targets {
        assert!(!layout(&app).resolved(i));
        assert!(layout(&app).tops[i] > app.preview.markdown.area.h * 4.0);
    }
    let initial_pixels = pixels(&app);
    let initial_revision = app.preview.markdown.minimap.revision;
    let initial_scroll = app.preview.markdown.scroll();
    let mut clock = Instant::now();
    cancel_granted_idle(&mut app, &mut clock);
    // 许可只保证推进一个有界单元；容器或代码可跨多个工作片完成。
    for _ in 0..512 {
        if targets.iter().all(|&(i, _)| layout(&app).resolved(i)) {
            break;
        }
        assert!(layout(&app).has_idle_work());
        idle_once(&mut app, &mut clock);
        assert_eq!(app.preview.markdown.scroll(), initial_scroll);
        assert!(app.preview.markdown.images.is_empty());
        assert!(app.preview.markdown.urls.is_empty());
        ordinary_frames_do_not_advance(&mut app);
    }
    for &(i, label) in &targets {
        let laid = layout(&app);
        assert!(laid.resolved(i), "远处内容未完成：{label}");
        let block = &laid.blocks[i].block;
        assert!(block.is_shed());
        if !label.is_empty() {
            assert!(block.text.contains(label));
        }
        assert!(app.preview.markdown.minimap.scene().iter().any(|mark| {
            mark.rect.y >= laid.tops[i] && mark.rect.y < laid.tops[i] + block.height
        }));
    }
    let summary = &layout(&app).blocks[closed].block.text;
    assert!(summary.contains("Closed safe summary"));
    assert!(!summary.contains("Hidden remote"));
    assert!(!summary.contains("HIDDEN_BODY"));
    assert!(app.preview.markdown.images.is_empty());
    assert!(app.preview.markdown.urls.is_empty());
    assert!(app.preview.markdown.minimap.revision > initial_revision);
    assert!(
        app.preview
            .markdown
            .minimap
            .scene()
            .iter()
            .any(|mark| mark.kind == Kind::Code)
    );
    let completed_pixels = pixels(&app);
    assert_ne!(completed_pixels, initial_pixels);
    ordinary_frames_do_not_advance(&mut app);
    assert_eq!(pixels(&app), completed_pixels);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ordinary_idle_work_finishes_before_one_code_or_math_block_per_permit() {
    let mut text = paragraphs(96);
    text.push_str(
        "```rust\n/* first\nsecond */\nlet a = 1;\n```\n\n\
         $$\na^2+b^2=c^2\n$$\n\n\
         ```sh\ncat <<-'END'\n\tEND\n# outside\n```\n\n\
         $$\n\\frac{1}{2}\n$$\n\n",
    );
    text.push_str(&paragraphs(8));
    let (mut app, dir) = open("md-idle-content-priority", &text);
    let parsed = app.preview.markdown.parsed.as_ref().unwrap();
    let (heavy, ordinary): (Vec<_>, Vec<_>) = (0..parsed.blocks.len())
        .partition(|&i| matches!(parsed.blocks[i], Block::Code { .. } | Block::Math(..)));
    assert_eq!(heavy.len(), 4);
    assert!(ordinary.iter().any(|&i| !layout(&app).resolved(i)));
    assert!(ordinary.iter().any(|&i| i > *heavy.last().unwrap()));
    assert!(heavy.iter().all(|&i| !layout(&app).resolved(i)));
    let mut clock = Instant::now();
    let mut cancelled_heavy = false;
    let mut bounded_heavy = false;
    cancel_granted_idle(&mut app, &mut clock);
    for _ in 0..512 {
        let before = heavy.iter().filter(|&&i| layout(&app).resolved(i)).count();
        if before == heavy.len() {
            break;
        }
        let ordinary_waiting = ordinary.iter().any(|&i| !layout(&app).resolved(i));
        if !ordinary_waiting && !cancelled_heavy {
            // 低速档不唤醒绘制只剩代码与公式的队列，直接等到安静期结束。
            app.preview.markdown.idle.interrupt(clock);
            assert_eq!(
                app.markdown_idle_tick(clock),
                Some(clock + Duration::from_secs(1))
            );
            assert!(!app.preview.markdown.idle.ready());
            cancel_granted_idle(&mut app, &mut clock);
            cancelled_heavy = true;
        }
        if !ordinary_waiting && !bounded_heavy {
            // 给足预算仍只能选择一个低优先块，不能只因预算恰好用尽而通过测试。
            let parsed = app.preview.markdown.parsed.clone().unwrap();
            let mut laid = app.preview.markdown.layout.take().unwrap();
            let mut renderer = app.frame.renderer.take().unwrap();
            assert!(renderer.draw(|frame| {
                assert!(laid.resume_idle(
                    &mut app,
                    frame,
                    &parsed,
                    None,
                    Batch {
                        budget: Duration::from_secs(60),
                        ..IDLE
                    },
                    false
                ));
            }));
            app.frame.renderer = Some(renderer);
            app.preview.markdown.layout = Some(laid);
            assert_eq!(
                heavy.iter().filter(|&&i| layout(&app).resolved(i)).count() - before,
                1
            );
            bounded_heavy = true;
            ordinary_frames_do_not_advance(&mut app);
            continue;
        }
        assert!(layout(&app).has_idle_work());
        idle_once(&mut app, &mut clock);
        let after = heavy.iter().filter(|&&i| layout(&app).resolved(i)).count();
        if ordinary_waiting {
            assert_eq!(before, 0, "普通候选尚未完成时不应已处理较重内容");
            assert_eq!(after, 0, "后面的普通段落应先于前面的代码/公式");
        } else {
            assert!(after - before <= 1, "一次许可不能接连完成多个较重块");
        }
        ordinary_frames_do_not_advance(&mut app);
    }
    assert!(cancelled_heavy);
    assert!(bounded_heavy);
    assert!(
        ordinary
            .iter()
            .chain(&heavy)
            .all(|&i| layout(&app).resolved(i))
    );
    assert!(!layout(&app).has_idle_work());
    assert!(
        app.markdown_idle_tick(clock + Duration::from_secs(5))
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
