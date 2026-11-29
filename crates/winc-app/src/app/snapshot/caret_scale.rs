//! 输入光标在实际物理像素上的宽度：系统缩放、界面缩放、移动动画和输入法共用稳定的笔画。

use std::sync::LazyLock;

use winc_config::SmoothCaret;
use winc_editor::PreviewMode;

use super::*;
use crate::app::animation::CARET_MOVE;

// 所有测试共用一份只读测试主题，保持差分可见，不修改应用共享的原始主题。
static CARET_PALETTE: LazyLock<Palette> = LazyLock::new(|| Palette {
    caret: Color::hex(0xff00ff),
    ..*Palette::for_dark(false)
});

const TEXT: &str = "abcdefghijklmnopqrstuvwxyz";
// 系统缩放、界面缩放百分比、2 逻辑像素笔画对应的整物理像素宽度。
const SCALES: [(f32, u16, usize); 6] = [
    (1.0, 100, 2),
    (1.25, 100, 3),
    (1.5, 100, 3),
    (1.75, 100, 4),
    (2.0, 100, 4),
    (1.25, 110, 3),
];

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.wait_for_markdown();
        paint(app);
    }
}

fn sample(name: &str, text: &str, preview: bool) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join(if preview { "caret.md" } else { "caret.txt" });
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    app.config.ui_animations = Some(true);
    app.config.ui_layout_animations = Some(false);
    app.config.ui_popup_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_caret_enabled = Some(false);
    app.config.smooth_caret_movement = Some(SmoothCaret::Gliding);
    app.focus = Focus::Editor;
    app.window.focused = true;
    // 让差分中的光标与正文、背景均不同，不依赖具体主题的文本色。
    app.palette = Arc::new((*CARET_PALETTE).clone());
    paint(&mut app);
    if preview {
        app.set_preview_mode(PreviewMode::Preview);
        app.start_live_editing();
    }
    settle(&mut app);
    (app, dir)
}

fn scale(app: &mut App, system: f32, zoom: u16) {
    app.frame.renderer =
        Some(Renderer::offscreen(SIZE.0, 520.0, system, app.palette.frame_bg, None, None).unwrap());
    app.config.ui_zoom = (zoom != 100).then_some(zoom);
    app.apply_zoom();
    app.measure_fonts();
    app.motion.caret_motion = None;
    settle(app);
}

/// 读取物理行，避免 `snapshot::pixel` 固定使用 `SCALE=2` 的假设。
fn physical_row(app: &App, row: usize) -> Vec<u32> {
    let image = app.frame.renderer.as_ref().unwrap().image().unwrap();
    assert!(row < image.height as usize);
    let width = image.width as usize;
    image.pixels[row * width..(row + 1) * width].to_vec()
}

/// 比较光标亮灭帧的实际像素；文字与输入法锚点不能随笔画像素对齐而移动。
fn check_width(app: &mut App, expected: usize, context: &str) {
    let anchor = app.ime.cursor.expect("输入法锚点存在");
    assert_eq!(anchor.w, 2.0, "逻辑锚点保留原宽度：{context}");
    let scale = app.frame.renderer.as_ref().unwrap().scale_factor();
    let row = ((anchor.y + anchor.h / 2.0) * scale).floor() as usize;
    app.blink.visible = false;
    paint(app);
    assert_eq!(app.ime.cursor, Some(anchor), "熄灭时锚点不漂：{context}");
    let dark = physical_row(app, row);
    app.blink.visible = true;
    paint(app);
    assert_eq!(app.ime.cursor, Some(anchor), "亮起时锚点不漂：{context}");
    let lit = physical_row(app, row);
    let changed: Vec<_> = lit
        .iter()
        .zip(&dark)
        .enumerate()
        .filter_map(|(x, (on, off))| (on != off).then_some(x))
        .collect();
    assert_eq!(changed.len(), expected, "{context}: {changed:?}");
    assert_eq!(
        changed.last().unwrap() - changed[0] + 1,
        expected,
        "{context}"
    );
    assert!(
        changed.iter().all(|&x| near(lit[x], app.palette.caret)),
        "笔画中间行应覆盖完整像素：{context}"
    );
}

