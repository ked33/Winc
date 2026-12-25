//! 颜色编辑的输入校验、主题隔离、恢复和分类搜索。

use super::*;
use crate::theme::colors::{ColorGroup, ColorKey, pack_color, unpack_color};
use std::collections::BTreeMap;

fn type_color(app: &mut App, key: ColorKey, text: &str) {
    app.settings_start_editing(Setting::ThemeColor(key));
    app.edit_field(|field| {
        field.set_text(text);
        true
    });
    app.settings_commit_field();
}

#[test]
fn invalid_color_keeps_editing_and_never_changes_the_configuration() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_set_color_theme(Some("sky"));
    let key = ColorKey::EditorBg;
    let before = app.config.theme_colors.clone();
    for text in ["", "112233", "#123", "#GG0000", "#123456789"] {
        type_color(&mut app, key, text);
        assert_eq!(app.config.theme_colors, before);
        assert_eq!(app.focus, Focus::Setting);
        assert!(app.settings.editing.is_some());
        assert!(app.settings.error.is_some());
        app.settings_cancel_field();
    }
    type_color(&mut app, key, "#invalid");
    app.settings_leave_field();
    assert!(app.settings.editing.is_none());
    assert!(app.settings.error.is_some());
    assert_eq!(app.config.theme_colors, before);
}

#[test]
fn color_overrides_are_isolated_and_reset_at_the_requested_scope() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_set_color_theme(Some("sky"));
    let key = ColorKey::EditorBg;
    let base = app.settings_color_value(key);
    type_color(&mut app, key, &winc_config::format_theme_color(base));
    assert!(app.config.theme_colors.is_empty());

    type_color(&mut app, key, " #12345680 ");
    assert_eq!(app.config.theme_colors["sky"][key.key()], 0x12345680);
    type_color(&mut app, ColorKey::Text, "#556677");
    app.settings_set_color_theme(Some("ink"));
    assert_eq!(
        app.settings_color_value(key),
        pack_color(key.get(&app.appearance.themes.by_id("ink").unwrap().palette))
    );
    type_color(&mut app, key, "#ABCDEF");
    app.settings_reset(Setting::ThemeColor(key));
    assert!(!app.config.theme_colors.contains_key("ink"));
    assert_eq!(app.config.theme_colors["sky"].len(), 2);
    type_color(&mut app, key, "#ABCDEF");
    app.settings_set_color_theme(Some("sky"));
    app.settings_reset(Setting::ThemeColor(key));
    assert!(!app.config.theme_colors["sky"].contains_key(key.key()));
    app.settings_reset_theme_colors();
    assert!(!app.config.theme_colors.contains_key("sky"));
    assert_eq!(app.config.theme_colors["ink"][key.key()], 0xABCDEFFF);
}

#[test]
fn color_editing_locks_the_theme_until_commit_or_cancel() {
    let mut app = blank_app(false);
    app.open_settings();
    app.set_theme_choice(winc_config::ThemeChoice::Light);
    let id = app.settings_color_theme().id.to_string();
    let key = ColorKey::EditorBg;
    app.settings_start_editing(Setting::ThemeColor(key));
    app.edit_field(|field| {
        field.set_text("#123456");
        true
    });
    // 模拟系统或另一窗口改变外观，不经过用户主动切换时的字段提交。
    app.set_theme(winit::window::Theme::Dark);
    assert_eq!(app.settings_color_theme().id, id);
    app.settings_commit_field();
    assert_eq!(app.config.theme_colors[id.as_str()][key.key()], 0x123456FF);
    assert!(app.settings.editing_color_theme.is_none());
    app.set_named_theme(true, 0);
    assert_eq!(
        app.settings_color_theme().id,
        app.appearance.themes.list(true)[0].id
    );
}

