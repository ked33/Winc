//! 过渡分类开关保留各自偏好，关闭时进行中的动画立即采用终态。

use super::*;
use crate::app::animation::{Card, Clock, Kind};
use std::time::Duration;

fn pending() -> Clock {
    Clock::stopped(Duration::from_secs(1), Duration::ZERO)
}

#[test]
fn animation_categories_are_independent_and_follow_the_master_switch() {
    let mut app = blank_app(false);
    let categories = [
        (
            Setting::LayoutAnimations,
            Kind::Layout,
            "ui.layoutAnimations",
        ),
        (Setting::PopupAnimations, Kind::Popup, "ui.popupAnimations"),
        (
            Setting::PreviewAnimations,
            Kind::Preview,
            "ui.previewAnimations",
        ),
    ];
    app.open_settings();
    app.settings_show_page(SettingsPage::Appearance);
    for (setting, kind, key) in categories {
        assert!(app.switch_on(setting) && app.animation_on(kind));
        assert_eq!(setting.key(), Some(key));
        assert!(
            app.settings_layout()
                .rows
                .iter()
                .any(|row| row.setting == setting)
        );
        app.settings_toggle(setting);
        assert!(!app.switch_on(setting) && !app.animation_on(kind));
        for (other, other_kind, _) in categories {
            if other != setting {
                assert!(app.switch_on(other) && app.animation_on(other_kind));
            }
        }
        app.settings_toggle(setting);
    }
    app.settings_toggle(Setting::LayoutAnimations);
    app.settings_toggle(Setting::Animations);
    assert!(!app.animations_on());
    for (setting, kind, _) in categories {
        assert!(!app.animation_on(kind));
        assert!(app.motion_clock(kind, Duration::from_secs(1)).is_none());
        assert_eq!(app.switch_on(setting), setting != Setting::LayoutAnimations);
    }
    app.settings_toggle(Setting::Animations);
    assert!(!app.animation_on(Kind::Layout));
    assert!(app.animation_on(Kind::Popup) && app.animation_on(Kind::Preview));
}

#[test]
fn disabling_a_category_finishes_its_in_flight_transitions_only() {
    let mut app = blank_app(false);
    app.config.ui_animations = Some(true);
    app.settle_animations();
    app.panels.outline.motion = Some((25.0, pending()));
    app.settings.motion = Some((true, pending()));
    app.card_fx(Card::Bar).motion = Some((false, pending()));
    app.preview.markdown.toc_fade = Some(pending());
    app.motion.module_fx.terminal.track(true, Some(pending()));
    assert!(app.motion.module_fx.terminal.moving());
    app.settings_toggle(Setting::LayoutAnimations);
    assert!(app.panels.outline.motion.is_none());
    assert!(!app.motion.module_fx.terminal.moving());
    assert_eq!(app.motion.module_fx.terminal.share(true), 1.0);
    assert!(app.settings.motion.is_some());
    assert!(app.preview.markdown.toc_fade.is_some());
    app.settings_toggle(Setting::PopupAnimations);
    assert!(app.settings.motion.is_none());
    assert!(app.card_fx(Card::Bar).motion.is_none());
    assert!(app.preview.markdown.toc_fade.is_some());
    app.settings_toggle(Setting::PreviewAnimations);
    assert!(app.preview.markdown.toc_fade.is_none());
    assert!(!app.animating());
}

#[test]
fn reloaded_animation_settings_also_finish_transitions() {
    let mut app = blank_app(false);
    app.config.ui_animations = Some(true);
    app.settle_animations();
    for _ in 0..2 {
        app.settings.motion = Some((false, pending()));
        app.panels.outline.motion = Some((25.0, pending()));
        app.preview.markdown.toc_pin = Some((true, pending()));
        // 成功对勾的驻留计时不能随过渡动画关闭而丢失。
        app.git.branch.finished = Some(pending());
        app.config.ui_animations = Some(false);
        app.settle_animations();
        assert!(app.settings.motion.is_none());
        assert!(app.panels.outline.motion.is_none());
        assert!(app.preview.markdown.toc_pin.is_none());
        assert!(app.git.branch.finished.is_some());
        assert!(!app.animating());
        app.config.ui_animations = Some(true);
        app.settle_animations();
    }
}

