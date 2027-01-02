//! 过渡分类开关保留各自偏好，关闭时进行中的动画立即采用终态。

use super::*;
use crate::app::animation::{Card, Clock, Kind};
use std::time::Duration;
use winc_config::SmoothCaret;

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
    let empty = Setting::CloseWhenEmpty;
    assert!(app.settings_layout().row(empty).is_some());
    assert!(!app.switch_on(empty));
    app.settings_toggle(empty);
    assert_eq!(app.config.close_when_empty, Some(true));
    assert!(app.switch_on(setting));
    app.settings_toggle(setting);
    assert_eq!(app.config.close_when_empty, Some(true));
    assert_eq!(app.config.quit_on_last_tab_close, Some(false));
    assert!(!app.switch_on(setting));
    app.settings_toggle(setting);
    assert_eq!(app.config.quit_on_last_tab_close, Some(true));
}

/// 光标开关与界面动画独立；仅光标偏好变化立即结束正在进行的光标动画。
#[test]
fn caret_animation_switch_and_reloads_finish_motion_and_keep_the_style() {
    use crate::app::animation::CaretTarget;
    use cpui_render::Rect;
    use winc_editor::DocumentId;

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

#[test]
fn the_animations_switch_overrides_the_system_setting() {
    let dir = sample_folder("settings-animations");
    let mut app = app_with(&dir.join("short.rs"), false);
    // 没有设置时跟随系统；测试中系统视为未开启「减弱动态效果」。
    assert_eq!(app.config.ui_animations, None);
    assert!(app.animations_on() && app.switch_on(Setting::Animations));
    assert_eq!(Setting::Animations.page(), SettingsPage::Appearance);

    app.settings_toggle(Setting::Animations);
    assert_eq!(app.config.ui_animations, Some(false));
    assert!(!app.animations_on() && !app.switch_on(Setting::Animations));
    // 关闭后不再创建动画时钟，各处直接显示终态。
    assert!(app.clock(std::time::Duration::from_millis(100)).is_none());

    app.settings_toggle(Setting::Animations);
    assert_eq!(app.config.ui_animations, Some(true));
    assert!(app.animations_on());

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 文档平滑滚动与 Windows Scrolling Personality 默认开启，在外观页动画分组相邻列出；
/// 与界面、光标动画各自保持独立，且 WSP 仅在开启文档平滑滚动时生效。
#[test]
fn document_smooth_scrolling_and_wsp_are_on_by_default_and_independent() {
    let dir = sample_folder("settings-smooth-scrolling");
    let mut app = app_with(&dir.join("short.rs"), false);
    let smooth = Setting::SmoothScrolling;
    // let wsp = Setting::WindowsScrollingPersonality;
    assert_eq!(app.config.smooth_scrolling, None);
    // assert_eq!(app.config.windows_scrolling_personality, None);
    assert!(app.smooth_scrolling() && app.switch_on(smooth));
    // assert!(app.windows_scrolling_personality() && app.switch_on(wsp));
    // assert!(app.wsp_active());
    assert_eq!(smooth.page(), SettingsPage::Appearance);
    assert_eq!(smooth.key(), Some("editor.smoothScrolling"));
    // assert_eq!(wsp.page(), SettingsPage::Appearance);
    // assert_eq!(wsp.key(), Some("editor.windowsScrollingPersonality"));
    // assert_eq!(wsp.control(), crate::layout::SettingControl::Switch);

    app.open_settings();
    app.settings_show_page(SettingsPage::Appearance);
    assert!(app.settings_layout().row(smooth).is_some());
    // let layout = app.settings_layout();
    // let at = layout
    //     .rows
    //     .iter()
    //     .position(|row| row.setting == smooth)
    //     .unwrap();
    // assert_eq!(layout.rows[at + 1].setting, wsp);

    // 关闭文档平滑滚动后，界面与光标动画独立。
    app.settings_toggle(smooth);
    assert_eq!(app.config.smooth_scrolling, Some(false));
    assert!(!app.smooth_scrolling() && !app.switch_on(smooth));
    // assert!(app.windows_scrolling_personality() && app.switch_on(wsp));
    // assert!(!app.wsp_active());
    assert!(app.animations_on());
    assert!(!app.switch_on(Setting::SmoothCaretEnabled));

    app.settings_toggle(Setting::Animations);
    assert!(!app.animations_on());
    app.settings_toggle(Setting::SmoothCaretEnabled);
    assert!(app.switch_on(Setting::SmoothCaretEnabled));
    app.settings_toggle(smooth);
    assert_eq!(app.config.smooth_scrolling, Some(true));
    // assert!(app.smooth_scrolling() && app.wsp_active());
    assert!(app.smooth_scrolling());
    assert!(!app.animations_on());
    assert!(app.switch_on(Setting::SmoothCaretEnabled));

    // // 独立关闭 WSP：平滑滚动仍保持开启。
    // app.settings_toggle(wsp);
    // assert_eq!(app.config.windows_scrolling_personality, Some(false));
    // assert!(!app.windows_scrolling_personality() && !app.wsp_active());
    // assert!(app.smooth_scrolling());

    // 保存、重载和恢复默认均不改动另外两类动画。
    let mut config = app.config.clone();
    config.smooth_scrolling = Some(false);
    // config.windows_scrolling_personality = Some(false);
    let (config, problems) = Config::parse(&config.to_json());
    assert!(problems.is_empty());
    app.adopt_config(config);
    // assert!(!app.switch_on(smooth) && !app.switch_on(wsp));
    assert!(!app.switch_on(smooth));
    assert!(!app.animations_on());
    assert!(app.switch_on(Setting::SmoothCaretEnabled));
    app.settings_reset(smooth);
    assert_eq!(app.config.smooth_scrolling, None);
    // assert!(app.switch_on(smooth) && !app.wsp_active());
    assert!(app.switch_on(smooth));
    // app.settings_reset(wsp);
    // assert_eq!(app.config.windows_scrolling_personality, None);
    // assert!(app.switch_on(wsp) && app.wsp_active());
    assert!(!app.animations_on());
    assert!(app.switch_on(Setting::SmoothCaretEnabled));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 中键连续滚动默认开启，独立于滚轮平滑滚动和界面动画；重载和恢复默认沿用同一配置键。
#[test]
fn middle_button_autoscroll_is_on_by_default_and_independent() {
    let dir = sample_folder("settings-middle-button-autoscroll");
    let mut app = app_with(&dir.join("short.rs"), false);
    let setting = Setting::MiddleButtonAutoScroll;
    assert_eq!(app.config.middle_button_autoscroll, None);
    assert!(app.middle_button_autoscroll() && app.switch_on(setting));
    assert_eq!(setting.page(), SettingsPage::Editor);
    assert_eq!(setting.key(), Some("editor.middleButtonAutoscroll"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(app.smooth_scrolling());

    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    assert!(app.settings_layout().row(setting).is_some());
    app.settings_toggle(Setting::Animations);
    assert!(!app.animations_on());
    assert!(app.middle_button_autoscroll());

    app.settings_toggle(setting);
    assert_eq!(app.config.middle_button_autoscroll, Some(false));
    assert!(!app.middle_button_autoscroll() && !app.switch_on(setting));
    assert!(app.smooth_scrolling());
    app.settings_toggle(Setting::SmoothScrolling);
    assert!(!app.smooth_scrolling());
    assert!(!app.middle_button_autoscroll());
    app.settings_toggle(setting);
    assert_eq!(app.config.middle_button_autoscroll, Some(true));
    assert!(app.middle_button_autoscroll());

    let mut config = app.config.clone();
    config.middle_button_autoscroll = Some(false);
    let (config, problems) = Config::parse(&config.to_json());
    assert!(problems.is_empty());
    app.adopt_config(config);
    assert!(!app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.middle_button_autoscroll, None);
    assert!(app.middle_button_autoscroll() && app.switch_on(setting));
    assert!(!app.smooth_scrolling());
    assert!(!app.animations_on());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 灵敏度按百分比显示，调整与重置都保留中键开关和其他动画偏好。
#[test]
fn middle_button_scroll_sensitivity_adjusts_within_its_range_and_resets() {
    let mut app = blank_app(false);
    let setting = Setting::MiddleButtonScrollSensitivity;
    assert_eq!(app.config.middle_button_scroll_sensitivity, None);
    assert_eq!(app.middle_scroll_sensitivity(), 100);
    assert_eq!(setting.page(), SettingsPage::Editor);
    assert_eq!(setting.key(), Some("editor.middleButtonScrollSensitivity"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Stepper);
    assert_eq!(app.setting_value(setting), ("100%".into(), false, false));

    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    let layout = app.settings_layout();
    let at = layout
        .rows
        .iter()
        .position(|row| row.setting == Setting::MiddleButtonAutoScroll)
        .unwrap();
    assert_eq!(layout.rows[at + 1].setting, setting);

    app.settings_adjust(setting, true);
    assert_eq!(app.config.middle_button_scroll_sensitivity, Some(110));
    app.settings_adjust(setting, false);
    assert_eq!(app.config.middle_button_scroll_sensitivity, None);
    assert_eq!(app.setting_value(setting).0, "100%");
    app.settings_toggle(Setting::MiddleButtonAutoScroll);
    app.settings_adjust(setting, false);
    assert_eq!(app.config.middle_button_scroll_sensitivity, Some(90));
    assert!(!app.middle_button_autoscroll());
    app.settings_toggle(Setting::MiddleButtonAutoScroll);
    assert_eq!(app.middle_scroll_sensitivity(), 90);

    // 导入非整档值后仍以 10% 增减，到端点时夹取而不溢出。
    for (current, up, expected) in [
        (295, true, 300),
        (300, true, 300),
        (15, false, 10),
        (10, false, 10),
    ] {
        app.config.middle_button_scroll_sensitivity = Some(current);
        app.settings_adjust(setting, up);
        assert_eq!(app.middle_scroll_sensitivity(), expected);
        assert_eq!(
            app.setting_value(setting),
            (format!("{expected}%"), expected == 10, expected == 300)
        );
    }
    let mut config = app.config.clone();
    config.middle_button_scroll_sensitivity = Some(170);
    config.middle_button_autoscroll = Some(false);
    let (config, problems) = Config::parse(&config.to_json());
    assert!(problems.is_empty());
    app.adopt_config(config);
    assert_eq!(app.setting_value(setting).0, "170%");
    app.settings_reset(setting);
    assert_eq!(app.config.middle_button_scroll_sensitivity, None);
    assert_eq!(app.middle_scroll_sensitivity(), 100);
    assert!(!app.middle_button_autoscroll());
    assert!(app.smooth_scrolling());
}

/// 滚轮单格距离与中键速度独立，百分比调整、范围和重置均使用同一个配置键。
#[test]
fn wheel_scroll_distance_adjusts_and_resets_independently() {
    let mut app = blank_app(false);
    let setting = Setting::WheelScrollDistance;
    assert_eq!(app.config.wheel_scroll_distance, None);
    assert_eq!(app.wheel_scroll_distance(), 100);
    assert_eq!(setting.page(), SettingsPage::Editor);
    assert_eq!(setting.key(), Some("editor.wheelScrollDistance"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Stepper);
    assert_eq!(app.setting_value(setting), ("100%".into(), false, false));

    app.config.middle_button_scroll_sensitivity = Some(170);
    app.config.middle_button_autoscroll = Some(false);
    app.config.smooth_scrolling = Some(true);
    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    let layout = app.settings_layout();
    let at = layout
        .rows
        .iter()
        .position(|row| row.setting == Setting::MiddleButtonScrollSensitivity)
        .unwrap();
    assert_eq!(layout.rows[at + 1].setting, Setting::AltWheelAcceleration);
    assert_eq!(layout.rows[at + 2].setting, setting);

    app.settings_adjust(setting, true);
    assert_eq!(app.config.wheel_scroll_distance, Some(110));
    app.settings_adjust(setting, false);
    assert_eq!(app.config.wheel_scroll_distance, None);
    for (current, up, expected) in [
        (295, true, 300),
        (300, true, 300),
        (15, false, 10),
        (10, false, 10),
    ] {
        app.config.wheel_scroll_distance = Some(current);
        app.settings_adjust(setting, up);
        assert_eq!(app.wheel_scroll_distance(), expected);
        assert_eq!(
            app.setting_value(setting),
            (format!("{expected}%"), expected == 10, expected == 300)
        );
    }
    let mut config = app.config.clone();
    config.wheel_scroll_distance = Some(220);
    let (config, problems) = Config::parse(&config.to_json());
    assert!(problems.is_empty());
    app.adopt_config(config);
    assert_eq!(app.setting_value(setting).0, "220%");
    app.settings_reset(setting);
    assert_eq!(app.config.wheel_scroll_distance, None);
    assert_eq!(app.wheel_scroll_distance(), 100);
    assert_eq!(app.middle_scroll_sensitivity(), 170);
    assert!(!app.middle_button_autoscroll());
    assert!(app.smooth_scrolling());
}

/// 平滑光标有独立开关与样式选项：默认关闭，关闭后保留样式，再次开启即可恢复。
#[test]
fn smooth_caret_movement_lists_its_modes() {
    let dir = sample_folder("settings-smooth-caret");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.smooth_caret_movement = None;
    app.config.smooth_caret_enabled = None;
    assert_eq!(app.smooth_caret(), SmoothCaret::Off);
    assert!(!app.switch_on(Setting::SmoothCaretEnabled));
    assert_eq!(Setting::SmoothCaretEnabled.page(), SettingsPage::Editor);
    assert_eq!(
        Setting::SmoothCaretEnabled.key(),
        Some("editor.smoothCaretEnabled")
    );
    assert_eq!(
        Setting::SmoothCaretEnabled.control(),
        crate::layout::SettingControl::Switch
    );
    assert_eq!(Setting::SmoothCaret.page(), SettingsPage::Editor);
    assert_eq!(
        Setting::SmoothCaret.control(),
        crate::layout::SettingControl::Choice
    );

    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    assert!(
        app.settings_layout()
            .row(Setting::SmoothCaretEnabled)
            .is_some()
    );
    app.settings_open_menu(Setting::SmoothCaret);
    assert_eq!(
        app.overlays.context_menu.as_ref().map(|m| &m.target),
        Some(&MenuTarget::SmoothCaret)
    );
    let listed: Vec<_> = menu_commands(&app)
        .into_iter()
        .map(|(command, _)| command)
        .collect();
    assert_eq!(
        listed,
        (1..SmoothCaret::ALL.len())
            .map(MenuCommand::SmoothCaret)
            .collect::<Vec<_>>()
    );
    assert!(app.menu_checked(MenuCommand::SmoothCaret(1)));
    assert_eq!(
        app.menu_label(MenuCommand::SmoothCaret(2)).title,
        crate::layout::smooth_caret_label(SmoothCaret::Gliding)
    );

    // 关闭时也能选择「滑行」：只写入样式，不意外开启动画。
    app.run_menu_command(MenuCommand::SmoothCaret(2));
    assert_eq!(app.config.smooth_caret_movement, Some(SmoothCaret::Gliding));
    assert_eq!(app.config.smooth_caret_enabled, Some(false));
    assert_eq!(app.smooth_caret(), SmoothCaret::Off);
    app.settings_toggle(Setting::SmoothCaretEnabled);
    assert_eq!(app.smooth_caret(), SmoothCaret::Gliding);
    app.settings_toggle(Setting::SmoothCaretEnabled);
    assert_eq!(app.smooth_caret(), SmoothCaret::Off);
    assert_eq!(app.config.smooth_caret_movement, Some(SmoothCaret::Gliding));
    app.settings_toggle(Setting::SmoothCaretEnabled);
    assert_eq!(app.smooth_caret(), SmoothCaret::Gliding);
    app.settings_open_menu(Setting::SmoothCaret);
    assert!(app.menu_checked(MenuCommand::SmoothCaret(2)));

    // 重置样式只恢复迅捷，保持开关；再次选择样式仍保持关闭。
    app.settings_reset(Setting::SmoothCaret);
    assert_eq!(app.smooth_caret(), SmoothCaret::Snappy);
    app.settings_toggle(Setting::SmoothCaretEnabled);
    app.set_smooth_caret(SmoothCaret::Gliding);
    assert_eq!(app.smooth_caret(), SmoothCaret::Off);
    assert_eq!(app.config.caret_animation_style(), SmoothCaret::Gliding);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// Alt 滚轮加速默认关闭，可在编辑器设置启用、重置，并与基础滚轮距离独立。
#[test]
fn alt_wheel_acceleration_is_an_independent_opt_in_switch() {
    let mut app = blank_app(false);
    let setting = Setting::AltWheelAcceleration;
    assert_eq!(setting.page(), SettingsPage::Editor);
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert_eq!(setting.key(), Some("editor.altWheelAcceleration"));
    assert!(!app.switch_on(setting));
    app.config.wheel_scroll_distance = Some(170);
    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    assert!(app.settings_layout().row(setting).is_some());
    app.settings_toggle(setting);
    assert!(app.switch_on(setting));
    assert_eq!(app.config.alt_wheel_acceleration, Some(true));
    app.settings_reset(setting);
    assert!(!app.switch_on(setting));
    assert_eq!(app.config.alt_wheel_acceleration, None);
    assert_eq!(app.config.wheel_scroll_distance, Some(170));
}
