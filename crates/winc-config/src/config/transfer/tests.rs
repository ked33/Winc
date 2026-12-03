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
fn exporting_copies_the_config_file_with_its_comments() {
    let dir = scratch("export");
    let config = dir.join("config.json");
    let to = dir.join("exported.json");
    let text = "{\n  // 字号\n  \"editor\": { \"size\": 15 }\n}\n";
    std::fs::write(&config, text).unwrap();
    export_config(&config, &to).unwrap();
    assert_eq!(std::fs::read_to_string(&to).unwrap(), text);

    // 没有配置文件：导出的文件为空对象，导入后全部为默认值。
    std::fs::remove_file(&config).unwrap();
    export_config(&config, &to).unwrap();
    assert_eq!(
        Config::parse(&std::fs::read_to_string(&to).unwrap()).0,
        Config::default()
    );
    std::fs::remove_dir_all(&dir).unwrap();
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