#[test]
fn quitting_on_last_tab_close_defaults_on_and_is_configurable() {
    let mut app = blank_app(false);
    let setting = Setting::QuitOnLastTabClose;
    assert_eq!(app.config.quit_on_last_tab_close, None);
    assert!(app.switch_on(setting));
    assert_eq!(setting.page(), SettingsPage::General);
    assert_eq!(setting.key(), Some("editor.quitOnLastTabClose"));
    app.open_settings();
    app.settings_show_page(SettingsPage::General);
    assert!(
        app.settings_layout()
            .rows
            .iter()
            .any(|row| row.setting == setting)
    );
    app.settings_toggle(setting);
    assert_eq!(app.config.quit_on_last_tab_close, Some(false));
    assert!(!app.switch_on(setting));
    app.settings_toggle(setting);
    assert_eq!(app.config.quit_on_last_tab_close, Some(true));
}

/// 光标开关与界面动画独立；仅光标偏好变化立即结束正在进行的光标动画。
#[test]
fn caret_animation_switch_and_reloads_finish_motion_and_keep_the_style() {
    use crate::app::animation::CaretTarget;
    use winc_editor::DocumentId;
    use winc_render::Rect;

    let mut app = blank_app(false);
    app.config.ui_animations = Some(true);
    app.config.smooth_caret_movement = Some(SmoothCaret::Gliding);
    app.settle_animations();
    assert!(app.switch_on(Setting::SmoothCaretEnabled));
    let moving = |app: &mut App| {
        for (pos, x) in [(0, 10.0), (1, 40.0)] {
            app.advance_caret(CaretTarget::new(
                DocumentId(1),
                pos,
                Rect::new(x, 10.0, 2.0, 18.0),
                false,
            ));
        }
        app.motion
            .caret_motion
            .as_mut()
            .unwrap()
            .freeze(Duration::ZERO);
    };
    moving(&mut app);
    // 运行中关闭界面动画：面板与提示过渡结束，独立光标继续移动。
    app.settings.motion = Some((false, pending()));
    app.panels.outline.motion = Some((25.0, pending()));
    app.preview.markdown.toc_pin = Some((true, pending()));
    app.settings_toggle(Setting::Animations);
    assert!(!app.animations_on());
    assert!(app.settings.motion.is_none());
    assert!(app.panels.outline.motion.is_none());
    assert!(app.preview.markdown.toc_pin.is_none());
    assert!(app.motion.caret_motion.is_some());
    assert!(app.animating());
    assert_eq!(app.smooth_caret(), SmoothCaret::Gliding);

    // 外部配置重载同样只改变界面过渡，不抹掉正在移动的光标。
    let mut config = app.config.clone();
    config.ui_animations = Some(true);
    app.adopt_config(config);
    app.settle_animations();
    assert!(app.motion.caret_motion.is_some());
    app.settings.motion = Some((false, pending()));
    app.panels.outline.motion = Some((25.0, pending()));
    app.preview.markdown.toc_pin = Some((true, pending()));
    let mut config = app.config.clone();
    config.ui_animations = Some(false);
    app.adopt_config(config);
    app.settle_animations();
    assert!(app.settings.motion.is_none());
    assert!(app.panels.outline.motion.is_none());
    assert!(app.preview.markdown.toc_pin.is_none());
    assert!(app.motion.caret_motion.is_some());
    assert!(app.animating());

    app.settings_toggle(Setting::SmoothCaretEnabled);
    assert!(app.motion.caret_motion.is_none());
    assert_eq!(app.config.smooth_caret_movement, Some(SmoothCaret::Gliding));
    assert_eq!(app.smooth_caret(), SmoothCaret::Off);

    // 另一个窗口或外部编辑重新开启，沿用已选的滑行样式。
    let mut config = app.config.clone();
    config.smooth_caret_enabled = Some(true);
    app.adopt_config(config);
    assert_eq!(app.smooth_caret(), SmoothCaret::Gliding);
    moving(&mut app);
    let mut config = app.config.clone();
    config.smooth_caret_enabled = Some(false);
    app.adopt_config(config);
    assert!(app.motion.caret_motion.is_none());
    assert_eq!(app.config.smooth_caret_movement, Some(SmoothCaret::Gliding));

    app.settings_toggle(Setting::SmoothCaretEnabled);
    moving(&mut app);
    let mut config = app.config.clone();
    config.smooth_caret_movement = Some(SmoothCaret::Snappy);
    app.adopt_config(config);
    assert!(app.motion.caret_motion.is_none());
    assert_eq!(app.smooth_caret(), SmoothCaret::Snappy);
}