#[test]
fn source_and_markdown_carets_keep_the_same_pixel_width_at_fractional_scales() {
    for preview in [false, true] {
        let (mut app, dir) = sample(
            if preview {
                "caret-scale-preview"
            } else {
                "caret-scale-source"
            },
            TEXT,
            preview,
        );
        for (system, zoom, width) in SCALES {
            app.ime.preedit.clear();
            app.ime.preedit_cursor = None;
            app.config.smooth_caret_enabled = Some(false);
            app.panels.sidebar.width = 260.0;
            scale(&mut app, system, zoom);
            // 首、中、尾的字缝，以及移动分隔线后的横坐标都必须保持相同粗细。
            // 后四个位置逐逻辑像素平移，旧代码会在 125%/175% 时交替得到不同宽度。
            for (pos, sidebar) in [
                (0, 260.0),
                (13, 260.0),
                (26, 260.0),
                (13, 261.0),
                (13, 262.0),
                (13, 263.0),
            ] {
                app.panels.sidebar.width = sidebar;
                app.select(pos, pos);
                settle(&mut app);
                check_width(
                    &mut app,
                    width,
                    &format!(
                        "preview={preview}, scale={system}, zoom={zoom}, pos={pos}, sidebar={sidebar}"
                    ),
                );
            }

            // 动画在同一行半途时也不能因为亚像素横坐标改变粗细；候选框仍对齐最终输入位置。
            app.panels.sidebar.width = 260.0;
            app.config.smooth_caret_enabled = Some(true);
            app.select(0, 0);
            paint(&mut app);
            app.motion.caret_motion.as_mut().unwrap().freeze(CARET_MOVE);
            paint(&mut app);
            for pos in [13, 26] {
                app.select(pos, pos);
                paint(&mut app);
                app.motion
                    .caret_motion
                    .as_mut()
                    .unwrap()
                    .freeze(CARET_MOVE / 2);
                check_width(
                    &mut app,
                    width,
                    &format!("animated preview={preview}, scale={system}, zoom={zoom}, pos={pos}"),
                );
                app.motion.caret_motion.as_mut().unwrap().freeze(CARET_MOVE);
                paint(&mut app);
            }

            // 普通文本的覆盖式组字、Markdown 正文的行内组字，都只改变绘制而不改原文。
            app.config.smooth_caret_enabled = Some(false);
            for (pos, cursor) in [(0, 1), (26, 2)] {
                app.select(pos, pos);
                app.ime.preedit = "xy".into();
                app.ime.preedit_cursor = Some(cursor);
                settle(&mut app);
                assert!(app.motion.caret_motion.is_none());
                check_width(
                    &mut app,
                    width,
                    &format!("IME preview={preview}, scale={system}, zoom={zoom}, pos={pos}"),
                );
            }
            assert_eq!(
                app.editor
                    .active()
                    .unwrap()
                    .text()
                    .rope()
                    .unwrap()
                    .to_string(),
                TEXT
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn markdown_code_composition_uses_the_same_pixel_aligned_caret() {
    let source = format!("```text\n{TEXT}\n```\n");
    let (mut app, dir) = sample("caret-scale-preview-code-ime", &source, true);
    let base = source.find(TEXT).unwrap();
    for (system, zoom, width) in SCALES {
        scale(&mut app, system, zoom);
        for pos in [base, base + TEXT.len()] {
            app.select(pos, pos);
            app.ime.preedit = "xy".into();
            app.ime.preedit_cursor = Some(2);
            settle(&mut app);
            check_width(
                &mut app,
                width,
                &format!("code IME scale={system}, zoom={zoom}, pos={pos}"),
            );
        }
        assert_eq!(
            app.editor
                .active()
                .unwrap()
                .text()
                .rope()
                .unwrap()
                .to_string(),
            source
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
