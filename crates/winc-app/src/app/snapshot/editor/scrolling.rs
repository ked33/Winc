//! 编辑区滚动与焦点的测试：平滑滚动途中点击的落点，以及窗口未获得焦点时按键恢复光标。

use super::*;
use crate::app::Clock;
use crate::app::animation::SCROLL_GLIDE;
use crate::app::scroll::ScrollGlide;
use crate::app::scroll::curve::{CubicBezier, CurveStyle};

/// 打开一个 480 行的文件并绘制一帧，返回界面与目录。
///
/// 文件内容是同构的：60 个 8 行的小函数，第 `i` 个从第 `i * 8` 行开始，每行都短于一屏的宽度。
/// 期望的行号可由序号直接算出；480 行远超一屏高度，跳转需要滚过若干屏才能到达。
fn long_file(name: &str) -> (App, PathBuf) {
    let dir = search_folder(name);
    let mut src = String::new();
    for i in 0..60 {
        src.push_str(&format!(
            "fn item_{i}(config: &Config) -> usize {{\n    if config.enabled {{\n        config.value + {i}\n    }} else {{\n        0\n    }}\n}}\n\n"
        ));
    }
    std::fs::write(dir.join("src/long.rs"), src).unwrap();
    let mut app = app_with(&dir, false);
    app.open_path(&dir.join("src/long.rs"));
    paint(&mut app);
    (app, dir)
}

fn scroll(app: &App) -> f64 {
    app.editor.active().unwrap().scroll_line
}

