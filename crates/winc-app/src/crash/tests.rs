//! `crash` 的测试：日志内容的格式、信息长度上限，以及日志过大时的轮换。

use super::*;

#[test]
fn entries_name_the_version_thread_and_location() {
    let text = entry(42, "main", "src/a.rs:1:2", "boom");
    assert!(text.starts_with("time: 42\nversion: "), "{text}");
    assert!(text.contains("thread: main\nlocation: src/a.rs:1:2\n"));
    assert!(text.contains("message: boom\n"));
    if let Some(build) = winc_version::build_label() {
        assert!(text.contains(&format!("build: {build}\n")));
    }
    assert!(text.contains(winc_version::VERSION));
}

#[test]
fn long_messages_are_cut_on_a_character() {
    let text = entry(0, "main", "a", &"中".repeat(MAX_MESSAGE + 10));
    assert_eq!(text.matches('中').count(), MAX_MESSAGE);
}
