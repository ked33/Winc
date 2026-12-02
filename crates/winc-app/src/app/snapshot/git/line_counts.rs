//! 提交视图的增删行数：读完状态后在后台统计；提交视图不在侧栏中或关闭 `git.lineCounts` 时
//! 不统计。

use super::*;

/// 等待后台的状态和行数统计，返回 `path` 未暂存部分的行数：等到 `want` 或过了 `wait` 为止。
fn counted(
    app: &mut App,
    path: &Path,
    (want, wait): (Option<(usize, usize)>, std::time::Duration),
) -> Option<(usize, usize)> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        app.poll_git();
        let status = app.git.status.as_ref();
        let found = status.and_then(|s| s.line_counts.unstaged.get(path).copied());
        if found == want || std::time::Instant::now() > deadline {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// 等到结果出现的最长时间。
const SOON: std::time::Duration = std::time::Duration::from_secs(10);
/// 确认结果不会出现时等待的时间：足够后台读完状态并统计。
const A_WHILE: std::time::Duration = std::time::Duration::from_millis(800);

#[test]
fn line_counts_follow_the_status_and_stop_when_turned_off() {
    let dir = search_folder("git-line-counts");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "a\nb\n").unwrap();
    if !make_repo(&dir) {
        return;
    }
    let main = winc_config::files::canonicalize(dir.join("src/main.rs")).unwrap();
    std::fs::write(&main, "a\nb\nc\n").unwrap();
    let mut app = app_with(&dir, false);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    // 侧栏显示文件树时只读状态，不统计。
    app.git_refresh_status();
    assert_eq!(counted(&mut app, &main, (Some((1, 0)), A_WHILE)), None);
    assert!(app.git.status.is_some());

    // 切换到提交视图时统计：`a b` 改成 `a b c`，加一行。
    app.set_sidebar_view(SidebarView::Commit);
    assert_eq!(counted(&mut app, &main, (Some((1, 0)), SOON)), Some((1, 0)));

    // 关闭后刷新状态不再统计，沿用的旧结果也不绘制。
    app.settings_toggle(Setting::GitLineCounts);
    std::fs::write(&main, "a\nb\nc\nd\n").unwrap();
    app.git_refresh_status();
    assert_eq!(
        counted(&mut app, &main, (Some((2, 0)), A_WHILE)),
        Some((1, 0))
    );

    // 再打开时立即重新统计。
    app.settings_toggle(Setting::GitLineCounts);
    assert_eq!(counted(&mut app, &main, (Some((2, 0)), SOON)), Some((2, 0)));
    let _ = std::fs::remove_dir_all(&dir);
}
