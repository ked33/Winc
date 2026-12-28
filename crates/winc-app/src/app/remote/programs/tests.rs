//! `programs` 的测试：清单、下载地址、缓存的清理和取出的程序的核对。

use super::*;

#[test]
fn disabled_startup_skips_maintenance_until_first_enable() {
    let started = std::sync::Once::new();
    let runs = std::cell::Cell::new(0);
    let prepare = |on| maintain_if_enabled(on, &started, || runs.set(runs.get() + 1));
    prepare(false);
    assert!(!started.is_completed());
    prepare(true);
    prepare(true);
    assert_eq!(runs.get(), 1);
}

#[test]
fn only_files_named_after_a_system_are_server_programs() {
    for name in ["Linux-x86_64", "Linux-aarch64", "Darwin-arm64"] {
        assert!(is_system(name), "{name}");
    }
    // 构建目录中带哈希后缀的文件、调试信息和其他附属文件。
    for name in [
        "",
        "0a1b2c3d4e5f6071",
        "Linux-x86_64.d",
        "Linux-",
        "-x86_64",
        "a-b-c",
    ] {
        assert!(!is_system(name), "{name}");
    }
}

/// 清单逐项写出系统、字节数和 SHA-256；有一项写错时整个清单无效，不会只用其中一部分。
#[test]
fn the_manifest_lists_every_server_or_none() {
    let (a, b) = ("a".repeat(64), "0123456789abcdef".repeat(4));
    let listed = parse_manifest(&format!("Linux-x86_64:2840:{a}\n Darwin-arm64:17:{b}"));
    assert_eq!(listed.len(), 2);
    assert_eq!(
        (listed[1].system.as_str(), listed[1].size),
        ("Darwin-arm64", 17)
    );
    assert_eq!(listed[1].digest(), "0123456789abcdef");
    for wrong in ["x", ":1:", "Linux-x86_64:big:", "Linux-x86_64:1:ABC"] {
        assert!(parse_manifest(&format!("Darwin-arm64:17:{b} {wrong}")).is_empty());
    }
}

#[test]
fn servers_are_downloaded_from_the_update_channel() {
    let version = winc_version::VERSION;
    assert_eq!(
        server_url("", "beta=https://winc.si/releases/beta/", "Linux-x86_64").as_deref(),
        Some(format!("https://winc.si/releases/beta/winc-server-{version}-Linux-x86_64").as_str())
    );
    assert_eq!(server_url("", "", "Linux-x86_64"), None);
}

/// 单独的服务端下载源不依赖应用更新通道，且优先于通道中的地址。
#[test]
fn servers_can_be_downloaded_without_enabling_application_updates() {
    let version = winc_version::VERSION;
    let base = format!("https://github.com/DEEIX-AI/Winc/releases/download/v{version}/");
    let expected = format!("{base}winc-server-{version}-Windows-aarch64");
    for channels in ["", "stable=https://winc.si/releases"] {
        assert_eq!(
            server_url(&base, channels, "Windows-aarch64").as_deref(),
            Some(expected.as_str())
        );
    }
    assert_eq!(server_url(" / ", "", "Linux-x86_64"), None);
}

/// 安装位置或缓存中的程序要与清单相符才用：字节数和 SHA-256 都核对。
#[test]
fn a_program_is_used_only_when_it_matches_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("winc-server-Linux-x86_64");
    std::fs::write(&path, b"server").unwrap();
    let listed = Listed {
        system: "Linux-x86_64".to_owned(),
        size: 6,
        sha256: sha256(b"server"),
    };
    assert_eq!(read(&path, &listed).as_deref(), Some(&b"server"[..]));
    std::fs::write(&path, b"sErver").unwrap();
    assert_eq!(read(&path, &listed), None);
}

/// 手动导入任意文件名的下载文件时，校验大小与 SHA-256，匹配则写入缓存目录，不匹配则拒绝。
#[test]
fn manual_import_verifies_checksum_and_stores_in_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let listed = Listed {
        system: "Linux-x86_64".to_owned(),
        size: 11,
        sha256: sha256(b"winc-binary"),
    };

    // 错误文件被拒绝。
    let wrong = dir.path().join("downloaded-wrong");
    std::fs::write(&wrong, b"wrong-bytes").unwrap();
    assert!(import_listed(&listed, &wrong, Some(&cache)).is_err());

    // 任意文件名的正确文件通过校验并写入 `<cache>/<digest>/winc-server-Linux-x86_64`。
    let good = dir.path().join("winc-server-9.9.9-Linux-x86_64");
    std::fs::write(&good, b"winc-binary").unwrap();
    let stored = import_listed(&listed, &good, Some(&cache)).unwrap();
    assert_eq!(
        stored,
        cache.join(listed.digest()).join("winc-server-Linux-x86_64")
    );
    assert_eq!(read(&stored, &listed).as_deref(), Some(&b"winc-binary"[..]));
}