#[test]
fn categories_limit_rows_but_search_reaches_every_color() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_show_page(SettingsPage::Appearance);
    for (i, &group) in ColorGroup::ALL.iter().enumerate() {
        app.settings_set_color_group(i);
        let rows: Vec<_> = app
            .settings_layout()
            .rows
            .iter()
            .filter_map(|row| {
                if let Setting::ThemeColor(key) = row.setting {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        let expected: Vec<_> = ColorKey::ALL
            .iter()
            .copied()
            .filter(|key| key.group() == group)
            .collect();
        assert_eq!(rows, expected);
        assert!(rows.len() < ColorKey::ALL.len());
    }
    app.settings_set_color_group(0);
    app.focus_settings_search();
    app.edit_field(|field| {
        field.set_text("ansi_bright_white");
        true
    });
    assert!(
        app.settings_layout()
            .row(Setting::ThemeColor(ColorKey::AnsiBrightWhite))
            .is_some()
    );
    app.settings_enter_results();
    app.settings_show_page(SettingsPage::Appearance);
    assert_eq!(app.settings_color_group(), ColorGroup::Terminal);
    assert!(
        app.settings_layout()
            .row(Setting::ThemeColor(ColorKey::AnsiBrightWhite))
            .is_some()
    );
}

#[test]
fn status_lock_inherits_global_hover_until_overridden_and_resets_independently() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_set_color_theme(Some("winc-day"));
    let lock = ColorKey::StatusLockBg;
    app.show_setting(Setting::ThemeColor(lock));
    assert_eq!(app.settings_color_group(), ColorGroup::StatusBar);
    assert_eq!(ColorKey::StatusMessage.group(), ColorGroup::StatusBar);
    type_color(&mut app, ColorKey::Hover, "#12345640");
    assert_eq!(app.settings_color_value(lock), 0x12345640);
    type_color(&mut app, ColorKey::StatusHoverBg, "#22334455");
    type_color(&mut app, lock, "#AA330080");
    type_color(&mut app, ColorKey::Hover, "#55667722");
    assert_eq!(app.settings_color_value(lock), 0xaa330080);
    app.settings_reset(Setting::ThemeColor(lock));
    assert_eq!(app.settings_color_value(lock), 0x55667722);
    assert_eq!(
        app.settings_color_value(ColorKey::StatusHoverBg),
        0x22334455
    );
}

#[test]
fn markdown_colors_show_theme_inheritance_and_reset_to_the_saved_base() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_set_color_theme(Some("winc-day"));
    type_color(&mut app, ColorKey::EditorBg, "#112233");
    type_color(&mut app, ColorKey::Text, "#445566");
    assert_eq!(app.settings_color_value(ColorKey::MarkdownBg), 0x112233ff);
    assert_eq!(app.settings_color_value(ColorKey::MarkdownH1), 0x445566ff);
    let key = ColorKey::MarkdownBg;
    type_color(&mut app, key, "#726354");
    assert_eq!(app.settings_color_value(key), 0x726354ff);
    assert_eq!(app.settings_color_value(ColorKey::EditorBg), 0x112233ff);
    app.settings_set_color_theme(Some("winc-night"));
    assert_ne!(app.settings_color_value(key), 0x726354ff);
    app.settings_set_color_theme(Some("winc-day"));
    app.settings_reset(Setting::ThemeColor(key));
    assert_eq!(app.settings_color_value(key), 0x112233ff);
    assert!(!app.config.theme_colors["winc-day"].contains_key(key.key()));
}

#[test]
fn color_field_uses_its_text_area_and_escape_discards_input() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings.motion = None;
    let setting = Setting::ThemeColor(ColorKey::EditorBg);
    app.show_setting(setting);
    app.settings_start_editing(setting);
    paint(&mut app);
    let layout = app.settings_layout();
    let row = layout.row(setting).unwrap();
    let parts = crate::layout::ColorParts::new(row.control);
    assert!(parts.swatch.right() <= parts.field.x);
    let point = (
        parts.field.x + parts.field.w / 2.0,
        parts.field.y + parts.field.h / 2.0,
    );
    assert_eq!(
        app.settings_part_at(point.0, point.1),
        Some(SettingsPart::Field(setting))
    );
    app.edit_field(|field| {
        field.set_text("#12345680");
        true
    });
    app.settings_cancel_field();
    assert!(app.config.theme_colors.is_empty());
    assert!(app.settings.editing_color_theme.is_none());
    assert_eq!(app.focus, Focus::Settings);
}

