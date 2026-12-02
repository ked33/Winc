//! 「Git」页：模块开启时列出，各分组中的选项，以及与提交视图、配置文件同步的开关。

use super::*;

/// 「Git」页只在 Git 模块开启时列出，放着 Git 的选项；停在该页时关闭模块，改到模块页。
#[test]
fn the_git_page_is_listed_only_when_the_module_is_on() {
    let dir = sample_folder("settings-git-page");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_settings();
    let listed = |app: &App| {
        (app.settings_layout().pages.iter()).any(|&(page, _)| page == SettingsPage::Git)
    };
    assert!(!listed(&app));
    assert_eq!(Setting::GitConfirmPush.page(), SettingsPage::Git);
    assert_eq!(Setting::DiffInline.page(), SettingsPage::Git);

    // 在模块页开启后立即列出，「显示暂存区」「推送前确认」与「单栏差异视图」在该页。
    app.settings_toggle(Setting::GitModule);
    assert!(listed(&app));
    app.settings_show_page(SettingsPage::Git);
    let rows: Vec<Setting> = (app.settings_layout().rows.iter())
        .map(|row| row.setting)
        .collect();
    let expected = [
        Setting::GitPath,
        Setting::GitOpenWorktree,
        Setting::GitLogPlacement,
        Setting::GitScanDepth,
        Setting::GitTrustAllRepositories,
        Setting::GitStagingArea,
        Setting::GitTree,
        Setting::GitLineCounts,
        Setting::GitCommitHistory,
        Setting::GitGenerateCommitMessage,
        Setting::GitCombinedDiff,
        Setting::DiffInline,
        Setting::DiffCollapse,
        Setting::GitInlineBlame,
        Setting::GitPullMode,
        Setting::GitConfirmPush,
        Setting::GitRememberCredentials,
        Setting::GitAutoFetch,
    ];
    assert_eq!(rows, expected);
    // 调用模型的设置在单独的 AI 页，「AI 生成提交信息」的开关在 Git 页。
    app.settings_show_page(SettingsPage::Ai);
    let rows: Vec<Setting> = (app.settings_layout().rows.iter())
        .map(|row| row.setting)
        .collect();
    let expected = [
        Setting::AiBaseUrl,
        Setting::AiApiKey,
        Setting::AiProtocol,
        Setting::AiModel,
        Setting::AiTimeout,
    ];
    assert_eq!(rows, expected);
    assert!(!app.switch_on(Setting::GitGenerateCommitMessage));
    app.settings_show_page(SettingsPage::Git);
    // 代理不只管 Git：放在「通用」页的更新旁边，关掉 Git 模块也找得到。
    assert_eq!(Setting::SystemProxy.page(), SettingsPage::General);
    // 「树形显示更改」与提交视图「⋯」菜单里的是同一个开关，记在状态文件里。
    assert!(app.git.commit.flat() && !app.switch_on(Setting::GitTree));
    app.settings_toggle(Setting::GitTree);
    assert!(!app.git.commit.flat() && app.state.commit_tree);
    assert!(app.switch_on(Setting::GitTree));
    app.settings_toggle(Setting::GitTree);
    assert!(app.git.commit.flat() && !app.state.commit_tree);
    // 配置文件中打开「暂存区布局」后，提交视图随之切换。
    assert!(!app.git.commit.staging());
    let mut config = app.config.clone();
    config.git_staging_area = Some(true);
    app.adopt_config(config);
    assert!(app.git.commit.staging());

    // 配置文件中关闭 Git 模块：不再列出该页，停在该页时改到模块页。
    let mut config = app.config.clone();
    config.git_enabled = Some(false);
    app.adopt_config(config);
    assert!(!listed(&app));
    assert_eq!(app.settings_layout().page, SettingsPage::Modules);

    std::fs::remove_dir_all(&dir).unwrap();
}
