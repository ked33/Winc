//! 颜色槽完整性、RGBA 无损转换和按主题隔离的覆盖回归。

use std::collections::HashSet;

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
fn preview_and_syntax_slots_inherit_the_saved_base_but_can_override_it() {
    let mut palette = palette_by_id("winc-day").unwrap().clone();
    let custom = Color::hex(0x723be9);
    ColorKey::Text.set(&mut palette, custom);
    ColorKey::EditorBg.set(&mut palette, Color::hex(0x152639));
    ColorKey::SyntaxBuiltin.set(&mut palette, custom);
    assert_eq!(ColorKey::MarkdownH1.get(&palette), custom);
    assert_eq!(palette.markdown_colors().code_block, custom.alpha(0.04));
    assert_eq!(palette.markdown_bg(), palette.editor_bg);
    assert_eq!(
        palette.token(winc_syntax::TokenKind::Type, winc_syntax::TokenScope::PLAIN),
        custom
    );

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
    assert_eq!(
        palette.token(winc_syntax::TokenKind::Type, winc_syntax::TokenScope::PLAIN),
        override_color
    );
    assert_eq!(
        palette.token(
            winc_syntax::TokenKind::Builtin,
            winc_syntax::TokenScope::PLAIN
        ),
        custom
    );
    assert_eq!(palette.file_icon("main.rs").1, override_color);
    assert_eq!(
        palette.language_icon(winc_syntax::find("rust").unwrap()).1,
        override_color
    );
    assert_ne!(palette.file_icon("main.py").1, override_color);
}
