//! 可编辑预览复用输入光标动画，输入法位置与绘制插值分开。

use std::time::Duration;

use winc_config::SmoothCaret;

use super::*;
use crate::app::animation::{CARET_MOVE, ease};

const TEXT: &str = "aaaa\n\nbbbb\n\ncccc\n\ndddd\n";

fn animated_preview(name: &str, text: &str) -> (App, PathBuf) {
    let (mut app, dir) = live_doc(name, text);
    // 界面动画总开关和预览重排分类都关闭时，独立光标动画仍完整播放。
    app.config.ui_animations = Some(false);
    app.config.ui_preview_animations = Some(false);
    app.config.smooth_caret_enabled = Some(true);
    app.config.smooth_caret_movement = Some(SmoothCaret::Gliding);
    app.focus = Focus::Editor;
    app.window.focused = true;
    app.blink.visible = true;
    app.start_live_editing();
    app.select(4, 4);
    paint(&mut app);
    (app, dir)
}

fn freeze(app: &mut App, at: Duration) {
    app.motion
        .caret_motion
        .as_mut()
        .expect("有光标动画")
        .freeze(at);
    // 与真实重绘循环一致，先收尾界面过渡；总开关关闭不能清除独立光标。
    app.settle_animations();
    paint(app);
}

fn probe(rect: Rect) -> (f32, f32) {
    (rect.x.round(), rect.y + rect.h / 2.0)
}

#[test]
fn editable_preview_caret_glides_but_ime_anchor_stays_at_the_input_position() {
    let (mut app, dir) = animated_preview("md-caret-glide", TEXT);
    let start = app.ime.cursor.unwrap();
    let end = TEXT.len() - 1;
    app.select(end, end);
    paint(&mut app);
    let target = app.ime.cursor.unwrap();
    assert!(target.y > start.y + start.h * 2.0);

    freeze(&mut app, Duration::ZERO);
    assert_eq!(app.ime.cursor, Some(target));
    assert!(near(pixel(&app, probe(start)), app.palette.caret));
    assert!(!near(pixel(&app, probe(target)), app.palette.caret));
    assert!(app.animating());

    freeze(&mut app, CARET_MOVE / 2);
    let progress = ease(SmoothCaret::Gliding, 0.5);
    let middle = Rect::new(
        start.x + (target.x - start.x) * progress,
        start.y + (target.y - start.y) * progress,
        target.w,
        target.h,
    );
    assert_eq!(app.ime.cursor, Some(target));
    assert!(near(pixel(&app, probe(middle)), app.palette.caret));

    freeze(&mut app, CARET_MOVE);
    assert!(near(pixel(&app, probe(target)), app.palette.caret));
    assert!(!app.animating());

    // 实际输入同样移动光标，文档和输入法位置当帧更新，只有竖线进行插值。
    app.run(winc_editor::Command::Insert("xyz".into()));
    paint(&mut app);
    assert_eq!(doc_text(&app), TEXT.replace("dddd", "ddddxyz"));
    assert!(app.ime.cursor.unwrap().x > target.x);
    assert!(app.motion.caret_motion.is_some());
    assert!(app.animating());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_caret_switches_selection_and_ime_stop_motion_immediately() {
    for reason in ["switch", "selection", "ime", "multiple"] {
        let (mut app, dir) = animated_preview("md-caret-static", TEXT);
        let end = TEXT.len() - 1;
        app.select(end, end);
        paint(&mut app);
        freeze(&mut app, CARET_MOVE / 2);
        match reason {
            "switch" => app.config.smooth_caret_enabled = Some(false),
            "selection" => app.select(4, end),
            "ime" => app.ime.preedit = "输入".into(),
            "multiple" => assert!(app.toggle_cursor(4)),
            _ => unreachable!(),
        }
        paint(&mut app);
        assert!(app.motion.caret_motion.is_none(), "{reason}");
        assert!(app.ime.cursor.is_some(), "{reason}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn preview_scroll_and_focus_changes_do_not_leave_a_trailing_caret() {
    let text = (0..80).map(|i| format!("line {i}\n\n")).collect::<String>();
    let (mut app, dir) = animated_preview("md-caret-scroll", &text);
    let at = text.find("line 5").unwrap() + "line 5".len();
    app.select(at, at);
    paint(&mut app);
    freeze(&mut app, CARET_MOVE);
    let before = app.ime.cursor.unwrap();
    app.preview.markdown.scroll_to(15.0);
    paint(&mut app);
    let scrolled = app.ime.cursor.unwrap();
    assert!(scrolled.y < before.y);
    assert!(near(pixel(&app, probe(scrolled)), app.palette.caret));
    assert!(!app.animating());

    app.focus = Focus::Terminal;
    // paint 是离屏绘制；真实 redraw 会在绘制前清除上一帧的输入法锚点。
    app.ime.cursor = None;
    paint(&mut app);
    assert!(app.motion.caret_motion.is_none());
    assert!(app.ime.cursor.is_none());
    app.focus = Focus::Editor;
    paint(&mut app);
    assert!(!app.animating());
    app.preview.markdown.scroll_to(500.0);
    paint(&mut app);
    assert!(app.motion.caret_motion.is_none(), "滚出视野后释放动画");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_preview_preserves_the_source_caret_motion_and_mode_changes_reset_it() {
    let (mut app, dir) = animated_preview("md-caret-split", TEXT);
    app.set_preview_mode(PreviewMode::Split);
    assert!(app.motion.caret_motion.is_none());
    paint(&mut app);
    app.select(TEXT.len() - 1, TEXT.len() - 1);
    paint(&mut app);
    assert!(
        app.motion.caret_motion.is_some(),
        "右侧只读预览不能清除源码光标动画"
    );
    freeze(&mut app, CARET_MOVE / 2);
    assert!(app.animating());
    app.set_preview_mode(PreviewMode::Preview);
    assert!(app.motion.caret_motion.is_none());
    paint(&mut app);
    assert!(!app.animating(), "首次进入新坐标系直接到位");
    let _ = std::fs::remove_dir_all(&dir);
}
