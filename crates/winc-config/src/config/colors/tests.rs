//! 主题颜色的严格 HEX 校验、配置往返和逐变量写回隔离。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::Config;

fn config(text: &str) -> Config {
    let (config, problems) = Config::parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    config
}

#[test]
fn hex_colors_require_explicit_ascii_rgb_or_rgba_and_preserve_alpha() {
    for (text, expected) in [
        ("#000000", 0x0000_00ff),
        ("#FFFFFF", 0xffff_ffff),
        ("#aBcDeF", 0xabcd_efff),
        ("#12345678", 0x1234_5678),
        ("#00000000", 0),
        ("#AbCdEfFF", 0xabcd_efff),
    ] {
        assert_eq!(parse_theme_color(text), Some(expected), "{text}");
        assert_eq!(
            parse_theme_color(&format_theme_color(expected)),
            Some(expected)
        );
    }
    assert_eq!(format_theme_color(0xabcd_efff), "#ABCDEF");
    assert_eq!(format_theme_color(0x1234_5600), "#12345600");
    assert_eq!(format_theme_color(0x0000_0001), "#00000001");
    for invalid in [
        "",
        "#",
        "ABCDEF",
        "#ABC",
        "#ABCD",
        "#ABCDE",
        "#ABCDEFG",
        "#1234567",
        "#123456789",
        " #123456",
        "#123456 ",
        "#123456\n",
        "#１２３",
        "＃123456",
        "#+12345",
        "#12_456",
        "0x123456",
        "#GG0000",
    ] {
        assert_eq!(parse_theme_color(invalid), None, "{invalid:?}");
    }
}

#[test]
fn theme_color_config_round_trips_unknown_names_and_unsets_as_one_setting() {
    let mut settings = config(
        r##"{
            "theme":"dark",
            "themeColors":{
                "winc-night":{"frame_bg":"#123456","shadow":"#abcdef80"},
                "future-theme":{"future.color":"#fedcbaFF"},
                "empty-theme":{}
            }
        }"##,
    );
    assert_eq!(settings.theme_colors["winc-night"]["frame_bg"], 0x1234_56ff);
    assert_eq!(settings.theme_colors["winc-night"]["shadow"], 0xabcd_ef80);
    assert_eq!(
        settings.theme_colors["future-theme"]["future.color"],
        0xfedc_baff
    );
    assert!(!settings.theme_colors.contains_key("empty-theme"));
    assert!(settings.is_set("themeColors"));
    let serialized = settings.to_json();
    assert!(serialized.contains("#ABCDEF80"));
    assert!(serialized.contains("#FEDCBA"));
    assert_eq!(config(&serialized), settings);

    settings.unset("themeColors");
    assert!(settings.theme_colors.is_empty());
    assert!(!settings.is_set("themeColors"));
    assert_eq!(settings.theme, Some(super::super::ThemeChoice::Dark));
}

#[test]
fn malformed_colors_are_reported_without_discarding_valid_siblings() {
    for invalid in ["null", "[]", "true", "42", "\"#123456\""] {
        let (settings, problems) = Config::parse(&format!("{{\"themeColors\":{invalid}}}"));
        assert!(settings.theme_colors.is_empty());
        assert_eq!(problems.len(), 1);
    }
    let (settings, problems) = Config::parse(
        r##"{"themeColors":{
            "":{},
            "bad-theme":42,
            "winc-night":{
                "":"#123456",
                "number":12,
                "short":"#123",
                "space":" #123456",
                "good":"#12345678"
            },
            "winc-day":{"good":"#ABCDEF"}
        }}"##,
    );
    assert_eq!(problems.len(), 6);
    assert_eq!(settings.theme_colors.len(), 2);
    assert_eq!(settings.theme_colors["winc-night"].len(), 1);
    assert_eq!(settings.theme_colors["winc-night"]["good"], 0x1234_5678);
    assert_eq!(settings.theme_colors["winc-day"]["good"], 0xabcd_efff);
}

