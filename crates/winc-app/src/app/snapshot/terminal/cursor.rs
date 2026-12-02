//! 终端光标的绘制与闪烁测试：形状和高度、设置与程序指定的优先级、不闪烁时不唤醒。

use super::*;

#[test]
fn terminal_cursors_fit_the_font_box_when_rows_have_extra_spacing() {
    use winc_config::CursorStyle;

    let mut app = blank_app(false);
    let (ascent, descent) = (app.metrics.terminal.ascent, app.metrics.terminal.descent);
    let line_height = (ascent + descent).ceil() + 12.0;
    app.fonts.terminal_line_height = line_height;
    app.config.terminal_cursor_blinking = Some(false);
    show_terminal(&mut app, "");
    let (_, y) = app.terminal_origin();
    let grid = app.terminal_grid();
    let baseline = (y + (line_height - (ascent + descent)) / 2.0 + ascent).round();
    let top = (baseline - ascent).round();
    let bottom = (baseline + descent).round();
    let center_x = grid.x + app.metrics.terminal_cell / 2.0;

    for (style, focus, x, first_ink) in [
        (CursorStyle::Line, Focus::Terminal, grid.x + 1.0, top),
        (CursorStyle::Block, Focus::Terminal, center_x, top),
        (
            CursorStyle::Underline,
            Focus::Terminal,
            center_x,
            bottom - 2.0,
        ),
        (CursorStyle::Block, Focus::Editor, grid.x + 0.5, top),
    ] {
        app.config.terminal_cursor_style = Some(style);
        app.focus = focus;
        paint(&mut app);
        for offset in 0..(line_height * SCALE) as usize {
            let row = y + (offset as f32 + 0.5) / SCALE;
            assert_eq!(
                near(pixel(&app, (x, row)), app.palette.caret),
                (first_ink..bottom).contains(&row),
                "{style:?} {focus:?} y={row}"
            );
        }
    }
}

#[test]
fn an_open_terminal_uses_cursor_settings_until_the_program_overrides_them() {
    let mut app = blank_app(false);
    let mut term = show_terminal(&mut app, "");
    app.blink.visible = true;
    let center = cell_center(&app, 0, 0);
    let left = (app.terminal_grid().x + 1.0, center.1);
    let cursor_at = |app: &App, point| near(pixel(app, point), app.palette.caret);
    paint(&mut app);
    assert!(cursor_at(&app, center));

    let mut config = app.config.clone();
    config.terminal_cursor_style = Some(winc_config::CursorStyle::Line);
    config.terminal_cursor_blinking = Some(false);
    app.clear_frame_dirty();
    app.adopt_config(config);
    assert!(app.frame_dirty());
    app.blink.visible = false;
    paint(&mut app);
    assert!(cursor_at(&app, left));
    assert!(!cursor_at(&app, center));

    let mut feed = |app: &mut App, bytes: &[u8]| {
        term.feed(bytes);
        let tab = app.terminal.tab().unwrap().id;
        app.terminal_message(FromHelper::Frame {
            tab,
            frame: term.take_frame().unwrap(),
        });
        paint(app);
    };
    feed(&mut app, b"\x1b[1 q");
    assert!(!cursor_at(&app, left));
    assert!(!cursor_at(&app, center));
    app.blink.visible = true;
    paint(&mut app);
    assert!(cursor_at(&app, center));
    feed(&mut app, b"\x1b[0 q");
    assert!(cursor_at(&app, left));
    assert!(!cursor_at(&app, center));
}

#[test]
fn a_steady_terminal_cursor_does_not_wake_up_to_blink() {
    let mut app = blank_app(false);
    let mut term = show_terminal(&mut app, "");
    app.window.focused = true;
    let blinks = |app: &mut App| {
        app.reset_blink();
        app.tick()
            .is_some_and(|wake| wake <= Instant::now() + BLINK)
    };
    assert!(blinks(&mut app));

    // 编辑器的闪烁设置不影响终端。
    app.config.cursor_blinking = Some(false);
    assert!(blinks(&mut app));

    // 设置为不闪烁：光标一直亮着，不为闪烁醒来。
    app.config.terminal_cursor_blinking = Some(false);
    assert!(!blinks(&mut app));
    assert!(app.blink.visible);

    // 程序的指定优先于设置：闪烁方块照常唤醒，取消指定后回到设置。
    let mut feed = |app: &mut App, bytes: &[u8]| {
        term.feed(bytes);
        let tab = app.terminal.tab().unwrap().id;
        app.terminal_message(FromHelper::Frame {
            tab,
            frame: term.take_frame().unwrap(),
        });
    };
    feed(&mut app, b"\x1b[1 q");
    assert!(blinks(&mut app));
    feed(&mut app, b"\x1b[0 q");
    assert!(!blinks(&mut app));
}
