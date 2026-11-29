//! 颜色槽完整性、RGBA 无损转换和按主题隔离的覆盖回归。

use std::collections::HashSet;
use std::sync::Arc;

use super::*;

#[test]
fn every_color_key_is_unique_and_edits_only_its_slot() {
    let mut names = HashSet::new();
    let base = super::super::WINC_NIGHT.clone();
    for (index, &key) in ColorKey::ALL.iter().enumerate() {
        assert!(names.insert(key.key()), "{}", key.key());
        assert_eq!(ColorKey::from_key(key.key()), Some(key));
        assert!(ColorGroup::ALL.contains(&key.group()));
        let mut palette = base.clone();
        let value = unpack_color(0x12345600 | index as u32);
        key.set(&mut palette, value);
        for &other in ColorKey::ALL {
            let expected = if other == key {
                value
            } else {
                // 修改基础色可以改变其他槽的继承值，但不能替它们写入覆盖。
                assert_eq!(other.override_color(&palette), None);
                if other.is_inherited() {
                    other.default_color(&palette, None)
                } else {
                    other.get(&base)
                }
            };
            assert_eq!(
                other.get(&palette),
                expected,
                "{} -> {}",
                key.key(),
                other.key()
            );
        }
    }
    assert_eq!(ColorKey::from_key("unknown_color"), None);
    for &group in ColorGroup::ALL {
        assert!(ColorKey::ALL.iter().any(|key| key.group() == group));
    }
}

#[test]
fn rgba_conversion_preserves_every_channel_and_alpha_byte() {
    for byte in 0_u32..=255 {
        for value in [byte << 24, byte << 16, byte << 8, byte, 0x12345600 | byte] {
            assert_eq!(pack_color(unpack_color(value)), value);
        }
    }
}

#[test]
fn resolved_colors_are_isolated_by_theme_and_leave_builtins_unchanged() {
    use winc_config::Config;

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
    let base = palette_by_id("winc-night").unwrap();
    let app = crate::app::App::new(
        winc_editor::Editor::default(),
        None,
        crate::bench::Bench::from_env(),
        config,
    );
    for theme in super::super::LIGHT_THEMES
        .iter()
        .chain(&super::super::DARK_THEMES)
    {
        let resolved = app.resolved_theme_palette(theme.id).unwrap();
        assert_eq!(resolved.dark, theme.palette.dark);
        for &key in ColorKey::ALL {
            let saved = app.config.theme_colors.get(theme.id);
            let expected = saved.and_then(|values| values.get(key.key())).map_or_else(
                || key.default_color(theme.palette, saved),
                |&v| unpack_color(v),
            );
            assert_eq!(key.get(&resolved), expected, "{}: {}", theme.id, key.key());
        }
    }
    assert_eq!(base.editor_bg, super::super::WINC_NIGHT.editor_bg);
    assert!(app.resolved_theme_palette("missing-theme").is_none());
}

#[test]
fn preview_and_syntax_slots_inherit_the_saved_base_but_can_override_it() {
    let mut palette = palette_by_id("winc-day").unwrap().clone();
    let custom = Color::hex(0x723be9);
    ColorKey::Text.set(&mut palette, custom);
    ColorKey::EditorBg.set(&mut palette, Color::hex(0x152639));
    ColorKey::SyntaxBuiltin.set(&mut palette, custom);
    assert_eq!(ColorKey::MarkdownH1.get(&palette), custom);
    assert_eq!(palette.markdown_colors().code_block, custom.alpha(0.04));
    assert_eq!(palette.markdown_bg(), palette.editor_bg);
    assert_eq!(palette.token(winc_syntax::TokenKind::Type), custom);

    let override_color = Color::hex(0xe0356a);
    ColorKey::MarkdownH1.set(&mut palette, override_color);
    ColorKey::MarkdownBg.set(&mut palette, override_color);
    ColorKey::SyntaxType.set(&mut palette, override_color);
    ColorKey::IconRust.set(&mut palette, override_color);
    assert_eq!(palette.markdown_colors().headings[0], Some(override_color));
    assert_eq!(palette.markdown_colors().headings[1], None);
    assert_eq!(palette.markdown_bg(), override_color);
    assert_ne!(palette.editor_bg, override_color);
    assert_eq!(ColorKey::MermaidLabelBg.get(&palette), override_color);
    assert_eq!(palette.token(winc_syntax::TokenKind::Type), override_color);
    assert_eq!(palette.token(winc_syntax::TokenKind::Builtin), custom);
    assert_eq!(palette.file_icon("main.rs").1, override_color);
    assert_eq!(
        palette.language_icon(winc_syntax::find("rust").unwrap()).1,
        override_color
    );
    assert_ne!(palette.file_icon("main.py").1, override_color);
}

#[test]
fn adopting_color_changes_replaces_owned_palette_and_restores_defaults() {
    use winc_config::{Config, ThemeChoice};

    let mut app = crate::app::App::new(
        winc_editor::Editor::default(),
        None,
        crate::bench::Bench::from_env(),
        Config::default(),
    );
    let old = Arc::downgrade(&app.palette);
    let mut config = app.config.clone();
    config.theme = Some(ThemeChoice::Dark);
    config.dark_theme = Some("winc-night".into());
    config.theme_colors.insert(
        "winc-night".into(),
        BTreeMap::from([("syntax_keyword".into(), 0x12345678)]),
    );
    app.adopt_config(config);
    assert!(old.upgrade().is_none(), "replaced palettes must not leak");
    assert_eq!(pack_color(app.palette.syntax_keyword), 0x12345678);
    let mut config = app.config.clone();
    config.theme_colors.clear();
    app.adopt_config(config);
    for &key in ColorKey::ALL {
        assert_eq!(
            key.get(&app.palette),
            key.get(&super::super::WINC_NIGHT),
            "{}",
            key.key()
        );
    }
}
