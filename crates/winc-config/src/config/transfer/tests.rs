//! 导出与导入设置的测试。

use super::*;

/// 返回本测试独用的空目录。
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("winc-transfer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn importing_replaces_the_config_file_and_keeps_a_backup() {
    let dir = scratch("import");
    let config = dir.join("config.json");
    let from = dir.join("settings.json");
    let old = "{\"editor\":{\"size\":13}}\n";
    let new = "{\n  // 字号\n  \"editor\": { \"size\": 15, \"unknown\": 1 },\n}\n";
    std::fs::write(&config, old).unwrap();
    std::fs::write(&from, new).unwrap();

    let imported = import_config(&from, &config).unwrap();
    assert_eq!(imported.config.editor_size, Some(15.0));
    assert_eq!(imported.problems.len(), 1, "{:?}", imported.problems);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), new);
    let backup = imported.backup.unwrap();
    assert_eq!(backup, dir.join("config.json.bak"));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), old);

    // 原来没有配置文件时不另存。
    std::fs::remove_file(&config).unwrap();
    std::fs::remove_file(&backup).unwrap();
    assert_eq!(import_config(&from, &config).unwrap().backup, None);
    assert!(!backup.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn importing_and_exporting_use_private_files_even_when_replacing_public_ones() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("private");
    let config = dir.join("config.json");
    let from = dir.join("settings.json");
    let backup = config.with_extension("json.bak");
    let exported = dir.join("export.json");
    for path in [&config, &backup, &exported] {
        std::fs::write(path, "{}\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let text = r#"{"lsp":{"commands":{"rust":{"command":"fake-ls","env":{"FIXTURE":"private"}}}}}"#;
    write_private(&from, text).unwrap();
    let imported = import_config(&from, &config).unwrap();
    assert_eq!(imported.backup.as_deref(), Some(backup.as_path()));
    export_config(&config, &exported).unwrap();
    assert_eq!(std::fs::read_to_string(&exported).unwrap(), text);
    for path in [&config, &backup, &exported] {
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_that_is_not_a_json_object_is_not_imported() {
    let dir = scratch("invalid");
    let config = dir.join("config.json");
    let from = dir.join("settings.json");
    let old = "{\"editor\":{\"size\":13}}\n";
    std::fs::write(&config, old).unwrap();
    for content in [&b"not json"[..], b"[1, 2]", b"{\"editor\": \xff}"] {
        std::fs::write(&from, content).unwrap();
        let error = import_config(&from, &config).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), old);
        assert!(!dir.join("config.json.bak").exists());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 导出后导入保留中键开关、灵敏度和独立的滚轮距离，也不影响平滑滚动开关。
#[test]
fn middle_button_scroll_preferences_survive_export_and_import() {
    let dir = scratch("middle-button-autoscroll");
    let source = dir.join("source.json");
    let exported = dir.join("exported.json");
    let destination = dir.join("config.json");
    let config = Config {
        middle_button_autoscroll: Some(false),
        middle_button_scroll_sensitivity: Some(160),
        wheel_scroll_distance: Some(210),
        smooth_scrolling: Some(true),
        // windows_scrolling_personality: Some(false),
        ..Config::default()
    };
    std::fs::write(&source, config.to_json()).unwrap();
    export_config(&source, &exported).unwrap();
    let imported = import_config(&exported, &destination).unwrap();
    assert!(imported.problems.is_empty());
    assert_eq!(imported.config, config);
    let (reloaded, problems) = Config::load_from(&destination);
    assert!(problems.is_empty());
    assert_eq!(reloaded, config);
    std::fs::remove_dir_all(&dir).unwrap();
}

// /// Windows Scrolling Personality 开关默认未设置，显式偏好往返读写且重置独立于平滑滚动。
// #[test]
// fn windows_scrolling_personality_round_trips_and_resets() {
//     let key = "editor.windowsScrollingPersonality";
//     let (defaults, problems) = Config::parse("{}");
//     assert!(problems.is_empty());
//     assert_eq!(defaults.windows_scrolling_personality, None);
//     assert!(!defaults.is_set(key));
//     assert!(!defaults.to_json().contains("windowsScrollingPersonality"));
//     for enabled in [false, true] {
//         let text = format!(
//             r#"{{"editor":{{"windowsScrollingPersonality":{enabled},"smoothScrolling":false}}}}"#
//         );
//         let (mut config, problems) = Config::parse(&text);
//         assert!(problems.is_empty(), "{problems:?}");
//         assert_eq!(config.windows_scrolling_personality, Some(enabled));
//         assert!(config.is_set(key));
//         let (restored, problems) = Config::parse(&config.to_json());
//         assert!(problems.is_empty());
//         assert_eq!(restored, config);
//         config.unset(key);
//         assert_eq!(config.windows_scrolling_personality, None);
//         assert_eq!(config.smooth_scrolling, Some(false));
//         assert!(!config.to_json().contains("windowsScrollingPersonality"));
//     }
//     let (config, problems) = Config::parse(r#"{"editor":{"windowsScrollingPersonality":"yes"}}"#);
//     assert_eq!(config.windows_scrolling_personality, None);
//     assert!(!problems.is_empty());
// }
