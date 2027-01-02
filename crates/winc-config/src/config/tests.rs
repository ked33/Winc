//! [`Config`] 的测试：各节的读入、校验、问题报告、序列化，以及写回时保留不认识的键。

use super::*;

/// 标签最大宽度默认不限制；0 和合法正值可往返保存，恢复默认只移除此项。
#[test]
fn tab_max_width_defaults_unlimited_round_trips_and_resets() {
    let key = "editor.tabMaxWidth";
    let (defaults, problems) = Config::parse("{}");
    assert!(problems.is_empty());
    assert_eq!(defaults.tab_max_width, None);
    assert!(!defaults.is_set(key));
    assert!(!defaults.to_json().contains("tabMaxWidth"));
    for width in [0, 80, 180, 4096] {
        let text = format!(r#"{{"editor":{{"tabMaxWidth":{width},"fullTabNames":false}}}}"#);
        let (mut config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.tab_max_width, Some(width));
        assert!(config.is_set(key));
        assert_eq!(Config::parse(&config.to_json()), (config.clone(), vec![]));
        config.unset(key);
        assert_eq!(config.tab_max_width, None);
        assert_eq!(config.full_tab_names, Some(false));
        assert!(!config.is_set(key));
    }
}

/// 宽度必须为不限制的 0 或 80–4096 的整数，不能偷偷舍入或钳制非法值。
#[test]
fn tab_max_width_rejects_invalid_type_fraction_and_range() {
    for value in [
        "-1", "1", "79", "4097", "120.5", "true", "null", r#""180""#, "[]", "{}",
    ] {
        let text = format!(r#"{{"editor":{{"tabMaxWidth":{value}}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert_eq!(config.tab_max_width, None, "{value}");
        assert_eq!(problems.len(), 1, "{value}: {problems:?}");
        assert!(problems[0].contains("editor.tabMaxWidth"), "{value}");
    }
}

/// 用户配置补全给出最大宽度键和表示不限制的数值 0。
#[test]
fn tab_max_width_is_completed_as_a_numeric_user_setting() {
    let text = r#"{"editor":{ }}"#;
    let completion = ConfigFile::User
        .complete(text, text.find(' ').unwrap(), std::iter::empty())
        .unwrap();
    assert!(
        completion
            .items
            .iter()
            .any(|item| item.label == "tabMaxWidth")
    );
    let text = r#"{"editor":{"tabMaxWidth": }}"#;
    let completion = ConfigFile::User
        .complete(text, text.find(' ').unwrap(), std::iter::empty())
        .unwrap();
    let values: Vec<_> = completion
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(values, ["0"]);
}

/// 多行标签默认开启；显式开关可往返保存，恢复默认只清除这一项。
#[test]
fn wrap_tabs_defaults_on_round_trips_and_resets() {
    let key = "editor.wrapTabs";
    let (defaults, problems) = Config::parse("{}");
    assert!(problems.is_empty());
    assert_eq!(defaults.wrap_tabs, None);
    assert!(defaults.wrap_tabs.unwrap_or(true));
    assert!(!defaults.is_set(key));
    assert!(!defaults.to_json().contains("wrapTabs"));
    for enabled in [false, true] {
        let text = format!(r#"{{"editor":{{"wrapTabs":{enabled},"fullTabNames":false}}}}"#);
        let (mut config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.wrap_tabs, Some(enabled));
        assert!(config.is_set(key));
        assert_eq!(Config::parse(&config.to_json()), (config.clone(), vec![]));
        config.unset(key);
        assert_eq!(config.wrap_tabs, None);
        assert_eq!(config.full_tab_names, Some(false));
        assert!(!config.is_set(key));
        assert!(!config.to_json().contains("wrapTabs"));
    }
    for value in ["null", "1", r#""true""#, "[]", "{}"] {
        let text = format!(r#"{{"editor":{{"wrapTabs":{value}}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert_eq!(config.wrap_tabs, None, "{value}");
        assert_eq!(problems.len(), 1, "{value}");
        assert!(problems[0].contains(key), "{value}");
    }
}

/// 配置文件补全给出多行标签的键及布尔取值。
#[test]
fn wrap_tabs_is_completed_as_a_boolean_user_setting() {
    let text = r#"{"editor":{ }}"#;
    let completion = ConfigFile::User
        .complete(text, text.find(' ').unwrap(), std::iter::empty())
        .unwrap();
    assert!(completion.items.iter().any(|item| item.label == "wrapTabs"));

    let text = r#"{"editor":{"wrapTabs": }}"#;
    let completion = ConfigFile::User
        .complete(text, text.find(' ').unwrap(), std::iter::empty())
        .unwrap();
    let values: Vec<_> = completion
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(values, ["true", "false"]);
}

/// 旧选区工具栏开关不影响格式菜单，也不在读取旧配置时报告未知设置。
#[test]
fn the_retired_markdown_selection_toolbar_setting_is_ignored() {
    for enabled in [false, true] {
        let text = format!(r#"{{"markdown":{{"selectionToolbar":{enabled}}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert!(problems.is_empty());
        assert_eq!(config, Config::default());
        assert!(!config.to_json().contains("selectionToolbar"));
    }
}

#[test]
fn leading_whitespace_round_trips() {
    let input = r#"{"editor":{"renderWhitespace":"leading"}}"#;
    let (config, problems) = Config::parse(input);
    assert!(problems.is_empty());
    assert_eq!(config.render_whitespace, Some(RenderWhitespace::Leading));
    assert_eq!(Json::parse(&config.to_json()), Json::parse(input));
}

#[test]
fn auto_pair_switches_round_trip_independently() {
    for pair in AutoPair::ALL {
        for enabled in [false, true] {
            let mut config = Config::default();
            config.auto_pairs.set(pair, Some(enabled));
            assert!(config.is_set(pair.key()));
            assert_eq!(Config::parse(&config.to_json()), (config.clone(), vec![]));
            for other in AutoPair::ALL {
                assert_eq!(config.auto_pairs.enabled(other), other != pair || enabled);
            }
            config.unset(pair.key());
            assert_eq!(config, Config::default());
        }
    }

    let (config, problems) = Config::parse(r#"{"editor":{"autoPairBrackets":"false"}}"#);
    assert_eq!(config, Config::default());
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains(AutoPair::Brackets.key()));
}

/// `editor.autoSave` 读三个取值，也读早先版本的开关。
#[test]
fn auto_save_reads_its_values_and_the_old_switch() {
    for (value, expected) in [
        (r#""off""#, AutoSave::Off),
        (r#""onFocusChange""#, AutoSave::OnFocusChange),
        (r#""afterDelay""#, AutoSave::AfterDelay),
        ("true", AutoSave::OnFocusChange),
        ("false", AutoSave::Off),
    ] {
        let (config, problems) = Config::parse(&format!(r#"{{"editor":{{"autoSave":{value}}}}}"#));
        assert!(problems.is_empty(), "{value}");
        assert_eq!(config.auto_save, Some(expected));
        assert_eq!(Config::parse(&config.to_json()).0, config);
    }
    let (config, problems) = Config::parse(r#"{"editor":{"autoSave":"always"}}"#);
    assert_eq!(config.auto_save, None);
    assert!(!problems.is_empty());
}

/// 中键连续滚动保留默认未设置状态，显式偏好可往返写入；恢复默认只移除此键。
#[test]
fn middle_button_autoscroll_round_trips_and_resets() {
    let key = "editor.middleButtonAutoscroll";
    let (defaults, problems) = Config::parse("{}");
    assert!(problems.is_empty());
    assert_eq!(defaults.middle_button_autoscroll, None);
    assert!(!defaults.is_set(key));
    assert!(!defaults.to_json().contains("middleButtonAutoscroll"));
    for enabled in [false, true] {
        let text = format!(
            r#"{{"editor":{{"middleButtonAutoscroll":{enabled},"smoothScrolling":true}}}}"#
        );
        let (mut config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.middle_button_autoscroll, Some(enabled));
        assert!(config.is_set(key));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset(key);
        assert_eq!(config.middle_button_autoscroll, None);
        assert_eq!(config.smooth_scrolling, Some(true));
        assert!(!config.to_json().contains("middleButtonAutoscroll"));
    }
    let (config, problems) = Config::parse(r#"{"editor":{"middleButtonAutoscroll":"true"}}"#);
    assert_eq!(config.middle_button_autoscroll, None);
    assert!(!problems.is_empty());
}

/// 灵敏度沿用数值配置的范围校验和小数取整，读写或恢复默认不改变独立开关。
#[test]
fn middle_button_scroll_sensitivity_validates_round_trips_and_unsets() {
    let key = "editor.middleButtonScrollSensitivity";
    let defaults = Config::default();
    assert_eq!(defaults.middle_button_scroll_sensitivity, None);
    assert!(!defaults.is_set(key));
    assert!(!defaults.to_json().contains("middleButtonScrollSensitivity"));
    for (value, expected) in [("10", 10), ("100", 100), ("300", 300), ("149.5", 150)] {
        let text = format!(
            r#"{{"editor":{{"middleButtonScrollSensitivity":{value},"middleButtonAutoscroll":false}}}}"#
        );
        let (mut config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{value}: {problems:?}");
        assert_eq!(config.middle_button_scroll_sensitivity, Some(expected));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset(key);
        assert_eq!(config.middle_button_scroll_sensitivity, None);
        assert_eq!(config.middle_button_autoscroll, Some(false));
        assert!(!config.to_json().contains("middleButtonScrollSensitivity"));
    }
    for value in ["9", "301", "-1", "true", "null", r#""100""#] {
        let text = format!(r#"{{"editor":{{"middleButtonScrollSensitivity":{value}}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert_eq!(config.middle_button_scroll_sensitivity, None, "{value}");
        assert!(!problems.is_empty(), "{value}");
    }
}

/// 滚轮距离独立持久化，范围检查和重置不改变中键速度或开关。
#[test]
fn wheel_scroll_distance_validates_round_trips_and_unsets() {
    let key = "editor.wheelScrollDistance";
    let defaults = Config::default();
    assert_eq!(defaults.wheel_scroll_distance, None);
    assert!(!defaults.is_set(key));
    assert!(!defaults.to_json().contains("wheelScrollDistance"));
    for (value, expected) in [("10", 10), ("100", 100), ("300", 300), ("149.5", 150)] {
        let text = format!(
            r#"{{"editor":{{"wheelScrollDistance":{value},"middleButtonAutoscroll":false,"middleButtonScrollSensitivity":170}}}}"#
        );
        let (mut config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{value}: {problems:?}");
        assert_eq!(config.wheel_scroll_distance, Some(expected));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset(key);
        assert_eq!(config.wheel_scroll_distance, None);
        assert_eq!(config.middle_button_autoscroll, Some(false));
        assert_eq!(config.middle_button_scroll_sensitivity, Some(170));
        assert!(!config.to_json().contains("wheelScrollDistance"));
    }
    for value in ["9", "301", "-1", "true", "null", r#""100""#] {
        let text = format!(r#"{{"editor":{{"wheelScrollDistance":{value}}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert_eq!(config.wheel_scroll_distance, None, "{value}");
        assert!(!problems.is_empty(), "{value}");
    }
}

/// `editor.smoothCaretMovement` 读三个取值，其他值报告问题并忽略。
#[test]
fn smooth_caret_movement_reads_its_values() {
    assert_eq!(Config::default().smooth_caret_movement, None);
    for (value, expected) in [
        ("off", SmoothCaret::Off),
        ("snappy", SmoothCaret::Snappy),
        ("gliding", SmoothCaret::Gliding),
    ] {
        let text = format!(r#"{{"editor":{{"smoothCaretMovement":"{value}"}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{value}");
        assert_eq!(config.smooth_caret_movement, Some(expected));
        assert_eq!(Config::parse(&config.to_json()).0, config);
    }
    let (config, problems) = Config::parse(r#"{"editor":{"smoothCaretMovement":"smooth"}}"#);
    assert_eq!(config.smooth_caret_movement, None);
    assert!(!problems.is_empty());
}

/// 独立开关兼容旧样式配置；显式关闭后样式仍保存，开关与样式可分别导入导出。
#[test]
fn smooth_caret_switch_preserves_legacy_preferences_and_round_trips() {
    for (editor, enabled, style) in [
        (r#"{}"#, false, SmoothCaret::Snappy),
        (
            r#"{"smoothCaretMovement":"off"}"#,
            false,
            SmoothCaret::Snappy,
        ),
        (
            r#"{"smoothCaretMovement":"snappy"}"#,
            true,
            SmoothCaret::Snappy,
        ),
        (
            r#"{"smoothCaretMovement":"gliding"}"#,
            true,
            SmoothCaret::Gliding,
        ),
        (r#"{"smoothCaretEnabled":true}"#, true, SmoothCaret::Snappy),
        (
            r#"{"smoothCaretEnabled":false,"smoothCaretMovement":"gliding"}"#,
            false,
            SmoothCaret::Gliding,
        ),
        (
            r#"{"smoothCaretEnabled":true,"smoothCaretMovement":"off"}"#,
            true,
            SmoothCaret::Snappy,
        ),
    ] {
        let (config, problems) = Config::parse(&format!(r#"{{"editor":{editor}}}"#));
        assert!(problems.is_empty(), "{editor}: {problems:?}");
        assert_eq!(config.caret_animations_enabled(), enabled, "{editor}");
        assert_eq!(config.caret_animation_style(), style, "{editor}");
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
    }
    let (config, problems) = Config::parse(r#"{"editor":{"smoothCaretEnabled":"true"}}"#);
    assert_eq!(config.smooth_caret_enabled, None);
    assert!(!config.caret_animations_enabled());
    assert!(!problems.is_empty());
}

/// 图片亮度缺省为 70%；边界、小数取整、持久化和恢复默认均保持百分比语义。
#[test]
fn markdown_image_brightness_validates_round_trips_and_unsets() {
    let default = Config::default();
    assert_eq!(default.markdown_image_brightness(), 70);
    assert!(!default.is_set("markdown.imageBrightness"));
    assert!(!default.to_json().contains("imageBrightness"));
    for (value, expected) in [("0", 0), ("70", 70), ("100", 100), ("72.6", 73)] {
        let source = format!(r#"{{"markdown":{{"imageBrightness":{value}}}}}"#);
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty(), "{value}: {problems:?}");
        assert_eq!(config.markdown_image_brightness, Some(expected));
        assert_eq!(config.markdown_image_brightness(), expected);
        assert!(config.is_set("markdown.imageBrightness"));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset("markdown.imageBrightness");
        assert_eq!(config.markdown_image_brightness, None);
        assert_eq!(config.markdown_image_brightness(), 70);
        assert!(!config.to_json().contains("imageBrightness"));
    }
    for value in ["-1", "101", "100.1", "true", r#""70""#] {
        let source = format!(r#"{{"markdown":{{"imageBrightness":{value}}}}}"#);
        let (config, problems) = Config::parse(&source);
        assert_eq!(config.markdown_image_brightness, None, "{value}");
        assert_eq!(config.markdown_image_brightness(), 70, "{value}");
        assert!(!problems.is_empty(), "{value}");
    }
}

/// 预览缓存缺省保留，显式值校验为布尔值，持久化和恢复默认不丢失语义。
#[test]
fn markdown_preview_cache_round_trips_and_unsets() {
    let default = Config::default();
    assert_eq!(default.markdown_keep_preview_cache, None);
    assert!(!default.is_set("markdown.keepPreviewCache"));
    assert!(!default.to_json().contains("keepPreviewCache"));
    for enabled in [true, false] {
        let source = format!(r#"{{"markdown":{{"keepPreviewCache":{enabled}}}}}"#);
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_keep_preview_cache, Some(enabled));
        assert!(config.is_set("markdown.keepPreviewCache"));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset("markdown.keepPreviewCache");
        assert_eq!(config.markdown_keep_preview_cache, None);
        assert!(!config.to_json().contains("keepPreviewCache"));
    }
    let (config, problems) = Config::parse(r#"{"markdown":{"keepPreviewCache":"true"}}"#);
    assert_eq!(config.markdown_keep_preview_cache, None);
    assert!(!problems.is_empty());
}

/// 离屏精排默认继续；显式开关可持久化、重新加载和恢复默认，只接受布尔值。
#[test]
fn markdown_stop_offscreen_layout_is_opt_in_and_round_trips() {
    let default = Config::default();
    assert_eq!(default.markdown_stop_offscreen_layout, None);
    assert!(!default.is_set("markdown.stopOffscreenLayout"));
    assert!(!default.to_json().contains("stopOffscreenLayout"));
    for enabled in [true, false] {
        let source = format!(r#"{{"markdown":{{"stopOffscreenLayout":{enabled}}}}}"#);
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_stop_offscreen_layout, Some(enabled));
        assert!(config.is_set("markdown.stopOffscreenLayout"));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset("markdown.stopOffscreenLayout");
        assert_eq!(config.markdown_stop_offscreen_layout, None);
        assert!(!config.to_json().contains("stopOffscreenLayout"));
    }
    let (config, problems) = Config::parse(r#"{"markdown":{"stopOffscreenLayout":"true"}}"#);
    assert_eq!(config.markdown_stop_offscreen_layout, None);
    assert!(!problems.is_empty());
}

#[test]
fn markdown_multi_cursor_round_trips_and_resets_to_default() {
    let default = Config::default();
    assert_eq!(default.markdown_multi_cursor, None);
    assert!(!default.to_json().contains("multiCursor"));
    for enabled in [true, false] {
        let source = format!(r#"{{"markdown":{{"multiCursor":{enabled}}}}}"#);
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_multi_cursor, Some(enabled));
        assert!(config.is_set("markdown.multiCursor"));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset("markdown.multiCursor");
        assert_eq!(config.markdown_multi_cursor, None);
    }
}

/// 预览诊断默认不保存，显式开关按布尔值校验，写回与恢复默认保留其语义。
#[test]
fn markdown_diagnostics_is_opt_in_and_round_trips() {
    let default = Config::default();
    assert_eq!(default.markdown_diagnostics, None);
    assert!(!default.is_set("markdown.diagnostics"));
    assert!(!default.to_json().contains("diagnostics"));
    for enabled in [true, false] {
        let source = format!(r#"{{"markdown":{{"diagnostics":{enabled}}}}}"#);
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_diagnostics, Some(enabled));
        assert!(config.is_set("markdown.diagnostics"));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
        config.unset("markdown.diagnostics");
        assert_eq!(config.markdown_diagnostics, None);
        assert!(!config.to_json().contains("diagnostics"));
    }
    let (config, problems) = Config::parse(r#"{"markdown":{"diagnostics":"true"}}"#);
    assert_eq!(config.markdown_diagnostics, None);
    assert!(!problems.is_empty());
}

/// 预览结构缩略图默认关闭，与源码缩略图独立，配置按布尔值校验并保持写回值。
#[test]
fn markdown_minimap_is_optional_and_independent_of_the_editor_minimap() {
    let default = Config::default();
    assert_eq!(default.markdown_minimap, None);
    assert_eq!(default.minimap, None);
    for enabled in [true, false] {
        let source = format!(
            r#"{{"markdown":{{"minimap":{enabled}}},"editor":{{"minimap":{editor}}}}}"#,
            editor = !enabled
        );
        let (config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_minimap, Some(enabled));
        assert_eq!(config.minimap, Some(!enabled));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
    }
    let (config, problems) = Config::parse(r#"{"markdown":{"minimap":"true"}}"#);
    assert_eq!(config.markdown_minimap, None);
    assert!(!problems.is_empty());
}

/// 未写模式的旧配置默认适应全篇；模式读写与两个显示开关互不影响。
#[test]
fn minimap_mode_defaults_to_fit_and_round_trips_both_modes() {
    assert_eq!(MinimapMode::default(), MinimapMode::Fit);
    for source in [
        "{}",
        r#"{"editor":{"minimap":true},"markdown":{"minimap":true}}"#,
    ] {
        let (config, problems) = Config::parse(source);
        assert!(problems.is_empty());
        assert_eq!(config.minimap_mode, None);
        assert_eq!(config.minimap_mode.unwrap_or_default(), MinimapMode::Fit);
        assert!(!config.to_json().contains("minimapMode"));
    }
    for mode in MinimapMode::ALL {
        for enabled in [false, true] {
            let source = format!(
                r#"{{"editor":{{"minimapMode":"{}","minimap":{enabled}}},"markdown":{{"minimap":{preview}}}}}"#,
                mode.as_str(),
                preview = !enabled,
            );
            let (mut config, problems) = Config::parse(&source);
            assert!(problems.is_empty());
            assert_eq!(config.minimap_mode, Some(mode));
            assert_eq!(config.minimap, Some(enabled));
            assert_eq!(config.markdown_minimap, Some(!enabled));
            assert!(config.is_set("editor.minimapMode"));
            let (restored, problems) = Config::parse(&config.to_json());
            assert!(problems.is_empty());
            assert_eq!(restored, config);
            config.unset("editor.minimapMode");
            assert_eq!(config.minimap_mode, None);
            assert_eq!(config.minimap_mode.unwrap_or_default(), MinimapMode::Fit);
            assert_eq!(config.minimap, Some(enabled));
            assert_eq!(config.markdown_minimap, Some(!enabled));
        }
    }
}

#[test]
fn invalid_minimap_modes_report_the_key_and_fall_back_to_fit() {
    for value in [r#""unknown""#, r#""Fit""#, "true", "42", "null", "{}"] {
        let source = format!(r#"{{"editor":{{"minimapMode":{value}}}}}"#);
        let (config, problems) = Config::parse(&source);
        assert_eq!(config.minimap_mode, None);
        assert_eq!(config.minimap_mode.unwrap_or_default(), MinimapMode::Fit);
        assert_eq!(problems.len(), 1, "{value}: {problems:?}");
        assert!(problems[0].contains("editor.minimapMode"));
        assert!(!config.to_json().contains("minimapMode"));
    }
}

/// 浮动大纲默认关闭，独立于侧栏大纲，并按布尔值保存和恢复。
#[test]
fn markdown_toc_is_optional_and_independent_of_the_sidebar_outline() {
    assert_eq!(Config::default().markdown_toc, None);
    for enabled in [true, false] {
        let text = format!(
            r#"{{"markdown":{{"toc":{enabled}}},"editor":{{"outline":{outline}}}}}"#,
            outline = !enabled
        );
        let (config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.markdown_toc, Some(enabled));
        assert_eq!(config.outline, Some(!enabled));
        let (restored, problems) = Config::parse(&config.to_json());
        assert!(problems.is_empty());
        assert_eq!(restored, config);
    }
    let (config, problems) = Config::parse(r#"{"markdown":{"toc":"true"}}"#);
    assert_eq!(config.markdown_toc, None);
    assert!(!problems.is_empty());
}

/// `tree.sortOrder` 读 `name` 和 `modified`，缺省为默认（`Name`），其他值报告问题并忽略。
#[test]
fn tree_sort_order_reads_its_values_and_defaults_to_name() {
    let (empty, problems) = Config::parse("{}");
    assert!(problems.is_empty());
    assert_eq!(empty.tree_sort_order, None);
    assert_eq!(
        empty.tree_sort_order.unwrap_or_default(),
        TreeSortOrder::Name
    );

    for (value, expected) in [
        ("name", TreeSortOrder::Name),
        ("modified", TreeSortOrder::Modified),
    ] {
        let text = format!(r#"{{"tree":{{"sortOrder":"{value}"}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{value}: {problems:?}");
        assert_eq!(config.tree_sort_order, Some(expected));
        assert_eq!(Config::parse(&config.to_json()), (config, Vec::new()));
    }

    let (config, problems) = Config::parse(r#"{"tree":{"sortOrder":"size"}}"#);
    assert_eq!(config.tree_sort_order, None);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("tree.sortOrder"), "{problems:?}");
}

/// `editor.findInFiles` 读 `sidebar` 和 `dialog`，其他值报告问题并忽略。
#[test]
fn find_in_files_reads_its_values() {
    for (value, expected) in [
        ("sidebar", SearchStyle::Sidebar),
        ("dialog", SearchStyle::Dialog),
    ] {
        let text = format!(r#"{{"editor":{{"findInFiles":"{value}"}}}}"#);
        let (config, problems) = Config::parse(&text);
        assert!(problems.is_empty(), "{value}");
        assert_eq!(config.find_in_files, Some(expected));
        assert_eq!(Config::parse(&config.to_json()).0, config);
    }
    let (config, problems) = Config::parse(r#"{"editor":{"findInFiles":"popup"}}"#);
    assert_eq!(config.find_in_files, None);
    assert!(!problems.is_empty());
}

#[test]
fn terminal_cursor_settings_round_trip_and_reject_invalid_values() {
    let default = Config::default();
    assert_eq!(default.terminal_cursor_style, None);
    assert_eq!(default.terminal_cursor_blinking, None);
    for (style, expected) in [
        ("line", CursorStyle::Line),
        ("block", CursorStyle::Block),
        ("underline", CursorStyle::Underline),
    ] {
        for blink in [true, false] {
            let text =
                format!(r#"{{"terminal":{{"cursorStyle":"{style}","cursorBlinking":{blink}}}}}"#);
            let (config, problems) = Config::parse(&text);
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(config.terminal_cursor_style, Some(expected));
            assert_eq!(config.terminal_cursor_blinking, Some(blink));
            assert_eq!(Config::parse(&config.to_json()), (config, Vec::new()));
        }
    }
    let (invalid, problems) =
        Config::parse(r#"{"terminal":{"cursorStyle":"bar","cursorBlinking":"false"}}"#);
    assert_eq!(invalid, default);
    assert_eq!(problems.len(), 2);
    for name in ["terminal.cursorStyle", "terminal.cursorBlinking"] {
        assert!(
            problems.iter().any(|problem| problem.contains(name)),
            "{problems:?}"
        );
    }
}

#[test]
fn empty_and_partial_configs_fall_back_to_defaults() {
    let (config, problems) = Config::parse("{}");
    assert_eq!(config, Config::default());
    assert!(problems.is_empty());

    let (config, problems) = Config::parse(r#"{"editor": {"size": 16}}"#);
    assert_eq!(config.editor_size, Some(16.0));
    assert_eq!(config.tab_width, None);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn reads_every_field() {
    let (config, problems) = Config::parse(
        r#"{
                "editor": {
                    "font": "Helvetica Neue",
                    "size": 14.5,
                    "lineHeight": 1.5,
                    "tabWidth": 2
                },
                "ui": {
                    "font": "/System/Library/Fonts/SFNS.ttf",
                    "size": 12,
                    "zoom": 125
                },
                "tree": { "confirmDragAndDrop": false },
                "format": {
                    "onSave": true,
                    "onSaveExclude": ["Markdown"],
                    "commands": { "JSON": "jq --indent 4 .", "c++": " clang-format ", "rust": "" }
                },
                "theme": "light"
            }"#,
    );

    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.editor_font.as_deref(), Some("Helvetica Neue"));
    assert_eq!(config.editor_size, Some(14.5));
    assert_eq!(config.editor_line_height, Some(1.5));
    assert_eq!(config.tab_width, Some(2));
    assert_eq!(
        config.ui_font.as_deref(),
        Some("/System/Library/Fonts/SFNS.ttf")
    );
    assert_eq!(config.ui_size, Some(12.0));
    assert_eq!(config.ui_zoom, Some(125));
    assert_eq!(config.theme, Some(ThemeChoice::Light));
    assert_eq!(config.confirm_drag_and_drop, Some(false));
    // 语言写名字（`JSON`）也能识别并存成 id；空命令视为没写，因此 `rust` 一项不出现。
    assert_eq!(config.format_on_save, Some(true));
    assert_eq!(config.format_on_save_exclude, ["markdown"]);
    assert_eq!(
        config.format_commands,
        BTreeMap::from([
            ("cpp".to_string(), "clang-format".to_string()),
            ("json".to_string(), "jq --indent 4 .".to_string()),
        ])
    );
}

/// `appIcon` 读各个款式的写法，不认识的报告并忽略。
#[test]
fn a_malformed_entry_does_not_discard_the_rest_of_its_map() {
    let (config, problems) = Config::parse(
        r#"{"keyboard":{"shortcuts":{"save":"Ctrl+S","undo":[5],"find":["Ctrl+F"]}},
            "remote":{"env":{"TOKEN":"a","PORT":3000}}}"#,
    );
    assert_eq!(
        config.shortcuts,
        BTreeMap::from([("find".to_owned(), vec!["Ctrl+F".to_owned()])])
    );
    let env = BTreeMap::from([("TOKEN".to_owned(), "a".to_owned())]);
    assert_eq!(config.remote_env, env);
    assert_eq!(problems.len(), 3, "{problems:?}");
}

/// `remote.localFolders`：键规范为 `目标:/路径`（空段、`.`、`..` 与远端位置的比较方式相同），
/// 写法不对、目标无效、规范后重复的项逐项报告。
#[test]
fn remote_local_folders_are_normalised_and_checked() {
    let (config, problems) = Config::parse(
        r#"{"remote": {"localFolders": {
                "devbox:/home//me/./proj/../": "Z:\\",
                "devbox:/home/me": "W:\\",
                "devbox:2222:/": " /mnt/devbox ",
                "devbox:/srv": "",
                "devbox": "Y:\\",
                "/srv": "X:\\",
                "-oProxyCommand=x:/": "V:\\",
                "devbox:/opt": 3
            }}}"#,
    );
    assert_eq!(
        config.remote_local_folders,
        BTreeMap::from([
            ("devbox:/home/me".to_string(), r"Z:\".to_string()),
            ("devbox:2222:/".to_string(), "/mnt/devbox".to_string()),
        ])
    );
    for expected in [
        "remote.localFolders.devbox：键应写成「主机:/远端目录」",
        "remote.localFolders./srv：键应写成「主机:/远端目录」",
        "remote.localFolders.-oProxyCommand=x:/：键应写成「主机:/远端目录」",
        "remote.localFolders.devbox:/home/me：与前面的一项是同一个远端目录",
        "remote.localFolders.devbox:/opt 应为字符串",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(expected)),
            "{expected}：{problems:?}"
        );
    }
    assert_eq!(problems.len(), 5, "{problems:?}");
    let (wrong, problems) = Config::parse(r#"{"remote": {"localFolders": ["Z:"]}}"#);
    assert!(wrong.remote_local_folders.is_empty());
    assert!(
        problems[0].contains("remote.localFolders 应为对象"),
        "{problems:?}"
    );
}

#[test]
fn project_configs_accept_format_and_file_settings_and_reject_editor_settings() {
    let (config, problems) = Config::parse_at(
        Path::new(".winc/config.json"),
        r#"{
                "format": { "onSave": true, "commands": { "TypeScript": "biome format --stdin-file-path={file}" } },
                "files": { "exclude": ["**/.vscode", 3] },
                "editor": { "size": 30 }
            }"#,
        true,
    );
    let config = config.unwrap();
    assert_eq!(config.files_exclude, Some(vec!["**/.vscode".to_owned()]));
    assert_eq!(config.format_on_save, Some(true));
    assert_eq!(
        config.format_commands.get("typescript").map(String::as_str),
        Some("biome format --stdin-file-path={file}")
    );
    assert_eq!(config.editor_size, None, "项目改不了编辑器的字号");
    let expected = [
        "files.exclude 中的项应为字符串，已忽略。实际值为 3",
        "项目设置仅支持 format、files、plugins.active、lsp.servers、lsp.select 和 window.color，已忽略 editor",
    ];
    assert_eq!(
        problems
            .iter()
            .map(|p| p.message.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    assert!(
        !Config::parse_at(Path::new(".winc/config.json"), "[]", true)
            .1
            .is_empty()
    );

    let dir = std::env::temp_dir().join(format!("winc-project-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(Config::load_project(&dir).is_none());
    std::fs::create_dir_all(dir.join(".winc")).unwrap();
    std::fs::write(
        project_config_path(&dir),
        r#"{"format": {"onSave": false}}"#,
    )
    .unwrap();
    let (config, problems) = Config::load_project(&dir).unwrap();
    assert_eq!(
        (config.unwrap().format_on_save, problems.len()),
        (Some(false), 0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn malformed_json_does_not_panic() {
    for text in [
        "",
        "{",
        "[]",
        "null",
        r#"{"a" 1}"#,
        r#"{"a": }"#,
        r#"{"editor": {"size": 14}} 后面还有东西"#,
        // 扁平的点号键不被识别：报告中出现「无法识别 editor.size」。
        r#"{"editor.size": 14}"#,
        "{\"editor.font\": \"Menlo\n\"}",
    ] {
        let (config, problems) = Config::parse(text);
        assert!(!problems.is_empty(), "{text:?} 应该报错");
        assert_eq!(config, Config::default(), "{text:?} 应该退回默认值");
    }
}

#[test]
fn round_trips_through_json() {
    let config = Config {
        editor_font: Some("Menlo".to_string()),
        editor_size: Some(14.0),
        editor_line_height: Some(1.6),
        editor_font_weight: Some(500),
        editor_font_ligatures: Some(true),
        editor_italic_comments: Some(false),
        editor_rulers: vec![80, 120],
        render_line_endings: Some(true),
        cursor_style: Some(CursorStyle::Underline),
        cursor_blinking: Some(false),
        ui_font: Some("「带引号」的字体".to_string()),
        ui_size: Some(12.5),
        ui_zoom: Some(150),
        ui_native_title_bar: Some(true),
        ui_show_window_controls: Some(true),
        ui_animations: Some(false),
        ui_expand_long_names: Some(true),
        ui_layout_animations: Some(false),
        ui_popup_animations: Some(true),
        ui_preview_animations: Some(false),
        quit_on_last_tab_close: Some(false),
        smooth_scrolling: Some(false),
        // windows_scrolling_personality: Some(false),
        middle_button_autoscroll: Some(false),
        middle_button_scroll_sensitivity: Some(140),
        wheel_scroll_distance: Some(180),
        alt_wheel_acceleration: Some(true),
        smooth_caret_enabled: Some(false),
        smooth_caret_movement: Some(SmoothCaret::Gliding),
        ui_font_weight: Some(500),
        ui_background_image: Some("/图片/壁纸.jpg".to_string()),
        ui_background_opacity: Some(20.0),
        ui_background_fit: Some(BackgroundFit::Tile),
        tab_width: Some(8),
        auto_save: Some(AutoSave::AfterDelay),
        hot_exit: Some(false),
        close_without_saving: Some(true),
        confirm_close: Some(true),
        quit_on_last_window_close: Some(true),
        close_when_empty: Some(true),
        restore_folder: Some(false),
        follow_file_and_restore_tabs: Some(false),
        tab_number_hints: Some(true),
        startup_view: Some(StartupView::NewFile),
        record_recent_folders: Some(false),
        record_recent_files: Some(false),
        default_language: Some("markdown".to_string()),
        extension_languages: BTreeMap::from([("ux".to_string(), "vue".to_string())]),
        detect_language_on_paste: Some(false),
        drag_and_drop: Some(false),
        auto_pairs: AutoPairs::default(),
        open_folder_in_new_window: Some(true),
        open_files_in_new_window: Some(true),
        sticky_scroll: Some(false),
        word_wrap: Some(true),
        align_columns: Some(false),
        whole_lines: Some(true),
        minimap: Some(true),
        minimap_mode: Some(MinimapMode::Fixed),
        mark_unsaved_changes: Some(true),
        outline: Some(false),
        outline_position: Some(OutlinePosition::Bottom),
        render_whitespace: Some(RenderWhitespace::Trailing),
        bracket_pair_guides: Some(BracketGuides::Active),
        bracket_pair_guides_horizontal: Some(BracketGuides::All),
        highlight_active_bracket_pair: Some(false),
        color_decorators: Some(false),
        inline_diagnostics: Some(true),
        hover_above: Some(true),
        diff_inline: Some(true),
        diff_collapse_unchanged: Some(false),
        line_numbers: Some(false),
        status_bar: Some(false),
        full_tab_names: Some(false),
        wrap_tabs: Some(false),
        tab_max_width: Some(180),
        close_tab_on_double_click: Some(true),
        new_file_on_double_click: Some(true),
        restore_window: Some(false),
        theme: Some(ThemeChoice::Dark),
        light_theme: Some("paper".to_string()),
        dark_theme: Some("ember".to_string()),
        theme_colors: BTreeMap::from([
            (
                "paper".to_owned(),
                BTreeMap::from([("editor_bg".to_owned(), 0xF0F1F2FF)]),
            ),
            (
                "ember".to_owned(),
                BTreeMap::from([
                    ("accent".to_owned(), 0x123456FF),
                    ("shadow".to_owned(), 0xABCDEF80),
                ]),
            ),
        ]),
        language: Some(LocaleChoice::Fixed(winc_i18n::Locale::EnUs)),
        markdown_remote_images: Some(false),
        markdown_image_brightness: Some(65),
        markdown_keep_preview_cache: Some(false),
        markdown_stop_offscreen_layout: Some(true),
        markdown_diagnostics: Some(true),
        markdown_text_width: Some(TextWidth::Wide),
        markdown_fit_tables: Some(true),
        markdown_number_headings: Some(true),
        split_preview_position: Some(SplitPosition::Top),
        markdown_font: Some("LXGW Neo XiHei".to_string()),
        markdown_size: Some(14.0),
        markdown_font_weight: Some(550),
        markdown_line_numbers: Some(false),
        markdown_source_line_numbers: Some(true),
        markdown_multi_cursor: Some(false),
        markdown_minimap: Some(true),
        markdown_toc: Some(true),
        markdown_strict_breaks: Some(true),
        markdown_drag: Some(true),
        markdown_shortcuts: Some(false),
        markdown_focus: Some(true),
        markdown_typewriter: Some(true),
        markdown_image_folder: Some("${filename}.assets".to_string()),
        markdown_image_name: Some("${date}".to_string()),
        latex_path: Some("/Library/TeX/texbin/latexmk".to_string()),
        latex_focus: Some(true),
        update_auto_check: Some(false),
        confirm_drag_and_drop: Some(false),
        compact_folders: Some(false),
        preview_on_click: Some(true),
        tree_auto_reveal: Some(false),
        tree_hide_non_text_files: Some(true),
        tree_sort_order: Some(TreeSortOrder::Modified),
        tree_show_details: Some(true),
        tree_sticky_scroll: Some(false),
        tree_show_indent_guides: Some(true),
        external_terminal: Some("test-terminal".to_string()),
        vim_enabled: Some(true),
        vim_clipboard: Some(VimClipboard::Always),
        vim_ignore_case: Some(true),
        vim_smart_case: Some(false),
        vim_scroll_off: Some(3),
        vim_handle_keys: vec![("ctrl+f".to_owned(), true)],
        vim_relative_number: Some(true),
        vim_find_bar: Some(true),
        vim_yank_highlight: Some(0),
        vim_timeout_len: Some(500),
        vim_leader: Some("<Space>".to_owned()),
        vim_keys: vec![VimMapping {
            mode: VimMapMode::Insert,
            keys: "jk".to_owned(),
            to: "<Esc>".to_owned(),
        }],
        terminal_enabled: Some(true),
        terminal_font: Some("Menlo".to_owned()),
        terminal_size: Some(12.0),
        terminal_font_weight: Some(450),
        terminal_cursor_style: Some(CursorStyle::Line),
        terminal_cursor_blinking: Some(false),
        terminal_scrollback: Some(5000),
        option_as_meta: Some(OptionAsMeta::Both),
        terminal_minimum_contrast: Some(4.5),
        terminal_shell: Some("wsl.exe -d Ubuntu".to_owned()),
        terminal_start_folder: Some("~/work".to_owned()),
        terminal_mark_errors: Some(true),
        terminal_git_editor: Some(true),
        terminal_shell_integration: Some(false),
        terminal_confirm_close: Some(false),
        terminal_restore_output: Some(false),
        terminal_prompt: Some(false),
        terminal_copy_on_select: Some(true),
        terminal_right_click: Some(TerminalRightClick::CopyOrPaste),
        terminal_bold_is_bright: Some(true),
        terminal_right: Some(true),
        terminal_vertical_tabs: Some(true),
        terminal_application_priority: Some(true),
        git_enabled: Some(true),
        git_confirm_push: Some(false),
        drop_folder: Some(FolderDrop::Add),
        find_in_files: Some(SearchStyle::Dialog),
        find_diagnostics: Some(true),
        git_remember_credentials: Some(false),
        git_trust_all_repositories: Some(true),
        system_proxy: Some(false),
        network_proxy: Some("socks5h://proxy.example:1080".to_owned()),
        git_inline_blame: Some(false),
        git_commit_history: Some(true),
        git_line_counts: Some(false),
        git_auto_fetch: Some(true),
        git_forges: BTreeMap::from([("git.corp.com".into(), "gitlab".into())]),
        git_staging_area: Some(true),
        git_confirm_commit_all: Some(false),
        git_combined_diff: Some(true),
        repository_scan_depth: Some(4),
        git_worktree_root: Some("~/worktrees".to_string()),
        git_open_worktree: Some(WorktreeOpen::NewWindow),
        git_pull: Some(PullMode::Rebase),
        git_log_placement: Some(LogPlacement::Editor),
        git_path: Some("C:\\Tools\\wslgit.exe".to_string()),
        remote_enabled: Some(true),
        remote_remember_passwords: Some(false),
        remote_git_identity: Some(true),
        remote_hosts: BTreeMap::from([(
            "devbox".to_owned(),
            RemoteHost {
                compression: None,
                watch: Some(true),
                lsp_commands: BTreeMap::from([
                    ("python".to_owned(), vec!["ty server".to_owned().into()]),
                    ("javascript".to_owned(), Vec::new()),
                ]),
                format_commands: BTreeMap::from([(
                    "python".to_owned(),
                    "ruff format -".to_owned(),
                )]),
                shell: Some("/bin/bash --login".to_owned()),
                env: BTreeMap::from([("PATH".to_owned(), "$PATH:/opt/toolchain/bin".to_owned())]),
                server_dir: Some("~/.winc-server-test".to_owned()),
                forward_ports: vec![ForwardPort {
                    host: "db.internal".to_owned(),
                    port: 5432,
                    local: Some(15432),
                }],
            },
        )]),
        remote_local_folders: BTreeMap::from([
            ("devbox:2222:/home/me".to_string(), r"Z:\".to_string()),
            ("me@build:/".to_string(), "~/mnt/build".to_string()),
        ]),
        keymap: Some("eclipse".to_owned()),
        shortcuts: [
            ("quickOpen".to_owned(), vec!["cmd+p".to_owned()]),
            ("format".to_owned(), Vec::new()),
        ]
        .into(),
        git_worktree_copy: vec![".env*".to_string(), "config/local.toml".to_string()],
        git_generate_commit_message: Some(true),
        ai_protocol: Some(AiProtocol::Messages),
        ai_base_url: Some("http://localhost:11434/v1".to_string()),
        ai_model: Some("qwen3".to_string()),
        ai_reasoning_effort: Some("high".to_owned()),
        ai_api_key: Some("sk-test".to_string()),
        ai_timeout: Some(120),
        ai_verify_certificate: Some(false),
        ai_headers: BTreeMap::from([("x-opencode-session".into(), "winc".into())]),
        files_exclude: Some(vec![".git".to_string(), "!.github".to_string()]),
        files_trim_trailing_whitespace: Some(true),
        files_insert_final_newline: Some(false),
        format_on_save: Some(false),
        format_on_save_exclude: vec!["markdown".to_string(), "yaml".to_string()],
        format_commands: BTreeMap::from([(
            "python".to_string(),
            "sh -c 'ruff format - | cat'".to_string(),
        )]),
        fix_on_save: Some(true),
        fix_commands: BTreeMap::from([("python".to_string(), "ruff check --fix -".to_string())]),
        lsp_enabled: Some(false),
        lsp_auto_start: Some(true),
        lsp_inlay_hints: Some(false),
        lsp_commands: BTreeMap::from([
            (
                "python".to_owned(),
                vec![
                    "ty server".to_owned().into(),
                    "ruff server".to_owned().into(),
                ],
            ),
            ("rust".to_owned(), vec!["rust-analyzer".to_owned().into()]),
        ]),
        lsp_servers: BTreeMap::from([
            (
                "rust-analyzer".to_owned(),
                LspServer {
                    settings: Json::parse(r#"{"rust-analyzer":{"check":{"command":"clippy"}}}"#),
                    initialization_options: Some(Json::Bool(true)),
                    commands_on_save: Vec::new(),
                    env: BTreeMap::from([("RA_LOG".to_owned(), "info".to_owned())]),
                },
            ),
            ("clangd".to_owned(), LspServer::default()),
        ]),
        ..Config::default()
    };

    let (parsed, problems) = Config::parse(&config.to_json());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(parsed, config);

    // 手写的小数写回后保持原样：`f32` 按最短十进制写法输出，不补成 `12.300000190734863`。
    let odd = Config {
        editor_size: Some(12.3),
        ..Config::default()
    };
    assert!(
        odd.to_json().contains("\"size\": 12.3\n"),
        "{}",
        odd.to_json()
    );
}

#[test]
fn escapes_round_trip() {
    let text = r#"{"editor": {"font": "a\"b\\c\nd\u4e2d\ud83d\ude00"}}"#;
    let (config, problems) = Config::parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.editor_font.as_deref(), Some("a\"b\\c\nd中😀"));
}

#[test]
fn save_to_round_trips_and_creates_the_directory() {
    let dir = std::env::temp_dir().join(format!("winc-config-test-{}", std::process::id()));
    let path = dir.join("nested").join("config.json");
    let _ = std::fs::remove_dir_all(&dir);

    let config = Config {
        editor_font: Some("Menlo".to_string()),
        editor_size: Some(15.0),
        tab_width: Some(2),
        theme: Some(ThemeChoice::Dark),
        ..Config::default()
    };
    let saved = config
        .save_to(&path, &Config::default())
        .expect("写得进临时目录");
    assert_eq!(
        saved,
        Saved {
            config: config.clone(),
            backup: None
        }
    );

    let (loaded, problems) = Config::load_from(&path);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(loaded, config);
    // 改名后不应残留临时文件。
    assert!(!path.with_extension("json.tmp").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn to_json_writes_sections_in_a_fixed_order() {
    let config = Config {
        theme: Some(ThemeChoice::Auto),
        git_enabled: Some(true),
        editor_size: Some(13.0),
        editor_font: Some("Menlo".to_string()),
        format_commands: BTreeMap::from([("json".to_string(), "jq .".to_string())]),
        ..Config::default()
    };
    assert_eq!(
        config.to_json(),
        "{\n  \"editor\": {\n    \"font\": \"Menlo\",\n    \"size\": 13\n  },\n  \"git\": {\n    \
             \"enabled\": true\n  },\n  \"format\": {\n    \"commands\": {\n      \"json\": \
             \"jq .\"\n    }\n  },\n  \"theme\": \"auto\"\n}\n"
    );
    assert_eq!(Config::default().to_json(), "{}\n");
}

/// 挪过位置的设置：旧的位置仍然读入，写回时只写新的位置。
#[test]
fn moved_settings_are_read_from_the_old_place_and_written_to_the_new_one() {
    let (config, problems) = Config::parse(r#"{"git":{"systemProxy":false,"enabled":true}}"#);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.system_proxy, Some(false));
    // 两处都写了时以新的位置为准。
    let both = r#"{"git":{"systemProxy":false},"network":{"systemProxy":true}}"#;
    assert_eq!(Config::parse(both).0.system_proxy, Some(true));
    // 改名的设置同样处理，旧的开关值换成对应的选项。
    let renamed = Config::parse(r#"{"editor":{"newFileOnStartup":true}}"#).0;
    assert_eq!(renamed.startup_view, Some(StartupView::NewFile));
    let both = r#"{"editor":{"newFileOnStartup":true,"startupView":"terminal"}}"#;
    assert_eq!(
        Config::parse(both).0.startup_view,
        Some(StartupView::Terminal)
    );

    let dir = std::env::temp_dir().join(format!("winc-config-moved-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let old = r#"{"git":{"systemProxy":false,"enabled":true}}"#;
    std::fs::write(&path, old).unwrap();
    // 改了别的项：这一项搬到新的位置，值不变。
    let edited = Config {
        tab_width: Some(2),
        ..config.clone()
    };
    edited.save_to(&path, &config).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        Json::parse_jsonc(&text).unwrap().0,
        Json::parse_jsonc(
            r#"{"editor":{"tabWidth":2},"git":{"enabled":true},"network":{"systemProxy":false}}"#
        )
        .unwrap()
        .0
    );
    // 改了这一项本身。
    let base = Config::load_from(&path).0;
    let on = Config {
        system_proxy: Some(true),
        ..base.clone()
    };
    on.save_to(&path, &base).unwrap();
    assert_eq!(Config::load_from(&path).0.system_proxy, Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saving_keeps_keys_this_version_does_not_know() {
    let dir = std::env::temp_dir().join(format!("winc-config-merge-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        &path,
        r#"{"editor": {"size": 99, "font": "Menlo", "future": [1]}, "ui": 3, "later": {"a": 1}}"#,
    )
    .unwrap();

    let (mut config, problems) = Config::load_from(&path);
    assert_eq!(problems.len(), 4, "{problems:?}");
    let base = config.clone();
    config.editor_font = None;
    config.tab_width = Some(2);
    assert_eq!(config.save_to(&path, &base).unwrap().backup, None);

    let text = std::fs::read_to_string(&path).unwrap();
    let root = Json::parse(&text).unwrap();
    let root = root.as_object().unwrap();
    let editor = root["editor"].as_object().unwrap();
    // 不认识的键原样保留。修改过的项以内存中的设置为准：改了值的写新值，清除的不再写出。
    // 读入时忽略的值（`size: 99`）没有修改，原样保留，下次启动时仍然报告。
    assert_eq!(editor["future"], Json::Array(vec![Json::Number(1.0)]));
    assert_eq!(editor["tabWidth"], Json::Number(2.0));
    assert!(!editor.contains_key("font"));
    assert_eq!(editor["size"], Json::Number(99.0));
    assert_eq!(root["ui"], Json::Number(3.0));
    assert_eq!(root["later"], Json::object([("a", Json::Number(1.0))]));
    assert!(!path.with_extension("json.bak").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saving_writes_only_what_changed_and_keeps_edits_made_meanwhile() {
    let dir = std::env::temp_dir().join(format!("winc-config-edits-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&path, r#"{"editor": {"size": 13, "font": "Menlo"}}"#).unwrap();
    let (mut config, _) = Config::load_from(&path);
    let base = config.clone();

    // 程序运行期间，用户在其他位置修改了文件：改了字号，删除了字体，增加了主题。
    let edited = r#"{"editor": {"size": 16}, "theme": "dark", "ui": {"size": 14}}"#;
    std::fs::write(&path, edited).unwrap();
    // 设置页同时修改了自动换行和界面字号：只写入这两项，手动修改的项保留。
    // 两边都修改的项（界面字号）以设置页的值为准。
    config.word_wrap = Some(true);
    config.ui_size = Some(12.0);
    let saved = config.save_to(&path, &base).unwrap();

    let expected = Config {
        editor_size: Some(16.0),
        ui_size: Some(12.0),
        word_wrap: Some(true),
        theme: Some(ThemeChoice::Dark),
        ..Config::default()
    };
    assert_eq!(
        saved,
        Saved {
            config: expected.clone(),
            backup: None
        }
    );
    assert_eq!(Config::load_from(&path), (expected, Vec::new()));

    // 文件已被删除：只写入修改的那一项，内存中的其余设置不再写回。
    std::fs::remove_file(&path).unwrap();
    let mut config = saved.config.clone();
    config.tab_width = Some(4);
    let saved = config.save_to(&path, &saved.config).unwrap();
    let expected = Config {
        tab_width: Some(4),
        ..Config::default()
    };
    assert_eq!(saved.config, expected);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected.to_json());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saving_over_an_unreadable_file_backs_it_up_first() {
    let dir = std::env::temp_dir().join(format!("winc-config-backup-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // 文件无法解码，备份仍须保留原始字节。
    let broken = b"{\"editor\": {\"font\": \"Menlo\"}\xff";
    std::fs::write(&path, broken).unwrap();

    let (mut config, problems) = Config::load_from(&path);
    assert_eq!(config, Config::default());
    assert_eq!(problems.len(), 1);
    let base = config.clone();
    config.word_wrap = Some(true);
    let backup = config.save_to(&path, &base).unwrap().backup.unwrap();

    assert_eq!(backup.path, path.with_extension("json.bak"));
    assert!(!backup.comments);
    assert_eq!(std::fs::read(&backup.path).unwrap(), broken);
    assert_eq!(Config::load_from(&path), (config.clone(), Vec::new()));
    // 新文件能读懂，之后的保存不再备份。
    assert_eq!(config.save_to(&path, &config).unwrap().backup, None);

    // 只有空白的文件没有可丢的内容，不备份。
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&path, " \n").unwrap();
    assert_eq!(config.save_to(&path, &base).unwrap().backup, None);
    assert!(!path.with_extension("json.bak").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn configs_are_read_as_jsonc_and_comments_are_kept_aside_when_writing() {
    let dir = std::env::temp_dir().join(format!("winc-config-jsonc-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // 按 JSONC 解析：允许注释、最后一项后面的逗号和开头的 BOM。
    let text = "\u{feff}{\n  // 写代码用的字号\n  \"editor\": {\"size\": 16,},\n}\n";
    std::fs::write(&path, text).unwrap();
    let (mut config, problems) = Config::load_from(&path);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.editor_size, Some(16.0));

    // 写出的文件不保留注释：先另存原文件，再正常写入设置。
    let base = config.clone();
    config.word_wrap = Some(true);
    let saved = config.save_to(&path, &base).unwrap();
    let backup = saved.backup.unwrap();
    assert!(backup.comments);
    assert_eq!(std::fs::read_to_string(&backup.path).unwrap(), text);
    assert_eq!(saved.config, config);
    assert_eq!(Config::load_from(&path), (config.clone(), Vec::new()));
    // 文件中已没有注释，之后不再另存；只有末尾逗号的文件同样不另存。
    assert_eq!(config.save_to(&path, &config).unwrap().backup, None);
    std::fs::write(&path, "{\"editor\": {\"size\": 16,},}").unwrap();
    assert_eq!(config.save_to(&path, &config).unwrap().backup, None);

    let (project, problems) = Config::parse_at(
        Path::new(".winc/config.json"),
        "{\n  // 团队用的\n  \"format\": {\"onSave\": true,},\n}",
        true,
    );
    let project = project.unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(project.format_on_save, Some(true));

    let _ = std::fs::remove_dir_all(&dir);
}

/// 无凭据时保持原有权限，写出可能含凭据的最终配置时使用私有权限。
#[cfg(unix)]
#[test]
fn a_config_with_credentials_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("winc-config-key-{}", std::process::id()));
    let path = dir.join("config.json");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&path, "{}").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let plain = Config {
        tab_width: Some(2),
        ..Config::default()
    };
    plain.save_to(&path, &Config::default()).unwrap();
    assert_eq!(mode(&path), 0o644);
    let keyed = Config {
        ai_api_key: Some("sk-test".into()),
        ..plain.clone()
    };
    keyed.save_to(&path, &plain).unwrap();
    assert_eq!(mode(&path), 0o600);
    // 代理地址可能带着用户名和密码。
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let proxied = Config {
        network_proxy: Some("http://u:p@proxy.example:8080".into()),
        ..plain.clone()
    };
    proxied.save_to(&path, &plain).unwrap();
    assert_eq!(mode(&path), 0o600);

    // 编辑设置期间，磁盘上新加入的服务器环境变量仍须受保护。
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(
        &path,
        r#"{"lsp":{"commands":{"rust":{"command":"fake-ls","env":{"FIXTURE":"value"}}}}}"#,
    )
    .unwrap();
    let mut edited = plain.clone();
    edited.tab_width = Some(4);
    let saved = edited.save_to(&path, &plain).unwrap();
    assert_eq!(saved.config.lsp_commands["rust"][0].env[0].1, "value");
    assert_eq!(mode(&path), 0o600);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 代理地址：协议省略时补上 HTTP 并且必须写端口，末尾可以带 `/`；无效的地址留在配置中供修改，
/// 报告的问题不带地址本身。
#[test]
fn proxy_addresses_are_checked_and_bare_ones_use_http() {
    for (address, used) in [
        ("127.0.0.1:7890", "http://127.0.0.1:7890"),
        ("http://127.0.0.1:7890/", "http://127.0.0.1:7890/"),
        ("https://proxy.example", "https://proxy.example"),
        (
            "socks5h://u:p%40ss@[::1]:1080",
            "socks5h://u:p%40ss@[::1]:1080",
        ),
    ] {
        assert_eq!(Config::proxy_address(address).as_deref(), Some(used));
    }
    for address in [
        "",
        "proxy.example",
        "http://:8080",
        "gopher://proxy.example:70",
        "http://proxy.example:0",
        "http://proxy.example:65536",
        "http://proxy.example:80/path",
        "http://proxy.example:80?query",
        "https://user:secret@",
        "http://[bad]:80",
        "http://proxy.example:80 ",
    ] {
        assert_eq!(Config::proxy_address(address), None, "{address}");
    }

    let (config, problems) = Config::parse(r#"{"network":{"proxy":"https://user:secret@"}}"#);
    assert_eq!(
        config.network_proxy.as_deref(),
        Some("https://user:secret@")
    );
    assert_eq!(problems.len(), 1);
    assert!(!problems[0].contains("secret"));
}

/// 转发的端口写法：端口、主机加端口、方括号中的 IPv6 地址；不合法的写法认不出，且不能含可以
/// 改变 `-L` 参数的字符。
#[test]
fn forwarded_ports_are_parsed_from_their_remote_side() {
    let parsed = |text: &str| ForwardPort::parse(text).map(|p| (p.host, p.port));
    assert_eq!(parsed("5173"), Some(("localhost".into(), 5173)));
    assert_eq!(
        parsed(" db.internal:5432 "),
        Some(("db.internal".into(), 5432))
    );
    assert_eq!(parsed("[::1]:80"), Some(("::1".into(), 80)));
    for bad in [
        "",
        "0",
        "65536",
        "::1:80",
        "a b:1",
        "a/b:1",
        "me@host:1",
        "host:",
        ":80",
    ] {
        assert_eq!(parsed(bad), None, "{bad:?}");
    }
    assert_eq!(ForwardPort::parse("[::1]:80").unwrap().remote(), "[::1]:80");
    assert_eq!(ForwardPort::parse("localhost:80").unwrap().remote(), "80");
}

/// Alt 加速默认不启用；开关可以独立读写、复位，不改变滚轮距离。
#[test]
fn alt_wheel_acceleration_is_opt_in_and_round_trips() {
    let key = "editor.altWheelAcceleration";
    assert_eq!(Config::default().alt_wheel_acceleration, None);
    for enabled in [false, true] {
        let source = format!(
            r#"{{"editor":{{"altWheelAcceleration":{enabled},"wheelScrollDistance":150}}}}"#
        );
        let (mut config, problems) = Config::parse(&source);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(config.alt_wheel_acceleration, Some(enabled));
        assert_eq!(Config::parse(&config.to_json()).0, config);
        assert!(config.is_set(key));
        config.unset(key);
        assert_eq!(config.alt_wheel_acceleration, None);
        assert_eq!(config.wheel_scroll_distance, Some(150));
    }
    let (config, problems) = Config::parse(r#"{"editor":{"altWheelAcceleration":"true"}}"#);
    assert_eq!(config.alt_wheel_acceleration, None);
    assert!(!problems.is_empty());
}

/// 上游目录键作为读取别名，显式 toc 优先；序列化统一采用本地 toc 键。
#[test]
fn markdown_outline_migrates_to_toc_without_overriding_it() {
    let path = std::env::temp_dir().join(format!("winc-markdown-toc-{}.json", std::process::id()));
    let save = |source: &str, config: &Config, base: &Config| {
        std::fs::write(&path, source).unwrap();
        config.save_to(&path, base).unwrap();
        std::fs::read_to_string(&path).unwrap()
    };
    for enabled in [false, true] {
        let source = format!(r#"{{"markdown":{{"outline":{enabled}}}}}"#);
        let (config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_toc, Some(enabled));
        let written = config.to_json();
        assert!(written.contains("toc"));
        assert!(!written.contains("outline"));
        let saved = save(&source, &config, &config);
        assert!(!saved.contains("outline"));
        assert_eq!(Config::parse(&saved).0.markdown_toc, Some(enabled));
        let mut reset = config.clone();
        reset.unset("markdown.toc");
        let saved = save(&source, &reset, &config);
        assert!(!saved.contains("outline") && !saved.contains("toc"));
        let source = format!(
            r#"{{"markdown":{{"outline":{enabled},"toc":{}}}}}"#,
            !enabled
        );
        let (config, problems) = Config::parse(&source);
        assert!(problems.is_empty());
        assert_eq!(config.markdown_toc, Some(!enabled));
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn server_option_fix_preserves_conflicts_comments_and_other_servers() {
    let text = r#"{"lsp":{"servers":{
        "basedpyright-langserver":{"mode":1, /* 保留 */ "settings":{"basedpyright":{"mode":2}},
        "analysis":{"a":true}, "paths":[1,2]},
        "custom":{"setting":1}
    }}}"#;
    let edits =
        edit::move_options_into(text, "basedpyright-langserver", false, Some("basedpyright"));
    let mut fixed = text.to_owned();
    for (span, insert) in edits {
        fixed.replace_range(span, &insert);
    }
    assert!(fixed.contains("/* 保留 */"));
    assert!(fixed.contains(r#""custom":{"setting":1}"#));
    let entry = Json::parse_jsonc(&fixed).unwrap().0;
    let entry = entry
        .get("lsp")
        .unwrap()
        .get("servers")
        .unwrap()
        .get("basedpyright-langserver")
        .unwrap();
    assert_eq!(entry.get("mode").unwrap().as_number(), Some(1.0));
    assert_eq!(
        entry.get("settings").unwrap().compact(),
        r#"{"basedpyright":{"analysis":{"a":true},"mode":2,"paths":[1,2]}}"#
    );
    for (span, insert) in edit::move_options_into(&fixed, "custom", false, None) {
        fixed.replace_range(span, &insert);
    }
    assert!(fixed.contains(r#""custom":{"settings": {"setting":1}}"#));
}

#[test]
fn saving_a_server_preserves_comments_and_other_entries_without_a_backup() {
    use crate::LspCommand;
    let text = r#"{
      // 自定义
      "lsp":{"commands":{"Python":["ruff server", " ", "ruff server", /* 保留 */
        {"command":"old","args":[],"env":{"A":"1"}}],
        "Rust":false, "go":[], "C":["clangd"], "json":"one", "unknown":{"x":1}}},
      "remote":{"hosts":{"devbox":{"lspCommands":{"Python":"remote --stdio","Rust":[]}}}}
    }"#;
    let dir = std::env::temp_dir().join(format!("winc-lsp-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, text).unwrap();
    let mut config = Config::parse(text).0;
    let base = config.clone();
    let list = config.lsp_commands.get_mut("python").unwrap();
    list[1] = LspCommand::edited(Some(&list[1]), "new --stdio".into());
    let saved = config.save_to(&path, &base).unwrap();
    let changed = std::fs::read_to_string(&path).unwrap();
    assert!(saved.backup.is_none());
    assert!(!path.with_extension("json.bak").exists());
    let mut remote = saved.config.clone();
    remote
        .remote_hosts
        .get_mut("devbox")
        .unwrap()
        .lsp_commands
        .get_mut("python")
        .unwrap()[0] = "changed".to_owned().into();
    remote.save_to(&path, &saved.config).unwrap();
    let result = std::fs::read_to_string(&path).unwrap();
    let single = r#"{"lsp":{"commands":{"python":{"command":"one",/* 保留 */"env":{"A":"B"}}}}}"#;
    std::fs::write(&path, single).unwrap();
    let base = Config::parse(single).0;
    let mut two = base.clone();
    two.lsp_commands
        .get_mut("python")
        .unwrap()
        .push(LspCommand::edited(None, "two --stdio".into()));
    two.save_to(&path, &base).unwrap();
    let added = std::fs::read_to_string(&path).unwrap();
    let source = r#"{"lsp":{"commands":{"cpp":[" "], /* 保留 */
        "go":["a",{"command":"b","extra":1},{"command":"c","extra":2}],"C":"one",
        "JSON":"one", "json":" "}}}"#;
    std::fs::write(&path, source).unwrap();
    let mut base = Config::parse(source).0;
    let mut promoted = base.clone();
    let go = promoted.lsp_commands.get_mut("go").unwrap();
    go[0] = go.pop().unwrap();
    let saved = promoted.save_to(&path, &base).unwrap();
    assert_eq!(saved.config, promoted);
    base = saved.config;
    for (id, lines) in [
        ("cpp", &["clangd"][..]),
        ("c", &["one", "two"]),
        ("json", &["one", "two"]),
    ] {
        let mut config = base.clone();
        let commands = lines
            .iter()
            .map(|line| LspCommand::edited(None, (*line).into()))
            .collect();
        config.lsp_commands.insert(id.into(), commands);
        let saved = config.save_to(&path, &base).unwrap();
        assert_eq!(saved.config, config);
        base = saved.config;
    }
    let final_text = std::fs::read_to_string(&path).unwrap();
    assert!(final_text.contains("/* 保留 */"));
    assert!(final_text.contains(r#"[{"command":"c","extra":2}, {"command":"b","extra":1}]"#));
    assert!(final_text.contains(r#""C":["one", "two"]"#));
    assert!(!path.with_extension("json.bak").exists());
    std::fs::write(&path, "{").unwrap();
    let mut removed = base.clone();
    removed.lsp_commands.remove("go");
    let saved = removed.save_to(&path, &base).unwrap();
    let backup = saved.backup.unwrap();
    assert!(!backup.comments);
    assert_eq!(std::fs::read_to_string(backup.path).unwrap(), "{");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), removed.to_json());
    assert_eq!(saved.config, removed);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(added.contains(r#"[{"command":"one",/* 保留 */"env":{"A":"B"}},"#));
    assert_eq!(Config::parse(&added).0, two);
    assert_eq!(
        changed,
        text.replace("\"old\"", "\"new\"")
            .replace("\"args\":[]", r#""args":["--stdio"]"#)
    );
    assert_eq!(result, changed.replace("remote --stdio", "changed"));
}

/// 调试适配器只能在用户设置选择。停用与跟随插件必须在写回、重置后仍有区别。
#[test]
fn debug_languages_are_user_only_and_round_trip_disabled_entries() {
    let text = r#"{"debug":{
        "adapters":{"gdb":"gdb -i=dap"},
        "languages":{"C":" gdb ","C++":false,"go":true,"rust":"  ","python":"bad\u0000name"}
    }}"#;
    let (mut config, problems) = Config::parse(text);
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert_eq!(config.debug_languages["c"], "gdb");
    assert_eq!(config.debug_languages["cpp"], NO_TOOL);
    assert_eq!(
        Config::parse(&config.to_json()).0.debug_languages,
        config.debug_languages
    );
    config.unset("debug.languages");
    assert!(config.debug_languages.is_empty());
    assert_eq!(config.debug_adapters["gdb"], "gdb -i=dap");
    let (project, problems) = Config::parse_at(Path::new(".winc/config.json"), text, true);
    let project = project.unwrap();
    assert!(project.debug_languages.is_empty() && project.debug_adapters.is_empty());
    assert!(!problems.is_empty());
}

/// 同时选择适配器、修改命令时保留其他语言的手工修改，移除时不能让旧别名重新生效。
#[test]
fn debug_edits_merge_other_languages_and_protect_concurrent_commands() {
    let dir = std::env::temp_dir().join(format!("winc-debug-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let base = Config::parse(r#"{"debug":{"languages":{"c":"lldb","rust":"lldb"}}}"#).0;
    let mut modified = base.clone();
    modified.debug_languages.insert("c".into(), "gdb".into());
    modified
        .debug_adapters
        .insert("gdb".into(), "gdb -i=dap".into());
    // C 仍为 lldb，手工输入的无效别名 c 不得在写回时被覆盖。
    let unfinished = r#"{"debug":{"languages":{"C":"lldb","c":42}}}"#;
    std::fs::write(&path, unfinished).unwrap();
    assert!(modified.save_to(&path, &base).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), unfinished);

    let text = r#"{"debug":{"languages":{"C":"other","c":"lldb",/* 保留 */"rust":false,"go":42}}}"#;
    std::fs::write(&path, text).unwrap();
    let saved = modified.save_to(&path, &base).unwrap();
    assert_eq!(saved.config.debug_languages["c"], "gdb");
    assert_eq!(saved.config.debug_languages["rust"], NO_TOOL);
    assert_eq!(saved.config.debug_adapters["gdb"], "gdb -i=dap");
    let mut modified = saved.config.clone();
    modified.debug_languages.remove("c");
    let mut base = modified.save_to(&path, &saved.config).unwrap().config;
    assert!(!base.debug_languages.contains_key("c"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#"/* 保留 */"rust":false,"go":42"#));

    let disk = text.replace("gdb -i=dap", "newer");
    std::fs::write(&path, &disk).unwrap();
    modified.debug_adapters.remove("gdb");
    modified.debug_enabled = Some(true);
    let err = modified.save_to(&path, &base).unwrap_err();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), disk);
    CommandConflict::of(&err)
        .unwrap()
        .discard(&mut modified, &mut base);
    assert_eq!(base.debug_adapters["gdb"], "newer");
    assert_eq!(modified.debug_adapters, base.debug_adapters);
    assert_eq!(modified.debug_enabled, Some(true));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saving_lsp_commands_updates_environment_and_removes_language_aliases() {
    let dir = std::env::temp_dir().join(format!("winc-lsp-alias-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let text = r#"{"lsp":{"commands":{"JSON":"old","json":{"command":"new","env":{"FIXTURE":"before"}}}}}"#;
    std::fs::write(&path, text).unwrap();
    let base = Config::parse(text).0;
    let mut config = base.clone();
    config.lsp_commands.get_mut("json").unwrap()[0].env[0].1 = "after".into();
    let saved = config.save_to(&path, &base).unwrap();
    assert_eq!(saved.config, config);
    let base = saved.config;
    config.lsp_commands.remove("json");
    let saved = config.save_to(&path, &base).unwrap();
    assert_eq!(saved.config, config);
    assert!(saved.backup.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saving_lsp_command_edits_merges_environment_changes_and_preserves_conflicts() {
    let dir = std::env::temp_dir().join(format!("winc-lsp-write-conflict-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let text = r#"{"lsp":{"commands":{"python":[
        {"command":"old", /* keep */ "env":{"FIXTURE":"before"}}, "other"
    ]}}}"#;
    let base = Config::parse(text).0;
    let edit = |base: &Config, line: &str| {
        let mut config = base.clone();
        let entry = &mut config.lsp_commands.get_mut("python").unwrap()[0];
        *entry = crate::LspCommand::edited(Some(entry), line.to_owned());
        config
    };
    std::fs::write(&path, text.replace("before", "updated")).unwrap();
    let saved = edit(&base, "new").save_to(&path, &base).unwrap();
    let entry = &saved.config.lsp_commands["python"][0];
    assert_eq!(entry.line, "new");
    assert_eq!(entry.env[0].1, "updated");
    assert!(saved.backup.is_none());
    let merged = std::fs::read_to_string(&path).unwrap();
    assert!(merged.contains("/* keep */"));

    let disk = merged.replace("\"new\"", "\"external\"");
    std::fs::write(&path, &disk).unwrap();
    assert!(
        edit(&saved.config, "ours")
            .save_to(&path, &saved.config)
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), disk);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn structured_lsp_commands_preserve_program_boundaries_with_or_without_empty_args() {
    let (config, problems) = Config::parse(
        r#"{"lsp":{"commands":{
        "rust":{"command":"/opt/Test Tools/ls"},
        "go":{"command":"/opt/Test Tools/ls","args":[]}
    }}}"#,
    );
    assert!(problems.is_empty());
    for id in ["rust", "go"] {
        assert_eq!(
            crate::split_tool_command(&config.lsp_commands[id][0].line, None).unwrap(),
            ["/opt/Test Tools/ls"]
        );
    }
}

#[test]
fn configuration_diagnostics_hide_malformed_credential_values() {
    let (_, problems) = Config::parse_at(
        Path::new("config.json"),
        r#"{"ai":{"apiKey":1234567890123456}}"#,
        false,
    );
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].field, "ai.apiKey");
    assert!(!problems[0].message.contains("1234567890123456"));
}

#[test]
fn saving_server_settings_preserves_other_servers_and_reports_same_entry_conflicts() {
    let dir =
        std::env::temp_dir().join(format!("winc-server-settings-merge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let base = Config::parse(r#"{"lsp":{"servers":{"gopls":{}}}}"#).0;
    let edited = Config::parse(r#"{"lsp":{"servers":{"gopls":{"settings":{}},"ruff":{}}}}"#).0;
    std::fs::write(
        &path,
        r#"{"lsp":{"servers":{"gopls":{"future":true,"env":{}},"clangd":{"initializationOptions":{"current":true}}}}}"#,
    )
    .unwrap();
    let saved = edited.save_to(&path, &base).unwrap();
    assert!(saved.config.lsp_servers.contains_key("ruff"));
    assert!(saved.config.lsp_servers["gopls"].settings.is_some());
    assert!(
        saved.config.lsp_servers["clangd"]
            .initialization_options
            .is_some()
    );
    let written = std::fs::read_to_string(&path).unwrap();
    let raw = Json::parse(&written).unwrap();
    assert_eq!(
        raw.get("lsp")
            .unwrap()
            .get("servers")
            .unwrap()
            .get("gopls")
            .unwrap()
            .get("future"),
        Some(&Json::Bool(true))
    );

    let disk = r#"{"lsp":{"servers":{"gopls":{"settings":{"current":true}},"ruff":{}}}}"#;
    std::fs::write(&path, disk).unwrap();
    let mut remove = saved.config.clone();
    remove.lsp_servers.remove("gopls");
    assert!(remove.save_to(&path, &saved.config).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), disk);

    // 有效 JSON 中未完成的手工编辑，也不能被新增条目覆盖。
    for disk in [
        r#"{"lsp":{"servers":{"gopls":{},"ruff":["unfinished"]}}}"#,
        r#"{"lsp":{"servers":{"gopls":{"settings":"unfinished"}}}}"#,
        r#"{"lsp":{"servers":["unfinished"]}}"#,
    ] {
        std::fs::write(&path, disk).unwrap();
        assert!(edited.save_to(&path, &base).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), disk);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn command_writes_do_not_replace_unreadable_raw_entries() {
    let dir = std::env::temp_dir().join(format!("winc-lsp-raw-command-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let edited = Config::parse(r#"{"lsp":{"commands":{"rust":"new-server"}}}"#).0;
    let remote =
        Config::parse(r#"{"remote":{"hosts":{"me@build":{"lspCommands":{"rust":"new-server"}}}}}"#)
            .0;
    for (base, edited, disk) in [
        ("{}", &edited, r#"{"lsp":{"commands":{"rust":42}}}"#),
        (
            r#"{"lsp":{"commands":{"rust":"server"}}}"#,
            &edited,
            r#"{"lsp":{"commands":{"rust":["server",42]}}}"#,
        ),
        (
            "{}",
            &remote,
            r#"{"remote":{"hosts":{"me@build":{"lspCommands":{"rust":42}}}}}"#,
        ),
    ] {
        std::fs::write(&path, disk).unwrap();
        assert!(edited.save_to(&path, &Config::parse(base).0).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), disk);
        assert!(!path.with_extension("json.bak").exists());
    }

    let disk = r#"{"lsp":{"commands":{"go":42}}}"#;
    std::fs::write(&path, disk).unwrap();
    let result = edited.save_to(&path, &Config::default()).unwrap();
    assert!(result.config.lsp_commands.contains_key("rust"));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains(r#""go":42"#)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 远端默认值与各主机的压缩选择分别写回，非法环境变量名被忽略并报告。
#[test]
fn remote_default_server_dir_and_env_round_trip() {
    let text = r#"{
        "remote": {
            "serverDir": "  ~/.local/share/winc-server  ",
            "hosts": {
                "build": {"compression": true},
                "prod": {"compression": false}
            },
            "env": {
                "HTTP_PROXY": "http://127.0.0.1:7890",
                "BAD=NAME": "ignored"
            }
        }
    }"#;
    let (config, problems) = Config::parse(text);
    assert_eq!(
        config.remote_server_dir.as_deref(),
        Some("~/.local/share/winc-server")
    );
    assert_eq!(
        config.remote_env.get("HTTP_PROXY").map(String::as_str),
        Some("http://127.0.0.1:7890")
    );
    assert!(!config.remote_env.contains_key("BAD=NAME"));
    assert_eq!(config.remote_hosts["build"].compression, Some(true));
    assert_eq!(config.remote_hosts["prod"].compression, Some(false));
    assert_eq!(problems.len(), 1);

    let (reparsed, reparsed_problems) = Config::parse(&config.to_json());
    assert!(reparsed_problems.is_empty());
    assert_eq!(reparsed.remote_server_dir, config.remote_server_dir);
    assert_eq!(reparsed.remote_env, config.remote_env);
    assert_eq!(reparsed.remote_hosts, config.remote_hosts);
}

#[test]
fn open_editors_config_round_trip() {
    let text = r#"{
        "editor": {
            "openEditors": true,
            "openEditorsPosition": "right"
        }
    }"#;
    let (config, problems) = Config::parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config.open_editors, Some(true));
    assert_eq!(config.open_editors_position, Some(OutlinePosition::Right));

    let (reparsed, reparsed_problems) = Config::parse(&config.to_json());
    assert!(reparsed_problems.is_empty(), "{reparsed_problems:?}");
    assert_eq!(reparsed.open_editors, config.open_editors);
    assert_eq!(reparsed.open_editors_position, config.open_editors_position);
}

#[test]
fn files_encoding_and_fallbacks_round_trip() {
    let text = r#"{
        "files": {
            "encoding": "gb2312",
            "fallbackEncodings": ["gb18030", "shift-jis", "utf-8", "bogus"]
        }
    }"#;
    let (config, problems) = Config::parse(text);
    assert_eq!(config.files_encoding.as_deref(), Some("GBK"));
    assert_eq!(
        config.files_fallback_encodings,
        Some(vec!["gb18030".to_owned(), "Shift_JIS".to_owned()])
    );
    assert_eq!(problems.len(), 2, "{problems:?}");

    let (reparsed, reparsed_problems) = Config::parse(&config.to_json());
    assert!(reparsed_problems.is_empty(), "{reparsed_problems:?}");
    assert_eq!(reparsed.files_encoding, config.files_encoding);
    assert_eq!(
        reparsed.files_fallback_encodings,
        config.files_fallback_encodings
    );
}

#[test]
fn code_actions_on_save_resolve_and_round_trip() {
    let user_text = r#"{
        "format": {
            "codeActionsOnSave": {
                "source.fixAll": "explicit",
                "JavaScript": {
                    "source.removeUnusedImports.ts": "always",
                    "source.fixAll": "never"
                }
            }
        }
    }"#;
    let (user, problems) = Config::parse(user_text);
    assert!(problems.is_empty(), "{problems:?}");

    let project_text = r#"{
        "format": {
            "codeActionsOnSave": {
                "rust": { "source.fixAll": "never" }
            }
        }
    }"#;
    let (project, p_problems) = Config::parse(project_text);
    assert!(p_problems.is_empty(), "{p_problems:?}");

    let js = CodeActionsOnSave::resolve(
        &user.code_actions_on_save,
        Some(&project.code_actions_on_save),
        "javascript",
    );
    assert_eq!(js.get("source.fixAll"), Some(&CodeActionOnSave::Never));
    assert_eq!(
        js.get("source.removeUnusedImports.ts"),
        Some(&CodeActionOnSave::Always)
    );
    let rs = CodeActionsOnSave::resolve(
        &user.code_actions_on_save,
        Some(&project.code_actions_on_save),
        "rust",
    );
    assert_eq!(rs.get("source.fixAll"), Some(&CodeActionOnSave::Never));

    let (reparsed, reparsed_problems) = Config::parse(&user.to_json());
    assert!(reparsed_problems.is_empty(), "{reparsed_problems:?}");
    assert_eq!(reparsed.code_actions_on_save, user.code_actions_on_save);
}
