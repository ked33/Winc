//! 缩略图共用模式的设置入口、持久化、恢复默认与外部更新。

use super::*;
use winc_config::MinimapMode;

#[test]
fn minimap_mode_is_an_appearance_choice_with_fit_as_the_default() {
    let dir = sample_folder("settings-minimap-mode");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.config.minimap = Some(true);
    app.config.markdown_minimap = Some(false);
    app.open_settings();
    app.settings_show_page(SettingsPage::Appearance);
    assert_eq!(Setting::MinimapMode.page(), SettingsPage::Appearance);
    assert_eq!(Setting::MinimapMode.key(), Some("editor.minimapMode"));
    assert_eq!(
        Setting::MinimapMode.control(),
        crate::layout::SettingControl::Choice
    );
    assert_eq!(
        app.choice_text(Setting::MinimapMode),
        (
            crate::layout::minimap_mode_label(MinimapMode::Fit).to_owned(),
            false
        )
    );
    assert!(app.settings_layout().row(Setting::MinimapMode).is_some());
    app.settings_open_menu(Setting::MinimapMode);
    assert_eq!(
        app.overlays.context_menu.as_ref().map(|menu| &menu.target),
        Some(&MenuTarget::MinimapMode)
    );
    let listed: Vec<_> = menu_commands(&app)
        .into_iter()
        .map(|(command, _)| command)
        .collect();
    assert_eq!(
        listed,
        (0..MinimapMode::ALL.len())
            .map(MenuCommand::MinimapMode)
            .collect::<Vec<_>>()
    );
    assert!(app.menu_checked(MenuCommand::MinimapMode(1)));
    app.run_menu_command(MenuCommand::MinimapMode(0));
    assert_eq!(app.config.minimap_mode, Some(MinimapMode::Fixed));
    assert_eq!(app.config.minimap, Some(true));
    assert_eq!(app.config.markdown_minimap, Some(false));
    assert_eq!(
        app.choice_text(Setting::MinimapMode).0,
        crate::layout::minimap_mode_label(MinimapMode::Fixed)
    );
    app.settings_reset(Setting::MinimapMode);
    assert_eq!(app.config.minimap_mode, None);
    assert_eq!(
        app.config.minimap_mode.unwrap_or_default(),
        MinimapMode::Fit
    );
    assert_eq!(app.config.minimap, Some(true));
    assert_eq!(app.config.markdown_minimap, Some(false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn minimap_mode_is_saved_and_adopted_without_changing_visibility() {
    let dir = sample_folder("settings-minimap-mode-save");
    let mut app = app_with(&dir.join("short.rs"), false);
    let path = dir.join("settings.json");
    app.store.config_path = Some(path.clone());
    app.config.minimap = Some(false);
    app.config.markdown_minimap = Some(true);
    app.set_minimap_mode(MinimapMode::Fixed);
    let (saved, problems) = Config::parse(&std::fs::read_to_string(&path).unwrap());
    assert!(problems.is_empty());
    assert_eq!(saved.minimap_mode, Some(MinimapMode::Fixed));
    assert_eq!(saved.minimap, Some(false));
    assert_eq!(saved.markdown_minimap, Some(true));

    app.open_settings();
    app.settings_show_page(SettingsPage::Appearance);
    let mut external = app.config.clone();
    external.minimap_mode = Some(MinimapMode::Fit);
    app.adopt_config(external);
    assert_eq!(app.config.minimap_mode, Some(MinimapMode::Fit));
    assert_eq!(app.config.minimap, Some(false));
    assert_eq!(app.config.markdown_minimap, Some(true));
    assert_eq!(
        app.choice_text(Setting::MinimapMode).0,
        crate::layout::minimap_mode_label(MinimapMode::Fit)
    );
    assert!(!app.settings.changed.contains(&Setting::MinimapMode));
    assert_eq!(
        Config::parse(&std::fs::read_to_string(&path).unwrap())
            .0
            .minimap_mode,
        Some(MinimapMode::Fixed)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