#[test]
fn merge_updates_only_changed_leaves_and_retains_external_and_unknown_values() {
    let base = config(
        r##"{"themeColors":{
            "winc-night":{"frame_bg":"#101010","shadow":"#00000080","text":"#AAAAAA"},
            "winc-day":{"frame_bg":"#FFFFFF"}
        }}"##,
    );
    let mut edited = base.clone();
    edited
        .theme_colors
        .get_mut("winc-night")
        .unwrap()
        .insert("frame_bg".into(), 0x2020_20ff);
    edited
        .theme_colors
        .get_mut("winc-night")
        .unwrap()
        .remove("text");
    edited.theme_colors.remove("winc-day");
    edited.theme_colors.insert(
        "paper".into(),
        BTreeMap::from([("caret".into(), 0x0102_03ff)]),
    );
    let original = Json::parse(
        r##"{
            "winc-night":{
                "frame_bg":"#303030",
                "shadow":"#00000040",
                "text":"#BBBBBB",
                "future.color":{"custom":"untouched"}
            },
            "winc-day":{"frame_bg":"#EFEFEF","future":"#456789"},
            "future-theme":["not understood but retained"]
        }"##,
    )
    .unwrap();
    let merged = merge(&edited.theme_colors, &base.theme_colors, Some(&original)).unwrap();
    assert_eq!(
        merged
            .get("winc-night")
            .unwrap()
            .get("frame_bg")
            .unwrap()
            .as_str(),
        Some("#202020")
    );
    assert_eq!(
        merged
            .get("winc-night")
            .unwrap()
            .get("shadow")
            .unwrap()
            .as_str(),
        Some("#00000040")
    );
    assert!(merged.get("winc-night").unwrap().get("text").is_none());
    assert_eq!(
        merged.get("winc-night").unwrap().get("future.color"),
        original.get("winc-night").unwrap().get("future.color")
    );
    assert_eq!(
        merged.get("winc-day"),
        Some(&Json::object([("future", Json::String("#456789".into()))]))
    );
    assert_eq!(merged.get("future-theme"), original.get("future-theme"));
    assert_eq!(
        merged.get("paper").unwrap().get("caret").unwrap().as_str(),
        Some("#010203")
    );
}

#[test]
fn reset_prunes_only_empty_changed_themes_and_does_not_resurrect_external_deletions() {
    let base = config(r##"{"themeColors":{"winc-night":{"a":"#111111","b":"#222222"}}}"##);
    let mut edited = base.clone();
    edited
        .theme_colors
        .get_mut("winc-night")
        .unwrap()
        .insert("a".into(), 0x3333_33ff);
    let external = Json::parse(r##"{"winc-night":{"a":"#111111"},"unrelated":{}}"##).unwrap();
    let merged = merge(&edited.theme_colors, &base.theme_colors, Some(&external)).unwrap();
    assert!(merged.get("winc-night").unwrap().get("b").is_none());
    assert_eq!(merged.get("unrelated"), external.get("unrelated"));

    let original = write(&base.theme_colors).unwrap();
    assert_eq!(
        merge(&ThemeColors::new(), &base.theme_colors, Some(&original)),
        None
    );
    assert_eq!(merge(&base.theme_colors, &base.theme_colors, None), None);
    let invalid = Json::Bool(true);
    assert_eq!(
        merge(&ThemeColors::new(), &base.theme_colors, Some(&invalid)),
        Some(invalid)
    );
}

/// 每项文件测试拥有自己的目录，退出时只清理该目录。
struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("winc-theme-colors-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn save_to_merges_external_color_edits_and_returns_the_combined_configuration() {
    let dir = TestDir::new();
    let path = dir.0.join("config.json");
    let base = config(r##"{"themeColors":{"winc-night":{"text":"#AAAAAA","caret":"#111111"}}}"##);
    let mut edited = base.clone();
    edited
        .theme_colors
        .get_mut("winc-night")
        .unwrap()
        .insert("text".into(), 0xbbbb_bbff);
    std::fs::write(
        &path,
        r##"{
        "ui":{"size":15},
        "themeColors":{
            "winc-night":{"text":"#AAAAAA","caret":"#222222","future":"#01020380"},
            "future-theme":{"unknown":"#AABBCC"}
        },
        "unrelated":{"keep":true}
    }"##,
    )
    .unwrap();
    let saved = edited.save_to(&path, &base).unwrap();
    assert!(saved.backup.is_none());
    assert_eq!(saved.config.theme_colors["winc-night"]["text"], 0xbbbb_bbff);
    assert_eq!(
        saved.config.theme_colors["winc-night"]["caret"],
        0x2222_22ff
    );
    assert_eq!(
        saved.config.theme_colors["winc-night"]["future"],
        0x0102_0380
    );
    assert_eq!(
        saved.config.theme_colors["future-theme"]["unknown"],
        0xaabb_ccff
    );
    assert_eq!(saved.config.ui_size, Some(15.0));
    let text = std::fs::read_to_string(&path).unwrap();
    let root = Json::parse(&text).unwrap();
    assert_eq!(
        root.get("unrelated").unwrap().get("keep"),
        Some(&Json::Bool(true))
    );

    // 提交后的配置作为下一次基线：单项恢复只删除该颜色，不清空其他主题和变量。
    let mut reset = saved.config.clone();
    reset
        .theme_colors
        .get_mut("winc-night")
        .unwrap()
        .remove("text");
    let saved = reset.save_to(&path, &saved.config).unwrap();
    assert!(!saved.config.theme_colors["winc-night"].contains_key("text"));
    assert_eq!(
        saved.config.theme_colors["winc-night"]["caret"],
        0x2222_22ff
    );
    assert!(saved.config.theme_colors.contains_key("future-theme"));
}
