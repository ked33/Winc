//! 滚动条常驻显示、空闲无唤醒，以及交互颜色过渡的测试。

use super::*;

impl App {
    /// 返回区域 `area` 的滚动条此刻的不透明度，不改变记下的状态；仅用于测试。
    pub(crate) fn scrollbar_shown(&self, area: ScrollArea) -> f32 {
        let reveal = &self.scroll.bars.reveals[area as usize];
        if reveal.area.is_some() { 1.0 } else { 0.0 }
    }
}

#[test]
fn tweens_ease_from_where_they_are() {
    let at = |ms| Some(Clock::frozen(Duration::from_millis(ms), SCROLLBAR_HEAT));
    let tween = |clock| Tween {
        from: 0.0,
        to: 1.0,
        clock,
    };
    assert_eq!(tween(None).value(), 1.0);
    assert_eq!(tween(at(0)).value(), 0.0);
    // 三次缓出：经过一半时间时已到 7/8。
    assert!((tween(at(75)).value() - 0.875).abs() < 1e-6);
    assert_eq!(tween(at(150)).value(), 1.0);
    assert!(tween(at(75)).running());
    assert!(!tween(at(150)).running());
}

#[test]
fn looks_mix_the_two_colors() {
    let normal = Color::hex(0x000000).alpha(0.2);
    let active = Color::hex(0x000000).alpha(0.4);
    let look = |opacity, heat| ThumbLook { opacity, heat }.color(normal, active).a;
    assert!((look(1.0, 0.0) - 0.2).abs() < 1e-6);
    assert!((look(1.0, 0.5) - 0.3).abs() < 1e-6);
    assert!((look(0.5, 1.0) - 0.2).abs() < 1e-6);
    assert_eq!(look(0.0, 1.0), 0.0);
}

/// 所有共用区域均常驻显示；滚动和文档切换不产生隐藏计时，也不持续绘制。
#[test]
fn overflowing_scrollbars_stay_visible_without_scheduling_idle_work() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let idle_wake = app.tick();
    let rect = Some(Rect::new(0.0, 0.0, 200.0, 300.0));
    for area in ScrollArea::ALL {
        for (owner, scroll) in [(1, 0.0), (1, 120.0), (1, 120.0), (2, 0.0)] {
            assert_eq!(app.scrollbar_look(area, owner, scroll, rect).opacity, 1.0);
            assert!(!app.scrollbars_animating());
            assert_eq!(app.tick(), idle_wake);
            assert_eq!(app.scrollbar_shown(area), 1.0);
        }
        assert_eq!(app.scrollbar_look(area, 2, 0.0, None).opacity, 0.0);
        assert!(!app.scrollbars_animating());
        assert_eq!(app.tick(), idle_wake);
    }
}

/// 悬停和拖动只改变颜色；离开之后恢复普通颜色，滑块继续显示。
#[test]
fn hover_and_drag_change_color_without_hiding_the_scrollbar() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let rect = Some(Rect::new(0.0, 0.0, 200.0, 300.0));
    let bar = Scrollbar::Editor;
    app.pointer.hover = Hover::Scrollbar(bar);
    let hovered = app.scrollbar_look(ScrollArea::Editor, 1, 0.0, rect);
    assert_eq!(
        hovered,
        ThumbLook {
            opacity: 1.0,
            heat: 1.0
        }
    );
    app.pointer.hover = Hover::None;
    app.pointer.drag = Drag::Scrollbar { bar, grab: 0.0 };
    assert_eq!(
        app.scrollbar_look(ScrollArea::Editor, 1, 40.0, rect),
        hovered
    );
    app.pointer.drag = Drag::None;
    assert_eq!(
        app.scrollbar_look(ScrollArea::Editor, 1, 40.0, rect),
        ThumbLook {
            opacity: 1.0,
            heat: 0.0
        }
    );
    assert!(!app.scrollbars_animating());

    let reveal = &mut app.scroll.bars.reveals[ScrollArea::Editor as usize];
    reveal.heat.clock = Some(Clock::frozen(Duration::from_millis(75), SCROLLBAR_HEAT));
    assert!(app.scrollbars_animating());
    app.scroll.bars.finish_animations();
    assert!(!app.scrollbars_animating());
    assert_eq!(app.scrollbar_shown(ScrollArea::Editor), 1.0);
}

/// 水平与竖直滚动条按各自边缘命中；非可拖动预览滚动条同样有悬停颜色，设置浮层遮住正文。
#[test]
fn edge_hover_uses_the_bar_axis_and_respects_settings_overlay() {
    let mut app = App::for_test(
        winc_editor::Editor::default(),
        winc_config::Config::default(),
    );
    let rect = Rect::new(10.0, 20.0, 200.0, 300.0);
    app.scrollbar_look(ScrollArea::SearchPreview, 1, 0.0, Some(rect));
    app.update_scrollbar_hover(rect.right() - 1.0, rect.y + 5.0);
    assert_eq!(app.scroll.bars.hovered, None);
    app.pointer.mouse = (rect.x + 20.0, rect.bottom() - 1.0);
    app.update_scrollbar_hover(app.pointer.mouse.0, app.pointer.mouse.1);
    assert_eq!(app.scroll.bars.hovered, Some(ScrollArea::SearchPreview));
    assert_eq!(
        app.scrollbar_look(ScrollArea::SearchPreview, 1, 0.0, Some(rect))
            .heat,
        1.0
    );

    app.settings.open = true;
    app.update_scrollbar_hover(app.pointer.mouse.0, app.pointer.mouse.1);
    assert_eq!(app.scroll.bars.hovered, None);
    app.scrollbar_look(ScrollArea::Settings, 1, 0.0, Some(rect));
    app.update_scrollbar_hover(rect.right() - 1.0, rect.y + 5.0);
    assert_eq!(app.scroll.bars.hovered, Some(ScrollArea::Settings));
    assert_eq!(app.scrollbar_shown(ScrollArea::SearchPreview), 1.0);
}
