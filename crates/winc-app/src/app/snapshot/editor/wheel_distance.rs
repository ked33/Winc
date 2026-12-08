//! 滚轮每格距离独立于触控板像素输入、字号缩放及动画时长。

use std::time::Duration;

use super::*;
use crate::app::animation::ease_out;
use crate::app::scroll::ScrollTarget;
use winc_editor::PreviewMode;
use winit::event::TouchPhase;
use winit::keyboard::ModifiersState;

fn document(name: &str, markdown: bool, preview: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join(if markdown { "scroll.md" } else { "scroll.txt" });
    let text: String = (0..160)
        .map(|i| format!("Paragraph {i}: wheel scroll distance.\n\n"))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    if markdown {
        app.set_preview_mode(if preview {
            PreviewMode::Preview
        } else {
            PreviewMode::Source
        });
        for _ in 0..4 {
            app.wait_for_markdown();
            paint(&mut app);
        }
    }
    let area = if preview {
        app.preview.markdown.area
    } else {
        app.layout.text
    };
    app.pointer.mouse = (area.x + 40.0, area.y + 40.0);
    (app, dir)
}

fn pixels(app: &App, preview: bool) -> f64 {
    if preview {
        f64::from(app.preview.markdown.scroll())
    } else {
        app.editor.active().unwrap().scroll_line * f64::from(app.fonts.line_height)
    }
}

fn reset(app: &mut App, preview: bool) {
    if preview {
        app.scroll_markdown_to(0.0);
    } else {
        app.set_active_scroll(0.0);
    }
}

#[test]
fn one_notch_scales_the_distance_in_text_and_both_markdown_modes() {
    for (name, markdown, preview) in [
        ("wheel-distance-text", false, false),
        ("wheel-distance-source", true, false),
        ("wheel-distance-preview", true, true),
    ] {
        let (mut app, dir) = document(name, markdown, preview);
        let notch = f64::from(app.wheel_step().1);
        assert!(notch > 0.0);
        for percent in [None, Some(50), Some(100), Some(200)] {
            app.config.wheel_scroll_distance = percent;
            reset(&mut app, preview);
            app.on_wheel(MouseScrollDelta::LineDelta(0.0, -1.0));
            let expected = notch * f64::from(percent.unwrap_or(100)) / 100.0;
            let actual = pixels(&app, preview);
            assert!(
                (actual - expected).abs() < 0.01,
                "{name}: {actual} / {expected}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn pixel_input_keeps_its_physical_distance_at_every_wheel_setting() {
    for (name, markdown, preview) in [
        ("wheel-pixels-text", false, false),
        ("wheel-pixels-preview", true, true),
    ] {
        let (mut app, dir) = document(name, markdown, preview);
        for percent in [50, 100, 200] {
            app.config.wheel_scroll_distance = Some(percent);
            reset(&mut app, preview);
            app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                0.0, -80.0,
            )));
            let expected = 80.0 / f64::from(SCALE);
            assert!((pixels(&app, preview) - expected).abs() < 0.01);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn wheel_distance_does_not_scale_lists_or_other_viewers() {
    let (mut app, dir) = document("wheel-distance-scope", false, false);
    app.config.wheel_scroll_distance = Some(200);
    for target in [
        ScrollTarget::Tree,
        ScrollTarget::Terminal,
        ScrollTarget::Popup,
        ScrollTarget::Settings,
        ScrollTarget::Pdf,
        ScrollTarget::Picture,
        ScrollTarget::Table,
    ] {
        assert_eq!(app.wheel_distance_factor(target), 1.0, "{target:?}");
    }
    let target = ScrollTarget::Editor(app.editor.active().unwrap().id);
    assert_eq!(app.wheel_distance_factor(target), 2.0);
    app.hits.suggest_card = Some(app.layout.text);
    assert_eq!(app.wheel_distance_factor(target), 1.0);
    app.hits.suggest_card = None;

    app.config.markdown_toc = Some(true);
    let list = &mut app.preview.markdown.toc_list;
    list.card = app.layout.text;
    list.rows = 3;
    list.total = 20;
    list.row = 20.0;
    assert_eq!(app.wheel_distance_factor(ScrollTarget::Markdown), 1.0);
    app.preview.markdown.toc_list.rows = 20;
    assert_eq!(app.wheel_distance_factor(ScrollTarget::Markdown), 2.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_wheel_still_changes_font_size_by_one() {
    let (mut app, dir) = document("wheel-distance-font", false, false);
    app.config.wheel_scroll_distance = Some(300);
    app.pointer.modifiers = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    let size = ViewFonts::of(&app.config).code;
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, 1.0), TouchPhase::Moved);
    assert_eq!(ViewFonts::of(&app.config).code, size + 1.0);
    assert_eq!(app.editor.active().unwrap().scroll_line, 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn different_distances_finish_in_the_same_animation_duration() {
    const LENGTH: Duration = Duration::from_millis(100);
    let (mut app, dir) = document("wheel-distance-duration", false, false);
    for percent in [50, 100, 200] {
        app.config.wheel_scroll_distance = Some(percent);
        reset(&mut app, false);
        app.on_wheel(MouseScrollDelta::LineDelta(0.0, -1.0));
        let distance = pixels(&app, false) as f32;
        reset(&mut app, false);
        app.start_wheel_glide((0.0, -distance));
        app.scroll
            .wheel
            .glide
            .as_mut()
            .unwrap()
            .freeze(LENGTH, LENGTH / 2);
        app.advance_wheel_glide();
        assert!((pixels(&app, false) - f64::from(distance * ease_out(0.5))).abs() < 0.01);
        app.scroll
            .wheel
            .glide
            .as_mut()
            .unwrap()
            .freeze(LENGTH, LENGTH);
        app.advance_wheel_glide();
        assert!((pixels(&app, false) - f64::from(distance)).abs() < 0.01);
        assert!(app.scroll.wheel.glide.is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Alt 加速需显式开启，叠加每格距离，但不会放大触控板像素位移。
#[test]
fn alt_wheel_acceleration_defaults_off_and_only_scales_notches() {
    for (name, markdown, preview) in [
        ("alt-wheel-text", false, false),
        ("alt-wheel-preview", true, true),
    ] {
        let (mut app, dir) = document(name, markdown, preview);
        let notch = f64::from(app.wheel_step().1);
        for enabled in [None, Some(false), Some(true)] {
            for alt in [false, true] {
                app.config.alt_wheel_acceleration = enabled;
                app.config.wheel_scroll_distance = Some(150);
                app.pointer.modifiers = if alt {
                    ModifiersState::ALT
                } else {
                    ModifiersState::empty()
                };
                reset(&mut app, preview);
                app.on_wheel(MouseScrollDelta::LineDelta(0.0, -1.0));
                let acceleration = if enabled == Some(true) && alt {
                    5.0
                } else {
                    1.0
                };
                let expected = notch * 1.5 * acceleration;
                assert!(
                    (pixels(&app, preview) - expected).abs() < 0.01,
                    "{name}: {enabled:?}, {alt}"
                );
                reset(&mut app, preview);
                app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                    0.0, -80.0,
                )));
                assert!((pixels(&app, preview) - 80.0 / f64::from(SCALE)).abs() < 0.01);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