/// 点击实际布局中 HEX 输入框右侧的恢复按钮，覆盖坐标命中到鼠标事件的完整路径。
fn click_color_reset(app: &mut App, key: ColorKey) {
    let setting = Setting::ThemeColor(key);
    let layout = app.settings_layout();
    let row = layout.row(setting).unwrap();
    let parts = crate::layout::ColorParts::new(row.control);
    assert!(parts.field.w > 0.0 && parts.reset.w > 0.0);
    assert!(parts.field.right() <= parts.reset.x);
    assert!(parts.reset.right() <= row.control.right());
    let (x, y) = (
        parts.reset.x + parts.reset.w / 2.0,
        parts.reset.y + parts.reset.h / 2.0,
    );
    assert!(layout.body.contains(x, y));
    assert_eq!(
        app.settings_part_at(x, y),
        Some(SettingsPart::Reset(setting))
    );
    app.on_mouse_move(x, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
}

#[test]
fn each_color_has_a_separate_reset_button_even_at_its_default_value() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings.motion = None;
    // 遍历全部类别和颜色，默认值也有独立的按钮，不依赖曾经画出的「恢复默认」链接。
    for &key in ColorKey::ALL {
        app.show_setting(Setting::ThemeColor(key));
        let before = app.store.config_rev;
        click_color_reset(&mut app, key);
        assert!(app.config.theme_colors.is_empty(), "{}", key.key());
        assert_eq!(app.store.config_rev, before, "{}", key.key());
        assert!(app.settings.editing.is_none(), "{}", key.key());
    }
}

#[test]
fn clicking_a_color_reset_preserves_other_variables_and_other_themes() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings.motion = None;
    let key = ColorKey::EditorBg;
    app.settings_set_color_theme(Some("winc-day"));
    type_color(&mut app, key, "#11223380");
    let active_theme = app.settings_color_theme().id.to_string();
    app.settings_set_color_theme(Some("sky"));
    type_color(&mut app, key, "#ABCDEF");
    type_color(&mut app, ColorKey::Text, "#556677");
    let mut expected = app.config.theme_colors.clone();
    expected.get_mut("sky").unwrap().remove(key.key());
    let before_revision = app.store.config_rev;
    app.show_setting(Setting::ThemeColor(key));
    paint(&mut app);
    click_color_reset(&mut app, key);
    assert_eq!(app.config.theme_colors, expected);
    assert_eq!(
        app.config.theme_colors[active_theme.as_str()][key.key()],
        0x11223380
    );
    assert_eq!(app.store.config_rev, before_revision + 1);
    assert_eq!(
        app.settings_color_value(key),
        pack_color(key.get(&app.appearance.themes.by_id("sky").unwrap().palette))
    );
    // 恢复后仍保留按钮，再次点击不会保存无意义的配置变更。
    paint(&mut app);
    click_color_reset(&mut app, key);
    assert_eq!(app.config.theme_colors, expected);
    assert_eq!(app.store.config_rev, before_revision + 1);
}

#[test]
fn clicking_reset_discards_drafts_and_uses_the_theme_locked_when_editing_started() {
    for draft in ["#AABBCC80", "#invalid"] {
        let mut app = blank_app(false);
        app.open_settings();
        app.settings.motion = None;
        app.set_theme_choice(winc_config::ThemeChoice::Light);
        let original_theme = app.settings_color_theme().id.to_string();
        let key = ColorKey::EditorBg;
        type_color(&mut app, key, "#12345680");
        type_color(&mut app, ColorKey::Text, "#556677");
        app.settings_set_color_theme(Some("winc-night"));
        type_color(&mut app, key, "#ABCDEF");
        app.settings_set_color_theme(None);
        app.show_setting(Setting::ThemeColor(key));
        app.settings_start_editing(Setting::ThemeColor(key));
        app.edit_field(|field| {
            field.set_text(draft);
            true
        });
        // 模拟外部外观变化：当前配色变暗，编辑目标仍锁定为开始输入时的浅色主题。
        app.set_theme(winit::window::Theme::Dark);
        assert!(app.palette.dark);
        assert_eq!(
            app.settings.editing_color_theme.as_deref(),
            Some(original_theme.as_str())
        );
        let mut expected = app.config.theme_colors.clone();
        expected
            .get_mut(original_theme.as_str())
            .unwrap()
            .remove(key.key());
        let before_revision = app.store.config_rev;
        paint(&mut app);
        click_color_reset(&mut app, key);
        assert_eq!(app.config.theme_colors, expected, "{draft}");
        assert_eq!(app.store.config_rev, before_revision + 1, "{draft}");
        assert!(app.settings.editing.is_none());
        assert!(app.settings.editing_color_theme.is_none());
        assert!(app.settings.error.is_none());
        assert_eq!(app.focus, Focus::Settings);
    }
}

