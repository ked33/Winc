//! 颜色编辑的输入校验、主题隔离、恢复和分类搜索。

use super::*;
use crate::theme::colors::{ColorGroup, ColorKey, pack_color};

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
        pack_color(key.get(crate::theme::palette_by_id("ink").unwrap()))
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
    let id = app.settings_color_theme().id;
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
    assert_eq!(app.config.theme_colors[id][key.key()], 0x123456FF);
    assert!(app.settings.editing_color_theme.is_none());
    app.set_named_theme(true, 0);
    assert_eq!(
        app.settings_color_theme().id,
        crate::theme::themes(true)[0].id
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