#[test]
fn document_edge_shortcuts_scroll_without_moving_the_source_selection() {
    use crate::keymap::{KeyCode, Mods, Stroke};

    use_vscode_keys();
    let (mut app, dir) = long_file("document-edge-shortcuts");
    app.select(35, 45);
    let doc = app.editor.active().unwrap();
    let (id, revision, selection, x) = (doc.id, doc.revision, doc.selection, doc.scroll_x);
    assert!(app.max_scroll_line() > 0.0);

    for (key, bottom) in [(KeyCode::PageDown, true), (KeyCode::PageUp, false)] {
        assert!(app.on_shortcut(Stroke {
            key,
            mods: Mods::CTRL
        }));
        paint(&mut app);
        let expected = if bottom { app.max_scroll_line() } else { 0.0 };
        assert_eq!(scroll(&app), expected);
        let doc = app.editor.active().unwrap();
        assert_eq!(
            (doc.id, doc.revision, doc.selection, doc.scroll_x),
            (id, revision, selection, x)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 切换标签的跳转直接到达目标：跳转时开始的平滑滚动被取消；留在同一标签时保留。
#[test]
fn opening_another_tab_does_not_glide() {
    fn jump(app: &mut App) {
        app.scroll.glide = Some(ScrollGlide::frozen(
            app.editor.active().unwrap().id,
            0.0,
            100.0,
            // CurveStyle::Impulse,
            CurveStyle::jump(),
            app.fonts.line_height,
            SCROLL_GLIDE,
            SCROLL_GLIDE / 2,
        ));
    }
    let (mut app, dir) = long_file("scroll-glide-tab");
    app.config.smooth_scrolling = Some(true);
    std::fs::write(dir.join("src/other.rs"), "fn other() {}\n").unwrap();

    app.open_path_then(&dir.join("src/long.rs"), jump);
    assert!(app.scroll.glide.is_some());

    app.open_path_then(&dir.join("src/other.rs"), jump);
    assert_eq!(app.editor.active().unwrap().name(), "other.rs");
    paint(&mut app);
    assert!(app.scroll.glide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn far_jumps_glide_and_near_ones_do_not() {
    let (mut app, dir) = long_file("scroll-glide");
    app.config.smooth_scrolling = Some(true);

    // 跳转到第 200 行（居中）：距离超过一屏，滚动需要一段动画。
    // 没有窗口时不做动画，滚动位置直接等于目标。
    app.scroll_to_line(200, 0.5, false);
    assert!(app.scroll.glide.is_none());
    let target = scroll(&app);

    // 平滑滚动进行到一半：绘制的帧位于中间位置，绘制后恢复为目标，计算始终按目标进行。
    app.scroll.glide = Some(ScrollGlide::frozen(
        app.editor.active().unwrap().id,
        0.0,
        target,
        // CurveStyle::Impulse,
        CurveStyle::jump(),
        app.fonts.line_height,
        SCROLL_GLIDE,
        SCROLL_GLIDE / 2,
    ));
    let frame = app.begin_scroll_frame();
    let drawn = scroll(&app);
    assert!(drawn > 0.0 && drawn < target, "{drawn} / {target}");
    app.end_scroll_frame(frame);
    assert_eq!(scroll(&app), target);
    assert!(app.animating());

    // 滚轮事件中止平滑滚动：滚动位置停在屏幕上显示的位置，再加上这一格的距离，不跳到目标。
    let shown = app.scroll.glide.as_ref().unwrap().shown(target);
    let text = app.layout.text;
    app.on_mouse_move(text.x + 40.0, text.y + 40.0);
    let notch = f64::from(app.wheel_step().1 / app.fonts.line_height);
    app.on_wheel(winit::event::MouseScrollDelta::LineDelta(0.0, -1.0));
    assert!(app.scroll.glide.is_none());
    assert!(
        (scroll(&app) - (shown + notch)).abs() < 1e-6,
        "{} / {shown}",
        scroll(&app)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn find_centres_both_far_and_near_matches() {
    let (mut app, dir) = long_file("find-centre");
    app.open_search(false);
    app.edit_field(|f| f.insert("item_40"));
    paint(&mut app);
    let visible = app.visible_lines() as f64;

    // 远处的匹配（`item_40` 在第 320 行）滚到编辑区正中，而不是刚刚露出的下边缘：按 0.4 到 0.6
    // 的屏内位置断言，留出预览留白与行高的余量。
    app.find_next(false);
    let line = 40 * 8;
    let row = scroll(&app);
    let at = (line as f64 - row) / visible;
    assert!((0.4..0.6).contains(&at), "匹配在 {at} 高处");

    // 匹配已可见时，明确导航仍重新居中：`item_41` 在第 328 行。
    app.edit_field(|f| {
        f.select_all();
        f.insert("item_41")
    });
    app.set_active_scroll((41 * 8) as f64 - visible * 0.2);
    app.find_next(false);
    let at = ((41 * 8) as f64 - scroll(&app)) / visible;
    assert!((0.4..0.6).contains(&at), "可见匹配在 {at} 高处");

    // 首个可见位置设成第 328 行：下一处 `-> usize`（在 `item_41` 的开头）正好贴到编辑区顶部、
    // 被查找条遮住，视为不可见，编辑区向下滚一行使其露出。光标放在上一块（`item_40`）内，
    // 命中位置因此与光标分开。
    let doc = app.editor.active_mut().unwrap();
    doc.scroll_line = (41 * 8) as f64;
    doc.scroll_x = 0.0;
    app.edit_field(|f| {
        f.select_all();
        f.insert("-> usize")
    });
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(doc.text().line_start(40 * 8 + 4));
    app.find_next(false);
    let doc = app.editor.active().unwrap();
    let (found, _) = doc.text().pos_to_line_col(doc.selection.from());
    assert_eq!(found, 41 * 8);
    assert!(scroll(&app) < found as f64 - 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同一个结果的选区没有变化，也必须重新接管滚动并定位。
#[test]
fn a_single_find_match_can_be_revisited_after_scrolling_away() {
    let (mut app, dir) = long_file("find-single-revisit");
    app.open_search(false);
    app.edit_field(|field| field.insert("item_40"));
    paint(&mut app);
    assert_eq!(app.bars.search.matches().len(), 1);
    let selection = app.editor.active().unwrap().selection;
    let target = scroll(&app);
    assert!(target > 200.0);

    for backwards in [false, true, false] {
        app.set_active_scroll(0.0);
        paint(&mut app);
        app.find_next(backwards);
        paint(&mut app);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        assert!((scroll(&app) - target).abs() < 1.0);
        assert_eq!(app.focus, Focus::Search);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn first_line_find_match_gets_space_below_find_and_replace() {
    let dir = sample_folder("find-first-line");
    let path = dir.join("wide.rs");
    std::fs::write(
        &path,
        format!("{}needle\n{}", "x".repeat(240), "line\n".repeat(100)),
    )
    .unwrap();
    let mut app = app_with(&path, false);
    app.open_search(false);
    app.edit_field(|field| field.insert("needle"));
    paint(&mut app);

    for replacing in [false, true, false] {
        if app.bars.find.replace_open != replacing {
            app.press_search_button(crate::layout::SearchButton::Expand);
        }
        app.set_active_scroll(70.0);
        app.find_next(false);
        paint(&mut app);
        assert_eq!(scroll(&app), 0.0);
        assert!(app.layout.text.y >= app.layout.search.bottom() + 4.0);
        assert_eq!(app.layout.gutter.y, app.layout.text.y);
        assert_eq!(app.scroll_track().y, app.layout.text.y);
        if app.layout.minimap.h > 0.0 {
            assert_eq!(app.layout.minimap.y, app.layout.text.y);
        }
        let doc = app.editor.active().unwrap();
        let x = app.layout.text.x + TEXT_PAD + 240.0 * app.metrics.cell - doc.scroll_x;
        assert!(x >= app.layout.text.x && x < app.layout.text.right());
        assert_eq!(
            app.pos_at(x, app.layout.text.y + app.fonts.line_height / 2.0),
            Some(240)
        );
    }
    app.close_search();
    paint(&mut app);
    assert_eq!(app.layout.text.y, app.layout.editor.y);
    assert_eq!(app.layout.gutter.y, app.layout.editor.y);
    assert!(app.bars.find.top_inset.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wrapped_find_match_is_centred_by_its_display_row() {
    let dir = sample_folder("find-wrapped-row");
    let path = dir.join("wrapped.rs");
    std::fs::write(
        &path,
        format!("{}needle{}", "word ".repeat(1800), " tail".repeat(800)),
    )
    .unwrap();
    let mut app = app_with(&path, false);
    app.run_action(crate::keymap::Action::ToggleWordWrap);
    paint(&mut app);
    assert!(app.editor.active().unwrap().is_wrapping());
    app.open_search(false);
    app.edit_field(|field| field.insert("needle"));
    paint(&mut app);
    app.set_active_scroll(0.0);
    app.find_next(false);
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    let row = doc.row_at(doc.selection.from()) as f64;
    let at = (row - doc.scroll_line) / app.visible_lines() as f64;
    assert!((0.4..0.7).contains(&at), "换行后的匹配在 {at} 高处");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn drag_select_keeps_scrolling_while_the_mouse_rests_outside() {
    let (mut app, dir) = long_file("drag-autoscroll");
    // 从第一行开始按住向下拖，鼠标停在编辑区下缘外 60 逻辑像素：开始持续滚动。
    let t = app.layout.text;
    app.on_mouse_move(t.x + 40.0, t.y + 40.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(t.x + 40.0, t.bottom() + 60.0);
    assert!(app.drag_autoscrolling());
    let first = scroll(&app);
    assert!(first > 0.0);

    // 鼠标不动但时间推移（距上次滚动 50 毫秒）：编辑区继续滚动，选区随之向下扩展。
    app.pointer.drag_scrolled_at = Some(std::time::Instant::now() - Duration::from_millis(50));
    app.continue_drag_scroll();
    let second = scroll(&app);
    assert!(second > first, "{first} → {second}");
    let head = app.editor.active().unwrap().selection.head;
    let (line, _) = app.editor.active().unwrap().text().pos_to_line_col(head);
    assert!(line as f64 >= second);

    // 鼠标回到编辑区内时停止滚动。
    app.on_mouse_move(t.x + 40.0, t.y + 100.0);
    assert!(!app.drag_autoscrolling());
    assert!(app.pointer.drag_scrolled_at.is_none());
    app.on_mouse_up(MouseButton::Left);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn selections_dim_without_focus_and_hide_the_current_line() {
    let (mut app, dir) = long_file("selection-focus");
    // 选中第 9 到第 11 行的中间一段：选区跨三行，能与当前行的高亮相区分。
    let doc = app.editor.active_mut().unwrap();
    let a = doc.text().line_start(9) + 4;
    let b = doc.text().line_start(11) + 12;
    doc.selection = winc_core::Selection::new(a, b);
    assert!(app.editor_focused());
    shoot(&mut app, "selection-focused");

    app.focus = Focus::Tree;
    assert!(!app.editor_focused());
    shoot(&mut app, "selection-unfocused");
    app.focus = Focus::Editor;
    app.window.focused = false;
    assert!(!app.editor_focused());
    // 窗口不在前台也按无焦点绘制；无焦点时用淡一层的 `selection_inactive`，当前行不高亮。
    app.window.focused = true;
    let p = &app.palette;
    assert_ne!(p.selection_inactive, p.selection);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：从外部打开文件后窗口持有焦点，但最后收到的焦点事件是失去焦点，按键时不显示光标。
#[test]
fn input_to_an_unfocused_window_brings_back_the_caret() {
    let dir = sample_folder("focus-from-input");
    let path = dir.join("a.txt");
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let mut app = app_with(&path, false);
    // 焦点在别处或窗口不在前台时，编辑区按无焦点绘制（选区变淡、当前行不高亮）。
    app.focus = Focus::Tree;
    app.window.focused = true;
    assert!(!app.editor_focused());
    app.focus = Focus::Editor;
    app.window.focused = false;
    assert!(!app.editor_focused());
    app.notice_focus_from_input();
    assert!(app.window.focused && app.editor_focused());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 触控板的滚动只按位移较大的方向生效：竖直滚动时附带的少量横向位移不使长行左右移动。
#[test]
fn a_trackpad_scrolls_along_the_dominant_axis_only() {
    use winit::dpi::PhysicalPosition;
    use winit::event::MouseScrollDelta::PixelDelta;

    let dir = sample_folder("wheel-axis");
    let code = format!("let x = \"{}\";\n", "long ".repeat(400)).repeat(300);
    std::fs::write(dir.join("wide.rs"), code).unwrap();
    let mut app = app_with(&dir.join("wide.rs"), false);
    paint(&mut app);
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let at = |app: &App| {
        let doc = app.editor.active().unwrap();
        (doc.scroll_x, doc.scroll_line)
    };

    app.on_wheel(PixelDelta(PhysicalPosition::new(-9.0, -80.0)));
    let (x, line) = at(&app);
    assert!(x == 0.0 && line > 0.0, "{x} {line}");
    app.on_wheel(PixelDelta(PhysicalPosition::new(-80.0, -9.0)));
    assert!(at(&app).0 > 0.0);
    assert_eq!(at(&app).1, line);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mouse_wheel_notch_glides_and_a_trackpad_follows_directly() {
    use winit::dpi::PhysicalPosition;
    use winit::event::MouseScrollDelta::{LineDelta, PixelDelta};

    const LENGTH: Duration = Duration::from_millis(100);
    let dir = sample_folder("wheel-glide");
    let code = "let x = 1;\n".repeat(500);
    std::fs::write(dir.join("long.rs"), code).unwrap();
    let mut app = app_with(&dir.join("long.rs"), false);
    app.config.smooth_scrolling = Some(true);
    paint(&mut app);
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let scroll = |app: &App| app.editor.active().unwrap().scroll_line;
    let lh = app.fonts.line_height;

    // 只有鼠标滚轮的整格滚动使用过渡；不足一格、触控板和终端的滚动立即生效。
    assert!(app.wheel_glides(LineDelta(0.0, -1.0)));
    assert!(!app.wheel_glides(LineDelta(0.0, -0.25)));
    assert!(!app.wheel_glides(PixelDelta(PhysicalPosition::new(0.0, -40.0))));
    app.layout.terminal = text;
    assert!(!app.wheel_glides(LineDelta(0.0, -1.0)));
    app.layout.terminal = cpui_render::Rect::default();

    // 向下滚动 30 行：时钟过半时位于标准 EaseInOut 曲线的对应位置。
    // let progress = CubicBezier::IMPULSE.solve(0.5);
    let progress = CubicBezier::EASE_IN_OUT.solve(0.5);
    frozen_wheel(&mut app, (0.0, -30.0 * lh), LENGTH, LENGTH / 2);
    app.advance_wheel_glide();
    assert!((scroll(&app) - 30.0 * progress).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_some());
    assert!(app.animating());

    // 过渡途中再次滚动：未完成的距离计入新的总距离。
    frozen_wheel(&mut app, (0.0, -10.0 * lh), LENGTH, LENGTH);
    app.advance_wheel_glide();
    assert!((scroll(&app) - 40.0).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_none());

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 固定本次过渡的采样时刻；边界或零位移没有创建过渡时保持为空。
fn frozen_wheel(app: &mut App, delta: (f32, f32), duration: Duration, elapsed: Duration) {
    app.start_wheel_glide(delta);
    if let Some(glide) = app.scroll.wheel.glide.as_mut() {
        glide.freeze(duration, elapsed);
    }
}

/// 反向滚轮立即从显示位置往回走，不先消耗上一次同方向的剩余距离。
#[test]
fn reversing_the_wheel_discards_the_previous_direction() {
    let (mut app, dir) = long_file("wheel-reverse");
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    app.set_active_scroll(100.0);
    let lh = app.fonts.line_height;
    let length = Duration::from_millis(100);
    frozen_wheel(&mut app, (0.0, -40.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    let shown = scroll(&app);
    assert!(shown > 100.0 && shown < 140.0);
    frozen_wheel(&mut app, (0.0, 4.0 * lh), length, length);
    app.advance_wheel_glide();
    assert!((scroll(&app) - (shown - 4.0)).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 关闭开关结算已接收的位移，设置浮层不会把原文档误认成新的滚动目标。
#[test]
fn disabling_wheel_smoothing_finishes_the_original_document() {
    let (mut app, dir) = long_file("wheel-finish");
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let lh = app.fonts.line_height;
    let length = Duration::from_millis(100);
    app.config.smooth_scrolling = Some(true);
    frozen_wheel(&mut app, (0.0, -20.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    assert!(scroll(&app) > 0.0 && scroll(&app) < 20.0);
    app.settings.open = true;
    app.config.smooth_scrolling = Some(false);
    app.finish_disabled_scroll_animations();
    assert!((scroll(&app) - 20.0).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_none());
    app.finish_wheel_glide();
    assert!((scroll(&app) - 20.0).abs() < 0.01);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 结算也能回到原来的后台窗格；标签换掉后则丢弃，不能把余量应用到新文件。
#[test]
fn finishing_wheel_smoothing_preserves_pane_and_document_ownership() {
    let (mut app, dir) = long_file("wheel-finish-pane");
    app.run_action(crate::keymap::Action::SplitRight);
    paint(&mut app);
    let left = app.panes.rects[0];
    let focused = app.editor.panes.focused;
    app.pointer.mouse = (left.editor.x + 100.0, left.editor.y + 100.0);
    let lh = app.fonts.line_height;
    let length = Duration::from_millis(100);
    app.with_pane(left.id, |app| {
        frozen_wheel(app, (0.0, -20.0 * lh), length, length / 2);
    });
    app.advance_wheel_glide();
    app.finish_wheel_glide();
    assert_eq!(app.editor.panes.focused, focused);
    assert_eq!(scroll(&app), 0.0);
    assert!((app.with_pane(left.id, |app| scroll(app)) - 20.0).abs() < 0.01);

    let text = app.layout.text;
    app.pointer.mouse = (text.x + 100.0, text.y + 100.0);
    frozen_wheel(&mut app, (0.0, -20.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    let old = app.scroll.wheel.glide.take();
    app.open_path(&dir.join("short.rs"));
    app.scroll.wheel.glide = old;
    app.finish_wheel_glide();
    assert_eq!(scroll(&app), 0.0);
    assert!(app.scroll.wheel.glide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 触控板或拖动滚动条接管后，旧滚轮过渡不能在后续帧再推动视口。
#[test]
fn direct_scroll_input_cancels_the_wheel_remainder() {
    let (mut app, dir) = long_file("wheel-takeover");
    app.config.smooth_scrolling = Some(true);
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let lh = app.fonts.line_height;
    let length = Duration::from_millis(100);
    frozen_wheel(&mut app, (0.0, -20.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    let before = scroll(&app);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        0.0,
        f64::from(lh * SCALE),
    )));
    assert!(app.scroll.wheel.glide.is_none());
    assert!((scroll(&app) - (before - 1.0)).abs() < 0.01);
    let taken = scroll(&app);
    app.advance_wheel_glide();
    assert_eq!(scroll(&app), taken);

    frozen_wheel(&mut app, (0.0, -20.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    let editor = app.layout.editor;
    app.on_mouse_move(editor.right() - 4.0, editor.y + editor.h / 2.0);
    assert_eq!(app.pointer.hover, Hover::Scrollbar(Scrollbar::Editor));
    app.on_mouse_down(MouseButton::Left);
    assert!(app.scroll.wheel.glide.is_none());
    let grabbed = scroll(&app);
    app.advance_wheel_glide();
    assert_eq!(scroll(&app), grabbed);
    app.on_mouse_up(MouseButton::Left);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 零位移与已经到达的上下边界不创建空转动画，途中到达边界也立即结束。
#[test]
fn wheel_glides_stop_at_document_edges() {
    let (mut app, dir) = long_file("wheel-edge");
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let lh = app.fonts.line_height;
    let length = Duration::from_millis(100);
    frozen_wheel(&mut app, (0.0, 0.0), length, length / 2);
    assert!(app.scroll.wheel.glide.is_none());
    frozen_wheel(&mut app, (0.0, lh), length, length / 2);
    assert!(app.scroll.wheel.glide.is_none());
    let end = app.max_scroll_line();
    app.set_active_scroll(end - 1.0);
    frozen_wheel(&mut app, (0.0, -100.0 * lh), length, length / 2);
    app.advance_wheel_glide();
    assert_eq!(scroll(&app), end);
    assert!(app.scroll.wheel.glide.is_none());
    frozen_wheel(&mut app, (0.0, -lh), length, length / 2);
    assert!(app.scroll.wheel.glide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 文档平滑滚动与 WSP 默认开启且只影响文档；没有显示链接和真实窗口时仍直接滚动。
#[test]
fn document_wheel_smoothing_defaults_on_and_requires_a_display_link() {
    let (mut app, dir) = long_file("wheel-opt-in");
    assert_eq!(app.config.smooth_scrolling, None);
    assert!(app.smooth_scrolling());
    // assert!(app.windows_scrolling_personality());
    // assert!(app.wsp_active());
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    app.config.ui_animations = Some(false);
    assert!(app.smooth_scrolling());
    let step = f64::from(app.wheel_step().1 / app.fonts.line_height);
    app.on_wheel(MouseScrollDelta::LineDelta(0.0, -1.0));
    assert!((scroll(&app) - step).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_none());
    let side = app.layout.sidebar;
    app.on_mouse_move(side.x + 20.0, side.y + 80.0);
    assert!(!app.wheel_glides(MouseScrollDelta::LineDelta(0.0, -1.0)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 连续滚动不中断显示位置，结束时包含所有已接收的格数。
#[test]
fn successive_wheel_notches_keep_moving_and_preserve_the_total_distance() {
    let (mut app, dir) = long_file("wheel-spin");
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let notch = 3.0 * app.fonts.line_height;
    let interval = Duration::from_millis(10);
    for _ in 0..20 {
        let before = scroll(&app);
        frozen_wheel(&mut app, (0.0, -notch), SCROLL_GLIDE, interval);
        app.advance_wheel_glide();
        assert!(scroll(&app) > before);
    }
    app.finish_wheel_glide();
    assert!((scroll(&app) - 60.0).abs() < 0.01);
    assert!(app.scroll.wheel.glide.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_mouse_wheel_notch_scrolls_the_platform_distance() {
    let (mut app, dir) = long_file("wheel-step");
    let text = app.layout.text;
    let lines = (app.metrics.cell * 3.0, app.fonts.line_height * 3.0);
    app.on_mouse_move(text.x + 20.0, text.y + 20.0);
    // 平台传统步进：macOS 上为 3 行；Windows 随系统设置变化；其他系统为 120 像素。
    // app.config.windows_scrolling_personality = Some(false);
    if cfg!(target_os = "macos") {
        assert_eq!(app.wheel_step(), lines);
    } else if !cfg!(windows) {
        assert_eq!(app.wheel_step(), (120.0, 120.0));
    }
    // // 开启 WSP 时编辑区按视口百分比定距（最小 1 逻辑像素）。
    // app.config.windows_scrolling_personality = Some(true);
    // if !cfg!(windows) {
    //     let expected_y =
    //         (text.h * 3.0 * crate::app::scroll::wheel::WSP_SCROLL_PERCENT_PER_LINE).max(1.0);
    //     assert!((app.wheel_step().1 - expected_y).abs() < 0.01);
    // }
    // 终端中各平台均为 3 行，行高按终端字号计算。
    app.config.terminal_size = Some(app.fonts.code + 4.0);
    app.apply_font_sizes();
    app.layout.terminal = text;
    let lines = (
        app.metrics.terminal_cell * 3.0,
        app.fonts.terminal_line_height * 3.0,
    );
    assert!(lines.1 > app.fonts.line_height * 3.0);
    assert_eq!(app.wheel_step(), lines);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 返回主修饰键：macOS 上为 `⌘`，其他系统上为 `Ctrl`。
fn command_key() -> winit::keyboard::ModifiersState {
    if cfg!(target_os = "macos") {
        winit::keyboard::ModifiersState::SUPER
    } else {
        winit::keyboard::ModifiersState::CONTROL
    }
}

#[test]
fn the_wheel_with_the_command_key_steps_the_font_size() {
    use winit::event::TouchPhase::{Moved, Started};
    use winit::keyboard::ModifiersState;

    let (mut app, dir) = long_file("wheel-font-size");
    let size = |app: &App| ViewFonts::of(&app.config).code;
    let notch =
        |app: &mut App, y: f32| app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, y), Moved);
    let text = app.layout.text;
    app.pointer.mouse = (text.x + 40.0, text.y + 40.0);
    let start = size(&app);

    // 不按修饰键：滚动，字号不变。
    notch(&mut app, -1.0);
    assert!(app.editor.active().unwrap().scroll_line > 0.0);
    assert_eq!(size(&app), start);

    // 只按主修饰键：向上放大，向下缩小，不滚动。
    let top = app.editor.active().unwrap().scroll_line;
    app.pointer.modifiers = command_key();
    notch(&mut app, 1.0);
    assert_eq!(size(&app), start + 1.0);
    notch(&mut app, -1.0);
    assert_eq!(size(&app), start);
    assert_eq!(app.editor.active().unwrap().scroll_line, top);
    // 同时按着其他修饰键、鼠标不在编辑区或终端上时仍然滚动。
    app.pointer.modifiers = command_key() | ModifiersState::SHIFT;
    notch(&mut app, 1.0);
    app.pointer.modifiers = command_key();
    app.pointer.mouse = (app.layout.sidebar.x + 20.0, app.layout.sidebar.y + 80.0);
    notch(&mut app, 1.0);
    assert_eq!(size(&app), start);

    // 触控板：累计满一档才调整，每个事件至多一档。
    let pixels = |y: f32| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, f64::from(y)));
    let step = crate::app::input::mouse::ZOOM_WHEEL_PIXELS * SCALE;
    app.pointer.mouse = (text.x + 40.0, text.y + 40.0);
    app.on_wheel_event(pixels(step / 2.0), Started);
    assert_eq!(size(&app), start);
    app.on_wheel_event(pixels(step * 5.0), Moved);
    assert_eq!(size(&app), start + 1.0);
    // 调整途中松开修饰键：余下的滚动量丢弃，既不调整也不滚动。
    let top = app.editor.active().unwrap().scroll_line;
    app.pointer.modifiers = ModifiersState::empty();
    app.on_wheel_event(pixels(-step * 5.0), Moved);
    assert_eq!(size(&app), start + 1.0);
    assert_eq!(app.editor.active().unwrap().scroll_line, top);
    // 滚动途中按下修饰键：仍是滚动。
    app.on_wheel_event(pixels(-step), Started);
    app.pointer.modifiers = command_key();
    app.on_wheel_event(pixels(-step * 5.0), Moved);
    assert_eq!(size(&app), start + 1.0);
    assert!(app.editor.active().unwrap().scroll_line > top);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 回归：跳转的平滑滚动进行中点击编辑区，光标落在屏幕上指针下的行，而不是滚动结束后在该处的行。
#[test]
fn a_click_during_a_glide_lands_on_the_line_under_the_pointer() {
    let (mut app, dir) = long_file("glide-click");
    app.config.smooth_scrolling = Some(true);
    let target = 300.0;
    app.set_active_scroll(target);
    let glide = ScrollGlide::frozen(
        app.editor.active().unwrap().id,
        0.0,
        target,
        // CurveStyle::Impulse,
        CurveStyle::jump(),
        app.fonts.line_height,
        SCROLL_GLIDE,
        SCROLL_GLIDE / 2,
    );
    let shown = glide.shown(target);
    app.scroll.glide = Some(glide);

    // 点在文本区第 3 个显示行的中间。
    let text = app.layout.text;
    let lh = app.fonts.line_height;
    app.on_mouse_move(text.x + 40.0, text.y + 2.5 * lh);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);

    assert!(app.scroll.glide.is_none());
    assert_eq!(scroll(&app), shown);
    let doc = app.editor.active().unwrap();
    let (line, _) = doc.text().pos_to_line_col(doc.selection.head);
    assert_eq!(line, (shown + 2.5).floor() as usize);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 滚轮落在侧栏上时只滚动侧栏，编辑区的平滑滚动继续。
#[test]
fn wheeling_the_sidebar_leaves_the_editor_glide_running() {
    let (mut app, dir) = long_file("glide-sidebar");
    app.config.smooth_scrolling = Some(true);
    app.set_active_scroll(300.0);
    app.scroll.glide = Some(ScrollGlide::frozen(
        app.editor.active().unwrap().id,
        0.0,
        300.0,
        // CurveStyle::Impulse,
        CurveStyle::jump(),
        app.fonts.line_height,
        SCROLL_GLIDE,
        SCROLL_GLIDE / 2,
    ));
    let side = app.layout.sidebar;
    app.on_mouse_move(side.x + 20.0, side.y + 80.0);
    app.on_wheel(winit::event::MouseScrollDelta::LineDelta(0.0, -1.0));
    assert!(app.scroll.glide.is_some());
    assert_eq!(scroll(&app), 300.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：鼠标滚轮的过渡在开始的区域内完成；过渡途中鼠标移到侧栏，余下的距离不滚动侧栏。
#[test]
fn a_wheel_glide_finishes_in_the_area_it_started_in() {
    const LENGTH: Duration = Duration::from_millis(100);
    let (mut app, dir) = long_file("wheel-target");
    let text = app.layout.text;
    let lh = app.fonts.line_height;
    app.on_mouse_move(text.x + 40.0, text.y + 40.0);
    frozen_wheel(&mut app, (0.0, -10.0 * lh), LENGTH, LENGTH / 2);
    app.advance_wheel_glide();
    let halfway = scroll(&app);
    assert!(halfway > 0.0 && halfway < 10.0);

    let side = app.layout.sidebar;
    app.on_mouse_move(side.x + 20.0, side.y + 80.0);
    let tree = app.panels.tree.scroll;
    if let Some(glide) = app.scroll.wheel.glide.as_mut() {
        glide.freeze(LENGTH, LENGTH);
    }
    app.advance_wheel_glide();
    assert!((scroll(&app) - 10.0).abs() < 0.01, "{}", scroll(&app));
    assert_eq!(app.panels.tree.scroll, tree);
    assert!(app.scroll.wheel.glide.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 触控板的一次手势只沿开始时的主方向滚动：斜向滑动时竖直与横向不交替；下一次手势重新判断。
#[test]
fn a_trackpad_gesture_keeps_the_axis_it_started_with() {
    use winit::dpi::PhysicalPosition;
    use winit::event::MouseScrollDelta::PixelDelta;
    use winit::event::TouchPhase::{Moved, Started};

    let dir = sample_folder("wheel-gesture-axis");
    let code = format!("let x = \"{}\";\n", "long ".repeat(400)).repeat(300);
    std::fs::write(dir.join("wide.rs"), code).unwrap();
    let mut app = app_with(&dir.join("wide.rs"), false);
    paint(&mut app);
    let text = app.layout.text;
    app.on_mouse_move(text.x + 100.0, text.y + 100.0);
    let at = |app: &App| {
        let doc = app.editor.active().unwrap();
        (doc.scroll_x, doc.scroll_line)
    };
    let pixels = |x: f64, y: f64| PixelDelta(PhysicalPosition::new(x, y));

    app.on_wheel_event(pixels(-9.0, -80.0), Started);
    let (x, line) = at(&app);
    assert!(x == 0.0 && line > 0.0, "{x} {line}");
    // 同一手势中横向位移变大：仍只竖直滚动。
    app.on_wheel_event(pixels(-80.0, -40.0), Moved);
    let (x, next) = at(&app);
    assert!(x == 0.0 && next > line, "{x} {next}");
    // 新的手势以横向为主：横向滚动，竖直位置不变。
    app.on_wheel_event(pixels(-80.0, -9.0), Started);
    assert!(at(&app).0 > 0.0);
    assert_eq!(at(&app).1, next);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 绘制期间滚动位置对齐到逻辑像素，文字与底色的相对位置在滚动中不变；绘制后恢复原值。
#[test]
fn drawing_aligns_the_scroll_position_to_logical_pixels() {
    let (mut app, dir) = long_file("scroll-snap");
    let lh = f64::from(app.fonts.line_height);
    let fractional = 10.0 + 0.3 / lh;
    app.set_active_scroll(fractional);
    let frame = app.begin_scroll_frame();
    let drawn = scroll(&app) * lh;
    assert!((drawn - drawn.round()).abs() < 1e-9, "{drawn}");
    app.end_scroll_frame(frame);
    assert_eq!(scroll(&app), fractional);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 触控板滚动之后的一小段时间内保持逐帧绘制，显示链接不在两个事件之间暂停。
#[test]
fn trackpad_scrolling_keeps_frames_coming_between_events() {
    use winit::dpi::PhysicalPosition;

    let (mut app, dir) = long_file("scroll-input-hold");
    let text = app.layout.text;
    app.on_mouse_move(text.x + 40.0, text.y + 40.0);
    assert!(!app.scroll_input_live());
    app.on_wheel(winit::event::MouseScrollDelta::PixelDelta(
        PhysicalPosition::new(0.0, -20.0),
    ));
    assert!(app.scroll_input_live());
    assert!(app.animating());
    app.scroll.wheel.input_at = Some(std::time::Instant::now() - Duration::from_millis(100));
    assert!(!app.scroll_input_live());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 区域的跳转过渡：绘制时换入插值位置，绘制后恢复目标；按下鼠标时停在显示的位置；绘制期间
/// 位置被改写时保留改写后的值并结束过渡。
#[test]
fn pane_glides_swap_in_for_drawing_and_settle_where_shown() {
    use crate::app::scroll::PaneGlide;

    let (mut app, dir) = long_file("pane-glide");
    let glide = |from: f32| {
        PaneGlide::from_clock(
            ScrollTarget::Tree,
            from,
            Clock::frozen(SCROLL_GLIDE / 2, SCROLL_GLIDE),
        )
    };
    app.panels.tree.scroll = 400.0;
    app.scroll.pane_glides = vec![glide(0.0)];
    let frame = app.begin_scroll_frame();
    let drawn = app.panels.tree.scroll;
    assert!(
        drawn > 0.0 && drawn < 400.0 && drawn == drawn.round(),
        "{drawn}"
    );
    app.end_scroll_frame(frame);
    assert_eq!(app.panels.tree.scroll, 400.0);
    assert!(app.animating());

    // 绘制时收紧了上限：保留绘制后的值，过渡结束。
    let frame = app.begin_scroll_frame();
    app.panels.tree.scroll = 120.0;
    app.end_scroll_frame(frame);
    assert_eq!(app.panels.tree.scroll, 120.0);
    assert!(app.scroll.pane_glides.is_empty());

    // 按下鼠标前停在屏幕上显示的位置。
    app.panels.tree.scroll = 400.0;
    app.scroll.pane_glides = vec![glide(0.0)];
    let shown = Clock::frozen(SCROLL_GLIDE / 2, SCROLL_GLIDE).between(0.0, 400.0);
    app.settle_glides();
    assert_eq!(app.panels.tree.scroll, shown);
    assert!(app.scroll.pane_glides.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 抬手后的惯性滚动按经过的时间推进并逐渐减速，低于最小速度或滚到边缘时结束。
#[test]
fn a_fling_decelerates_and_stops_at_the_edge() {
    let (mut app, dir) = long_file("fling");
    let text = app.layout.text;
    let origin = (text.x + 40.0, text.y + 40.0);
    let now = std::time::Instant::now();

    // 向下抛：内容向上移动，滚动位置增大。
    app.start_fling(origin, (0.0, -2000.0));
    assert!(app.scroll.fling.is_some() && app.animating());
    app.advance_fling(now + Duration::from_millis(50));
    let first = scroll(&app);
    assert!(first > 0.0);
    app.advance_fling(now + Duration::from_millis(100));
    let second = scroll(&app);
    // 后 50 毫秒移动的距离短于前 50 毫秒。
    assert!(second - first < first, "{first} {second}");
    // 足够久之后速度降到最小速度以下，惯性结束。
    app.advance_fling(now + Duration::from_secs(5));
    assert!(app.scroll.fling.is_none());

    // 已在顶部时向上抛：滚动位置不变，惯性立即结束。
    app.set_active_scroll(0.0);
    app.start_fling(origin, (0.0, 2000.0));
    app.advance_fling(std::time::Instant::now() + Duration::from_millis(16));
    assert_eq!(scroll(&app), 0.0);
    assert!(app.scroll.fling.is_none());

    // 慢于最小速度的抛掷不产生惯性。
    app.start_fling(origin, (0.0, -10.0));
    assert!(app.scroll.fling.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changing_wrap_width_keeps_the_top_text_in_view() {
    use crate::app::scroll::editor::{TopRow, set_scroll_line};
    use winc_editor::Document;

    let mut doc = Document::from_text(DocumentId(1), &"abcdefghij".repeat(60));
    doc.ensure_wrap(Some(10), 4);
    set_scroll_line(&mut doc, 17.25);
    doc.scroll_x = 30.0;
    let place = TopRow::of(&doc);
    doc.ensure_wrap(Some(20), 4);
    place.restore(&mut doc, true);
    // 旧段号 17 在新宽度下指向第 340 字符；原来可见的第 170 字符应留在顶部段内。
    assert_eq!(doc.scroll_line, 8.25);
    assert_eq!(doc.scroll_x, 0.0);

    let place = TopRow::of(&doc);
    doc.ensure_wrap(Some(8), 4);
    place.restore(&mut doc, true);
    assert_eq!(doc.scroll_line, 20.25);
}

#[test]
fn newly_split_pane_wraps_around_the_original_top_text() {
    use crate::app::scroll::editor::{TopRow, set_scroll_line};
    use winc_editor::panes::Axis;

    let mut editor = Editor::default();
    let index = editor.new_untitled();
    let doc = &mut editor.documents[index];
    doc.execute(Command::Insert("abcdefghij".repeat(60)), 10, 4);
    doc.ensure_wrap(Some(10), 4);
    set_scroll_line(doc, 17.25);
    editor.split(Axis::Row).unwrap();
    let doc = editor.active_mut().unwrap();
    assert!(!doc.is_wrapping());
    let place = TopRow::of(doc);
    doc.ensure_wrap(Some(20), 4);
    place.restore(doc, true);
    assert_eq!(doc.scroll_line, 8.25);
}

/// 匹配超过保存上限时，滚到文件末尾绘制一帧：匹配窗口移到绘制过的文字处，末尾的匹配得以标出。
#[test]
fn find_highlights_follow_scrolling_past_the_stored_matches() {
    let dir = sample_folder("find-follow");
    let path = dir.join("many.txt");
    std::fs::write(&path, "x\n".repeat(30_000)).unwrap();
    let mut app = app_with(&path, false);
    app.open_search(false);
    app.bars.search.query = "x".into();
    app.search_changed();
    while !app.bars.search.is_complete() {
        app.advance_search();
    }
    paint(&mut app);
    assert_eq!(app.bars.search.total_matches(), 30_000);
    let last = app.editor.active().unwrap().text().line_start(29_999);
    assert!(app.bars.search.matches().last().unwrap().0 < last);

    app.editor.active_mut().unwrap().scroll_line = 29_990.0;
    // 每一帧先推进查找、再绘制：绘制查询可见的文字，下一帧窗口据此移动并按时间片重新填充。
    for _ in 0..1_000 {
        app.advance_search();
        paint(&mut app);
        if app.bars.search.matches().last() == Some(&(last, last + 1)) {
            break;
        }
    }
    assert_eq!(app.bars.search.matches().last(), Some(&(last, last + 1)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn find_highlights_stay_on_a_match_reached_past_the_stored_matches() {
    let dir = sample_folder("find-jump-window");
    let path = dir.join("many.txt");
    std::fs::write(&path, "x\n".repeat(30_000)).unwrap();
    let mut app = app_with(&path, false);
    app.open_search(false);
    app.bars.search.query = "x".into();
    app.search_changed();
    while !app.bars.search.is_complete() {
        app.advance_search();
    }
    paint(&mut app);
    let last = app.editor.active().unwrap().text().line_start(29_999);
    assert!(app.bars.search.matches().last().unwrap().0 < last);

    // 从第一处反向查找，回绕到窗口之外的最后一处。
    app.find_next(true);
    for _ in 0..1_000 {
        app.advance_search();
        if app.bars.find.pending_jump.is_none() && app.bars.search.is_complete() {
            break;
        }
    }
    assert_eq!(
        app.editor.active().unwrap().selection.from(),
        last,
        "跳到最后一处"
    );
    assert_eq!(app.bars.search.matches().last(), Some(&(last, last + 1)));
    let _ = std::fs::remove_dir_all(&dir);
}