#[test]
fn resetting_an_uncommitted_default_color_does_not_save_the_draft() {
    for draft in ["#AABBCC80", "#invalid"] {
        let mut app = blank_app(false);
        app.open_settings();
        app.settings.motion = None;
        let key = ColorKey::EditorBg;
        app.show_setting(Setting::ThemeColor(key));
        app.settings_start_editing(Setting::ThemeColor(key));
        app.edit_field(|field| {
            field.set_text(draft);
            true
        });
        let before_revision = app.store.config_rev;
        paint(&mut app);
        click_color_reset(&mut app, key);
        assert!(app.config.theme_colors.is_empty(), "{draft}");
        assert_eq!(app.store.config_rev, before_revision, "{draft}");
        assert!(app.settings.editing.is_none());
        assert!(app.settings.editing_color_theme.is_none());
        assert!(app.settings.error.is_none());
        assert_eq!(app.focus, Focus::Settings);
    }
}

#[test]
fn resolved_colors_are_isolated_by_theme_and_leave_builtins_unchanged() {
    let mut config = Config::default();
    config.theme_colors.insert(
        "winc-night".into(),
        BTreeMap::from([
            ("editor_bg".into(), 0x11223380),
            ("diff_added_word".into(), 0x12345678),
            ("badge_10_text".into(), 0x456789ab),
            ("ansi_bright_white".into(), 0xabcdef00),
            ("future_color".into(), 0),
        ]),
    );
    let app = App::for_test(Editor::default(), config);
    let themes = &app.appearance.themes;
    for theme in themes.list(false).iter().chain(themes.list(true)) {
        let resolved = app.resolved_theme_palette(theme.id.as_ref()).unwrap();
        assert_eq!(resolved.dark, theme.palette.dark);
        for &key in ColorKey::ALL {
            let saved = app.config.theme_colors.get(theme.id.as_ref());
            let expected = saved.and_then(|values| values.get(key.key())).map_or_else(
                || key.default_color(&theme.palette, saved),
                |&v| unpack_color(v),
            );
            assert_eq!(key.get(&resolved), expected, "{}: {}", theme.id, key.key());
        }
    }
    assert_eq!(
        themes.by_id("winc-night").unwrap().palette.editor_bg,
        crate::theme::WINC_NIGHT.editor_bg
    );
    assert!(app.resolved_theme_palette("missing-theme").is_none());
}

#[test]
fn adopting_color_changes_replaces_owned_palette_and_restores_defaults() {
    let mut app = App::for_test(Editor::default(), Config::default());
    let base = Arc::clone(&app.palette);
    let mut config = app.config.clone();
    config.theme = Some(ThemeChoice::Dark);
    config.dark_theme = Some("winc-night".into());
    config.theme_colors.insert(
        "winc-night".into(),
        BTreeMap::from([("syntax_keyword".into(), 0x12345678)]),
    );
    app.adopt_config(config);
    assert!(!Arc::ptr_eq(&base, &app.palette));
    let old = Arc::downgrade(&app.palette);
    assert_eq!(pack_color(app.palette.syntax_keyword), 0x12345678);
    let mut config = app.config.clone();
    config.theme_colors.clear();
    app.adopt_config(config);
    assert!(old.upgrade().is_none(), "replaced palettes must not leak");
    for &key in ColorKey::ALL {
        assert_eq!(
            key.get(&app.palette),
            key.get(&crate::theme::WINC_NIGHT),
            "{}",
            key.key()
        );
    }
}
