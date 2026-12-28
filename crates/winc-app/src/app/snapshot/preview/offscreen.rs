//! 双档离屏排版：交互时低速预排，空闲时正常预排，导航与全文操作仍可完成。

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::app::preview::markdown::idle::{Batch, IDLE, INTERACTIVE};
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
fn offscreen_blocks_stay_deferred_without_an_idle_permit() {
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
    assert!(
        app.bars.search.current_match().is_some() || app.bars.find.pending_jump.is_some(),
        "补齐全文后应立即重放定位，未扫描到结果时保留分帧查找请求"
    );
    // 排版完成后，全文查找仍按每帧预算推进，须等待扫描到文档尾部。
    for _ in 0..32 {
        if app.bars.search.is_complete() && app.bars.find.pending_jump.is_none() {
            break;
        }
        draw_once(&mut app);
    }
    assert!(app.bars.search.is_complete());
    assert!(app.bars.find.pending_jump.is_none());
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
    let top = laid::anchor_box(&app, "distant-heading").unwrap().0;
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

fn open_idle_text(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("IDLE.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_scrolling = Some(false);
    app.config.markdown_stop_offscreen_layout = Some(true);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle_window(&mut app);
    app.window.focused = true;
    (app, dir)
}

fn grant_idle(app: &mut App, clock: &mut Instant) {
    if let Some(due) = app.markdown_idle_tick(*clock) {
        assert!(due > *clock, "空闲工作应等待定时唤醒，不能持续轮询");
        *clock = due;
        assert!(app.markdown_idle_tick(*clock).is_none());
    }
    assert!(
        app.preview.markdown.idle.ready(),
        "仍有安全候选时应得到一次空闲许可"
    );
}

fn idle_once(app: &mut App, clock: &mut Instant) {
    grant_idle(app, clock);
    draw_once(app);
    // 内存渲染绕过窗口提交；用可控时钟完成本次帧，不以真实等待制造空闲。
    app.preview
        .markdown
        .idle
        .finish_frame(*clock, Duration::from_millis(1));
}

#[test]
fn idle_layout_prepares_distant_text_without_a_continuous_redraw_loop() {
    let (mut app, dir) = open_idle_text("md-idle-text", &document());
    assert!(layout(&app).has_idle_work());
    let waiting = layout(&app).unresolved.clone();
    let remaining = layout(&app).remaining();
    let scroll = app.preview.markdown.scroll();
    let mut clock = Instant::now();
    idle_once(&mut app, &mut clock);
    assert!(layout(&app).remaining() < remaining);
    assert!(layout(&app).incomplete());
    assert!(!layout(&app).pending());
    assert!(!app.preview.markdown.catch_up.pending);
    assert!((app.preview.markdown.scroll() - scroll).abs() < 1.0);
    let prepared: Vec<_> = waiting
        .iter()
        .enumerate()
        .filter_map(|(i, &was_waiting)| (was_waiting && layout(&app).resolved(i)).then_some(i))
        .collect();
    assert!(!prepared.is_empty());
    for &i in &prepared {
        assert!(
            layout(&app).blocks[i].block.is_shed(),
            "远处完成块只保留测量和文字"
        );
        assert!(!layout(&app).blocks[i].block.text.is_empty());
    }
    let kept: Vec<_> = prepared
        .iter()
        .map(|&i| (i, Arc::clone(&layout(&app).blocks[i].block)))
        .collect();
    let after = layout(&app).remaining();
    for _ in 0..3 {
        draw_once(&mut app);
        assert_eq!(
            layout(&app).remaining(),
            after,
            "普通重绘不能隐式执行远处待办"
        );
        assert!(!app.preview.markdown.catch_up.pending);
    }
    idle_once(&mut app, &mut clock);
    assert!(layout(&app).remaining() < after);
    for (i, block) in kept {
        assert!(Arc::ptr_eq(&block, &layout(&app).blocks[i].block));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn continuous_input_advances_offscreen_text_only_on_granted_frames() {
    let (mut app, dir) = open_idle_text("md-interactive-progress", &document());
    let mut clock = Instant::now();
    app.preview.markdown.idle.interrupt(clock);
    for _ in 0..3 {
        let before = layout(&app).remaining();
        grant_idle(&mut app, &mut clock);
        // 到期后又有输入，已排队的小批次仍应随这次绘制完成。
        app.preview.markdown.idle.interrupt(clock);
        draw_once(&mut app);
        app.preview
            .markdown
            .idle
            .finish_frame(clock, Duration::from_millis(1));
        let after = layout(&app).remaining();
        assert!((1..=INTERACTIVE.limit).contains(&(before - after)));
        assert!(!app.preview.markdown.catch_up.pending);
        draw_once(&mut app);
        assert_eq!(layout(&app).remaining(), after);
    }
    grant_idle(&mut app, &mut clock);
    app.ime.preedit = "组字".into();
    let laid = app.preview.markdown.layout.take().unwrap();
    assert!(app.take_markdown_idle(&laid).is_none());
    assert!(!app.preview.markdown.idle.ready());
    app.preview.markdown.layout = Some(laid);
    app.ime.preedit.clear();
    app.scroll
        .pane_glides
        .push(crate::app::scroll::PaneGlide::frozen_curve(
            crate::app::ScrollTarget::Markdown,
            0.0,
            200.0,
            crate::app::scroll::curve::CurveStyle::jump(),
            crate::app::animation::SCROLL_GLIDE,
            Duration::ZERO,
        ));
    assert!(app.markdown_idle_tick(clock).is_none());
    assert!(!app.preview.markdown.idle.ready());
    app.scroll.pane_glides.clear();
    let remaining = layout(&app).remaining();
    idle_once(&mut app, &mut clock);
    assert!(layout(&app).remaining() < remaining);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn interaction_and_hidden_windows_cancel_scheduled_idle_work() {
    let (mut app, dir) = open_idle_text("md-idle-pause", &document());
    let mut clock = Instant::now();
    let remaining = layout(&app).remaining();
    grant_idle(&mut app, &mut clock);
    app.note_markdown_interaction();
    draw_once(&mut app);
    assert_eq!(
        layout(&app).remaining(),
        remaining,
        "交互应撤销尚未消费的空闲许可"
    );
    assert!(!app.preview.markdown.catch_up.pending);

    for occluded in [false, true] {
        app.window.focused = occluded;
        app.window.occluded = occluded;
        assert!(
            app.markdown_idle_tick(clock + Duration::from_secs(10))
                .is_none()
        );
        draw_once(&mut app);
        assert_eq!(layout(&app).remaining(), remaining);
    }
    app.window.focused = true;
    app.window.occluded = false;
    clock += Duration::from_secs(20);
    idle_once(&mut app, &mut clock);
    assert!(layout(&app).remaining() < remaining);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn idle_layout_skips_new_images_and_uninterruptible_blocks_but_reaches_later_text() {
    let mut text: String = (0..96)
        .map(|i| {
            format!(
                "Gap {i}: {}

",
                "A paragraph with enough text to wrap. ".repeat(12)
            )
        })
        .collect();
    let image = text.len();
    text.push_str(
        "![Never fetch](https://example.invalid/idle-not-requested.png)

",
    );
    let large = text.len();
    text.push_str(&"uninterruptible ".repeat(1024));
    text.push_str(
        "

",
    );
    let tail = text.len();
    text.push_str(
        "Safe text beyond the skipped blocks.
",
    );
    let (mut app, dir) = open_idle_text("md-idle-skip-heavy", &text);
    let index = |source| {
        layout(&app)
            .ranges
            .iter()
            .position(|r| r.contains(&source))
            .unwrap()
    };
    let (image, large, tail) = (index(image), index(large), index(tail));
    assert!(!layout(&app).resolved(image));
    assert!(!layout(&app).resolved(large));
    assert!(!layout(&app).resolved(tail));
    assert!(app.preview.markdown.images.is_empty());
    let mut clock = Instant::now();
    for _ in 0..layout(&app).blocks.len() + 2 {
        if !layout(&app).has_idle_work() {
            break;
        }
        idle_once(&mut app, &mut clock);
    }
    assert!(
        !layout(&app).has_idle_work(),
        "没有安全候选后应停止定时预排"
    );
    assert!(layout(&app).resolved(tail));
    assert!(!layout(&app).resolved(image));
    assert!(!layout(&app).resolved(large));
    assert!(layout(&app).incomplete());
    assert!(
        app.preview.markdown.images.is_empty(),
        "空闲排版不得启动图片读取或下载"
    );
    assert!(app.preview.markdown.urls.is_empty());
    assert!(!app.preview.markdown.catch_up.pending);
    assert!(
        app.markdown_idle_tick(clock + Duration::from_secs(5))
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tab_cache_keeps_idle_results_but_never_reuses_an_old_idle_permit() {
    let (mut app, dir) = open_idle_text("md-idle-cache-permit", &document());
    let first = app.editor.active().unwrap().id;
    let waiting = layout(&app).unresolved.clone();
    let mut clock = Instant::now();
    idle_once(&mut app, &mut clock);
    let prepared = waiting
        .iter()
        .enumerate()
        .find_map(|(i, &was_waiting)| (was_waiting && layout(&app).resolved(i)).then_some(i))
        .unwrap();
    let kept = Arc::clone(&layout(&app).blocks[prepared].block);
    let remaining = layout(&app).remaining();
    grant_idle(&mut app, &mut clock);
    let second = dir.join("SECOND-IDLE.md");
    std::fs::write(&second, document()).unwrap();
    app.open_path(&second);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle_window(&mut app);
    let second_remaining = layout(&app).remaining();
    draw_once(&mut app);
    assert_eq!(layout(&app).remaining(), second_remaining);
    app.activate_tab(app.editor.index_of(first).unwrap());
    app.advance_markdown();
    settle_window(&mut app);
    assert_eq!(layout(&app).remaining(), remaining);
    assert!(Arc::ptr_eq(&kept, &layout(&app).blocks[prepared].block));
    assert!(!app.preview.markdown.catch_up.pending);

    grant_idle(&mut app, &mut clock);
    let mut laid = app.preview.markdown.layout.take().unwrap();
    laid.source = laid.source.wrapping_add(1);
    assert!(
        app.take_markdown_idle(&laid).is_none(),
        "解析换代后不能消费旧许可"
    );
    app.preview.markdown.layout = Some(laid);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn measuring_idle_blocks_above_the_viewport_keeps_the_reading_position() {
    let (mut app, dir) = open_idle_text("md-idle-reading-position", &document());
    let block = layout(&app).blocks.len() / 2;
    let below = layout(&app).tops[block + 20] + layout(&app).pad;
    app.scroll_markdown_to(below);
    settle_window(&mut app);
    let mut clock = Instant::now();
    // 先记录较下方的位置，再显式向上滚动，让预排优先选择视口上方。
    assert!(app.markdown_idle_tick(clock).is_some());
    let top = layout(&app).tops[block] + layout(&app).pad + 3.0;
    app.preview.markdown.idle.interrupt(clock);
    app.scroll_markdown_to(top);
    settle_window(&mut app);
    let waiting = layout(&app).unresolved.clone();
    let before = layout(&app).tops[block] + layout(&app).pad - app.preview.markdown.scroll();
    let near = layout(&app).near.clone().unwrap();
    let scroll = app.preview.markdown.scroll();
    let source_line = app.editor.active().unwrap().scroll_line;
    idle_once(&mut app, &mut clock);
    assert!(
        waiting[..block]
            .iter()
            .enumerate()
            .any(|(i, &waiting)| { waiting && layout(&app).resolved(i) }),
        "这次预排应完成视口上方的未测块"
    );
    let after = layout(&app).tops[block] + layout(&app).pad - app.preview.markdown.scroll();
    assert!(
        (after - before).abs() < 1.0,
        "上方预排不能挤走正在阅读的内容"
    );
    assert_eq!(app.editor.active().unwrap().scroll_line, source_line);
    let shifted = layout(&app).near.as_ref().unwrap();
    let delta = app.preview.markdown.scroll() - scroll;
    assert!((shifted.rows.0 - near.rows.0 - delta).abs() < 1.0);
    assert!((shifted.rows.1 - near.rows.1 - delta).abs() < 1.0);
    assert_eq!(shifted.blocks, near.blocks);
    assert!(!layout(&app).pending());
    assert!(!app.preview.markdown.catch_up.pending);
    let remaining = layout(&app).remaining();
    for _ in 0..3 {
        draw_once(&mut app);
        assert_eq!(layout(&app).remaining(), remaining);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        let top = layout(&app).tops[block] + layout(&app).pad - app.preview.markdown.scroll();
        assert!((top - before).abs() < 1.0);
        assert_eq!(app.editor.active().unwrap().scroll_line, source_line);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn full_preview_jumps_keep_visible_text_still_while_the_window_finishes() {
    for minimap in [false, true] {
        let (mut app, dir) = open_idle_text(
            &format!("md-offscreen-jump-{}", if minimap { "map" } else { "bar" }),
            &document(),
        );
        app.config.markdown_minimap = Some(true);
        app.config.minimap_mode = Some(winc_config::MinimapMode::Fit);
        app.set_preview_mode(PreviewMode::Preview);
        settle_window(&mut app);
        assert!(app.layout.markdown_minimap.w > 0.0);
        // 使用真实入口跳到尚未测量的远处，然后强制每帧让出，检查中间帧而非仅最终结果。
        app.preview.markdown.catch_up.budget = Some(Duration::ZERO);
        if minimap {
            let map = app.layout.markdown_minimap;
            app.press_markdown_minimap(map.y + map.h * 0.65);
        } else {
            let track = app.layout.markdown_scrollbar(app.preview.markdown.area);
            let thumb = crate::layout::scrollbar_thumb(
                track,
                app.preview.markdown.scroll(),
                app.preview.markdown.height,
            )
            .unwrap();
            let x = thumb.x + thumb.w / 2.0;
            app.on_mouse_move(x, thumb.y + thumb.h / 2.0);
            app.on_mouse_down(MouseButton::Left);
            assert!(matches!(
                app.pointer.drag,
                crate::app::Drag::Scrollbar {
                    bar: Scrollbar::Markdown,
                    ..
                }
            ));
            app.on_mouse_move(x, track.y + track.h * 0.65);
        }
        app.on_mouse_up(MouseButton::Left);
        assert!(app.preview.markdown.scroll() > app.preview.markdown.area.h * 3.0);
        let mut held: Option<(usize, f32)> = None;
        let mut frames = 0;
        for _ in 0..160 {
            draw_once(&mut app);
            let laid = layout(&app);
            let scroll = app.preview.markdown.scroll();
            if let Some((source, before)) = held {
                let (_, y, _) = laid
                    .caret_point(source)
                    .expect("已呈现的阅读文字不能在后续补排中被释放");
                assert!(
                    (y - scroll - before).abs() < 1.0,
                    "跳转后的文字随补排抖动：minimap={minimap}, frame={frames}, before={before}, now={}",
                    y - scroll
                );
                frames += 1;
            } else {
                let top = scroll - laid.pad;
                held = laid
                    .blocks_in(top, top + app.preview.markdown.area.h)
                    .filter(|&i| laid.resolved(i))
                    .find_map(|i| {
                        let source = laid.ranges[i].start;
                        let (_, y, _) = laid.caret_point(source)?;
                        (y >= scroll && y < scroll + app.preview.markdown.area.h)
                            .then_some((source, y - scroll))
                    });
            }
            if !laid.pending() && !app.preview.markdown.catch_up.pending {
                break;
            }
        }
        assert!(held.is_some() && frames > 0);
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        assert!(layout(&app).incomplete());
        let (source, before) = held.unwrap();
        let mut clock = Instant::now();
        idle_once(&mut app, &mut clock);
        let (_, y, _) = layout(&app).caret_point(source).unwrap();
        assert!((y - app.preview.markdown.scroll() - before).abs() < 1.0);
        assert!(!app.preview.markdown.catch_up.pending);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn idle_batches_share_the_budget_and_stop_after_bounded_work() {
    let (mut app, dir) = open_idle_text("md-idle-batch", &document());
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    for (batch, expected) in [
        (
            Batch {
                budget: Duration::from_secs(60),
                ..IDLE
            },
            64,
        ),
        (
            Batch {
                budget: Duration::from_secs(60),
                ..INTERACTIVE
            },
            8,
        ),
        (
            Batch {
                budget: Duration::ZERO,
                ..IDLE
            },
            1,
        ),
    ] {
        let before = layout(&app).remaining();
        let mut laid = app.preview.markdown.layout.take().unwrap();
        let mut renderer = app.frame.renderer.take().unwrap();
        assert!(renderer.draw(|frame| {
            assert!(laid.resume_idle(&mut app, frame, &parsed, None, batch, false));
        }));
        app.frame.renderer = Some(renderer);
        app.preview.markdown.layout = Some(laid);
        assert_eq!(before - layout(&app).remaining(), expected);
        assert!(layout(&app).incomplete());
        assert!(!layout(&app).pending());
        assert!(!app.preview.markdown.catch_up.pending);
        let remaining = layout(&app).remaining();
        draw_once(&mut app);
        assert_eq!(layout(&app).remaining(), remaining);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
