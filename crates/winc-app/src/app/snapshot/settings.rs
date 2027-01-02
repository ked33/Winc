//! 设置浮层的测试：模态行为、键盘遍历、快捷键打开、分类列表的滚动、窗口位置的记录，以及开始页的
//! 首次设置。

mod ai_key;
// 格式化设置页的测试用 sh 脚本冒充格式化工具。
mod appearance;
mod colors;
mod debug;
mod editor;
mod minimap;
mod motion;
mod plugins;
mod search;
mod shortcuts;
mod terminal;
mod transfer;

use super::*;
#[cfg(unix)]
use winc_editor::format::{PRESETS, Task};

/// 最大标签宽度在设置中默认不限制，步进跨过非法区间且可持久化和重置。
#[test]
fn tab_max_width_is_listed_persisted_and_defaults_to_unlimited() {
    let dir = sample_folder("settings-tab-max-width");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::TabMaxWidth;
    assert_eq!(setting.page(), SettingsPage::Files);
    assert_eq!(setting.key(), Some("editor.tabMaxWidth"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Stepper);
    let (text, down, up) = app.setting_value(setting);
    assert_eq!(text, winc_i18n::t!("settings-tab-max-width-unlimited"));
    assert!(down && !up);
    app.open_settings();
    app.settings_show_page(SettingsPage::Files);
    assert!(app.settings_layout().row(setting).is_some());
    for (up, expected) in [
        (true, Some(80)),
        (true, Some(90)),
        (false, Some(80)),
        (false, None),
    ] {
        app.settings_adjust(setting, up);
        assert_eq!(app.config.tab_max_width, expected);
        let (saved, problems) = Config::load_from(&config_path);
        assert!(problems.is_empty());
        assert_eq!(saved.tab_max_width, expected);
    }
    app.config.tab_max_width = Some(4096);
    assert!(app.setting_value(setting).2);
    app.settings_adjust(setting, true);
    assert_eq!(app.config.tab_max_width, Some(4096));
    app.config.tab_max_width = Some(85);
    app.settings_adjust(setting, false);
    assert_eq!(app.config.tab_max_width, Some(80));
    app.settings_reset(setting);
    assert_eq!(app.config.tab_max_width, None);
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.tab_max_width, None);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 多行标签列在标签设置中，默认开启，切换可持久化且重置恢复开启。
#[test]
fn wrap_tabs_is_listed_persisted_and_enabled_by_default() {
    let dir = sample_folder("settings-wrap-tabs");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::WrapTabs;
    assert_eq!(setting.page(), SettingsPage::Files);
    assert_eq!(setting.key(), Some("editor.wrapTabs"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(app.switch_on(setting));
    app.open_settings();
    app.settings_show_page(SettingsPage::Files);
    assert!(app.settings_layout().row(setting).is_some());

    for enabled in [false, true] {
        app.settings_toggle(setting);
        assert_eq!(app.config.wrap_tabs, Some(enabled));
        assert_eq!(app.switch_on(setting), enabled);
        let (saved, problems) = Config::load_from(&config_path);
        assert!(problems.is_empty());
        assert_eq!(saved.wrap_tabs, Some(enabled));
    }

    let mut config = app.config.clone();
    config.wrap_tabs = Some(false);
    app.adopt_config(config);
    assert!(!app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.wrap_tabs, None);
    assert!(app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.wrap_tabs, None);

    drop(app);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tab_hints_and_file_following_have_independent_defaults_and_reset() {
    let dir = sample_folder("settings-tab-hints-and-following");
    let mut app = app_with(&dir.join("short.rs"), false);
    let path = dir.join("config.json");
    app.store.config_path = Some(path.clone());
    let hints = Setting::TabNumberHints;
    let follow = Setting::FollowFileAndRestoreTabs;
    assert_eq!(hints.page(), SettingsPage::Files);
    assert_eq!(follow.page(), SettingsPage::General);
    assert_eq!(hints.key(), Some("editor.tabNumberHints"));
    assert_eq!(follow.key(), Some("editor.followFileAndRestoreTabs"));
    assert!(!app.switch_on(hints));
    assert!(app.switch_on(follow));
    app.open_settings();
    for setting in [hints, follow] {
        assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
        app.settings_show_page(setting.page());
        assert!(app.settings_layout().row(setting).is_some());
        app.settings_toggle(setting);
    }
    let (saved, problems) = Config::load_from(&path);
    assert!(problems.is_empty());
    assert_eq!(saved.tab_number_hints, Some(true));
    assert_eq!(saved.follow_file_and_restore_tabs, Some(false));
    assert_eq!(saved.restore_folder, None);
    app.settings_reset(follow);
    assert!(app.switch_on(follow) && app.switch_on(hints));
    app.settings_reset(hints);
    assert!(!app.switch_on(hints));
    let (reset, problems) = Config::load_from(&path);
    assert!(problems.is_empty());
    assert_eq!(reset.tab_number_hints, None);
    assert_eq!(reset.follow_file_and_restore_tabs, None);
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// 隐藏开关默认开启，旧配置仍以 true 表示显示，隐藏后首个标签接管原按钮区域。
#[test]
fn hiding_tab_navigation_reclaims_space_and_preserves_the_config_key() {
    let dir = sample_folder("settings-tab-navigation");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::TabBarNavigation;
    assert_eq!(setting.page(), SettingsPage::Files);
    assert_eq!(setting.key(), Some("editor.tabBarNavigation"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(app.switch_on(setting));
    paint(&mut app);
    assert!(app.tabs.nav.is_none());
    assert_eq!(app.tabs.view, app.layout.tabs);

    app.settings_toggle(setting);
    paint(&mut app);
    assert!(!app.switch_on(setting));
    let (shown, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(shown.tab_bar_navigation, Some(true));
    let [back, forward] = app.tabs.nav.unwrap();
    assert!(app.tabs.view.x >= forward.right());
    let x = back.x + back.w / 2.0;
    let y = back.y + back.h / 2.0;
    assert_eq!(app.hover_at(x, y), Hover::TabNav(false));

    app.settings_toggle(setting);
    paint(&mut app);
    assert!(app.switch_on(setting));
    let (hidden, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(hidden.tab_bar_navigation, Some(false));
    assert!(app.tabs.nav.is_none());
    assert_eq!(app.tabs.view, app.layout.tabs);
    assert_eq!(app.hover_at(x, y), Hover::Tab(0, false));

    app.adopt_config(shown);
    assert!(!app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.tab_bar_navigation, None);
    assert!(app.switch_on(setting));
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn settings_is_a_modal_over_the_whole_window() {
    let dir = search_folder("settings-modal");
    let mut app = app_with(&dir.join("a.txt"), false);
    let tabs = app.editor.documents.len();

    app.open_settings();
    assert!(app.settings.open);
    assert_eq!(app.focus, Focus::SettingsSearch);
    // 设置不是标签：标签数量不变，当前文档仍是原来的文档。
    assert_eq!(app.editor.documents.len(), tabs);
    assert_eq!(app.editor.active().unwrap().name(), "a.txt");

    // 卡片相对整个窗口居中，而不是相对编辑区居中（遮罩覆盖侧栏和编辑区）。
    let layout = app.settings_layout();
    let window = app.layout.window;
    let editor = app.layout.editor;
    assert!((layout.card.x + layout.card.w / 2.0 - window.w / 2.0).abs() <= 1.0);
    assert!((layout.card.x + layout.card.w / 2.0 - (editor.x + editor.w / 2.0)).abs() > 50.0);

    // 模态：下层的文件树和编辑区不响应悬停；按键不会修改文档。
    let tree = app.layout.tree;
    app.on_mouse_move(tree.x + 4.0, tree.y + 4.0);
    assert_eq!(app.pointer.hover, Hover::None);
    let before = app.editor.active().unwrap().revision;
    app.edit_field(|f| f.insert("x"));
    assert_eq!(app.editor.active().unwrap().revision, before);

    // 点击遮罩关闭设置，焦点回到编辑区；该次点击不传递到下层。
    click(&mut app, (window.x + 4.0, window.bottom() - 4.0));
    assert!(!app.settings.open);
    assert_eq!(app.focus, Focus::Editor);

    // 关闭按钮同样可以关闭设置。
    app.open_settings();
    let close = settings_point(&app, SettingsPart::Close);
    click(&mut app, close);
    assert!(!app.settings.open);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_keyboard_walks_every_item_and_adjusts() {
    let dir = search_folder("settings-keys");
    let mut app = app_with(&dir, false);
    // 终端模块开启时才列出「终端」页。
    app.config.terminal_enabled = Some(true);
    app.open_settings();

    // 从第一页走到最后一页：依次经过通用到模块各页的每一行、快捷键页的搜索框，最后是关于页的各行，
    // 到达末尾后不再移动。越过一页的末项时自动换页，右侧显示该页内容。格式化页列出的语言随机器上装
    // 了哪些工具而变，步数按全部设置项计算。
    let mut seen = vec![app.settings.selected];
    for _ in 0..Setting::all(&app.settings.listed, app.settings_modules()).len() + 2 {
        app.settings_move(true);
        if seen.last() != Some(&app.settings.selected) {
            seen.push(app.settings.selected);
        }
    }
    assert_eq!(
        seen,
        Setting::all(&app.settings.listed, app.settings_modules())
    );
    assert_eq!(app.settings.selected, Setting::Sponsor);
    assert_eq!(app.settings_layout().page, SettingsPage::About);
    // 页面重组和平台选项会改变各页行数；按最终元数据逐项反向走，核对跨页和焦点。
    let all = Setting::all(&app.settings.listed, app.settings_modules());
    for &expected in all.iter().rev().skip(1) {
        app.settings_move(false);
        assert_eq!(app.settings.selected, expected);
        assert_eq!(app.settings_layout().page, expected.page());
        let focus = if expected == Setting::KeySearch {
            Focus::KeySearch
        } else {
            Focus::Settings
        };
        assert_eq!(app.focus, focus, "{expected:?}");
    }
    // 已到第一项，再向上仍停在那里。
    app.settings_move(false);
    assert_eq!(app.settings.selected, Setting::Language);
    // 主题：← → 在三个选项之间切换，到头后不再变化。
    app.settings_show_page(SettingsPage::Appearance);
    assert_eq!(app.settings.selected, Setting::Theme);
    app.set_theme_choice(ThemeChoice::Auto);
    app.settings_step(true);
    assert_eq!(app.appearance.theme_choice, ThemeChoice::Light);
    assert!(!app.palette.dark);
    app.settings_step(true);
    assert_eq!(app.appearance.theme_choice, ThemeChoice::Dark);
    assert!(app.palette.dark);
    app.settings_step(true);
    assert_eq!(app.appearance.theme_choice, ThemeChoice::Dark);

    // 语言：← → 不改变选择。
    app.settings_show_page(SettingsPage::General);
    assert_eq!(app.settings.selected, Setting::Language);
    app.settings_step(true);
    assert_eq!(app.config.language, None);

    // 「模式」之后依次是导入入口和浅色主题。外观为深色时选一个浅色主题，外观随之切换。隔着
    // 「新建主题」是深色主题：→ 换到下一个，外观回到深色；到头后不再变化。
    app.settings_show_page(SettingsPage::Appearance);
    app.settings_move(true);
    assert_eq!(app.settings.selected, Setting::ImportTheme);
    app.settings_move(true);
    assert_eq!(app.settings.selected, Setting::LightTheme);
    app.settings_step(true);
    assert_eq!(app.config.light_theme.as_deref(), Some("winc-paper"));
    assert_eq!(app.appearance.theme_choice, ThemeChoice::Light);
    assert!(appearance::shows_theme(&app, false, 1));
    app.settings_move(true);
    app.settings_move(true);
    assert_eq!(app.settings.selected, Setting::DarkTheme);
    app.settings_step(true);
    assert_eq!(app.config.dark_theme.as_deref(), Some("winc-slate"));
    assert_eq!(app.appearance.theme_choice, ThemeChoice::Dark);
    assert!(appearance::shows_theme(&app, true, 1));
    for _ in 0..10 {
        app.settings_step(true);
    }
    let last = app.appearance.themes.list(true).len() - 1;
    assert!(appearance::shows_theme(&app, true, last));
    // 跟随系统时只换那一种外观的主题，现在的配色不变。
    app.set_theme_choice(ThemeChoice::Auto);
    let before = Arc::clone(&app.palette);
    app.set_named_theme(!before.dark, 3);
    assert!(Arc::ptr_eq(&app.palette, &before));
    for _ in 0..10 {
        app.settings_step(false);
    }
    assert_eq!(app.theme_slot(true), 0);
    if before.dark {
        assert!(appearance::shows_theme(&app, true, 0));
    } else {
        assert!(Arc::ptr_eq(&app.palette, &before));
    }

    // 编辑器字号（「编辑器」页的第二项）：→ 加 0.5；到达上限后不再变化，对应一侧的按钮变淡。
    app.settings_show_page(SettingsPage::Editor);
    app.settings_move(true);
    assert_eq!(app.settings.selected, Setting::EditorSize);
    let before = app.fonts.code;
    app.settings_step(true);
    assert_eq!(app.fonts.code, before + 0.5);
    for _ in 0..40 {
        app.settings_step(true);
    }
    assert_eq!(
        app.config.editor_size,
        Some(*Config::EDITOR_SIZE_RANGE.end())
    );
    assert!(app.setting_value(Setting::EditorSize).2);

    // 测试环境没有配置路径，这些改动都不会写入磁盘。
    assert!(app.store.config_path.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_open_from_the_shortcut_without_a_tab() {
    let dir = search_folder("settings-shortcut");
    let mut app = app_with(&dir, false);
    assert!(app.editor.active.is_none(), "只开了目录，没有标签");
    paint(&mut app);

    // 顶栏右端没有按钮：标签栏一直延伸到右端。
    assert_eq!(app.layout.tabs.right(), app.layout.top_bar.right() - 8.0);

    // ⌘,（其他系统上是 Ctrl+,）在任何地方都能打开设置；macOS 的菜单栏「设置…」走同一个动作。
    assert!(app.run_action(crate::keymap::Action::Settings));
    assert!(app.settings.open);

    let _ = std::fs::remove_dir_all(&dir);
}

/// 窗口矮、放不下全部分类时，分类列表在搜索框下方单独滚动：滚轮和拖动滚动条都可以，正文不动；
/// 从其他地方切换到列表下方的页时，列表滚到能看到它。
#[test]
fn settings_categories_scroll_below_the_search_field() {
    use winit::event::{MouseScrollDelta, TouchPhase};

    let mut app = blank_app(false);
    app.frame.renderer = Some(offscreen(&app, (1000.0, 440.0), SCALE));
    app.config.ui_zoom = Some(125);
    app.apply_zoom();
    app.open_settings();
    app.settings.motion = None;
    let layout = app.settings_layout();
    let about = SettingsPart::Page(SettingsPage::About);
    assert!(settings_point(&app, about).1 >= layout.nav.bottom());

    let at = (
        layout.nav.x + layout.nav.w / 2.0,
        layout.nav.bottom() - 20.0,
    );
    app.on_mouse_move(at.0, at.1);
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -12.0), TouchPhase::Moved);
    let (x, y) = settings_point(&app, about);
    assert!(layout.nav_body.contains(x, y));
    assert_eq!(app.settings.scroll, 0.0);
    click(&mut app, (x, y));
    assert_eq!(app.settings.selected.page(), SettingsPage::About);
    let scrolled = app.settings_layout();
    assert_eq!(scrolled.search, layout.search);
    assert!(scrolled.nav_scroll > 0.0);

    // 把滑块拖到顶端，回到第一项。
    let thumb = crate::layout::settings_thumb(
        scrolled.nav_body,
        scrolled.nav_scroll,
        scrolled.nav_max_scroll,
    )
    .unwrap();
    let bar_x = thumb.x + thumb.w / 2.0;
    app.on_mouse_move(bar_x, thumb.y + thumb.h / 2.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(bar_x, scrolled.nav_body.y);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.settings.nav_scroll, 0.0);
    let general = SettingsPart::Page(SettingsPage::General);
    let (x, y) = settings_point(&app, general);
    assert_eq!(app.settings_part_at(x, y), Some(general));

    app.settings_show_page(SettingsPage::About);
    let (x, y) = settings_point(&app, about);
    assert!(app.settings_layout().nav_body.contains(x, y));
}

/// 创建格式化设置页测试用的应用，返回应用及其项目目录。
///
/// 项目的 `pyproject.toml` 中配置了 Ruff；`PATH` 中只有 `bin` 目录，其中有 `rustfmt`、`gofmt`、
/// `jq`，没有 `ruff`。因此哪些工具能找到，与本机实际安装的工具无关。
#[cfg(unix)]
pub(super) fn format_settings_app(name: &str, dark: bool) -> (App, PathBuf) {
    let dir = search_folder(name);
    std::fs::write(
        dir.join("pyproject.toml"),
        "[tool.ruff]\nline-length = 100\n",
    )
    .unwrap();
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for tool in ["rustfmt", "gofmt", "jq"] {
        winc_backend::testing::write_script(&bin.join(tool), "#!/bin/sh\ncat\n");
    }

    let mut app = app_with(&dir, dark);
    app.format.formatter = winc_editor::format::Formatter::with_vars(vec![(
        std::ffi::OsString::from("PATH"),
        bin.into_os_string(),
    )]);
    app.config
        .format_commands
        .insert("json".to_owned(), "jq --indent 4 .".to_owned());
    (app, dir)
}

#[test]
fn settings_stepper_rejects_a_decimal_paste_in_an_integer_field() {
    let mut app = blank_app(false);
    app.config.tab_width = Some(2);
    app.editor.tab_width = 2;
    app.open_settings_local(crate::winc::SettingsTarget::Setting(Setting::TabWidth));
    click_part(&mut app, SettingsPart::Field(Setting::TabWidth));
    let revision = app.store.config_rev;
    // 15 是合法的制表符长度，不能在粘贴时去掉小数点后误写。
    app.clipboard.copied = Some("1.5".into());
    app.paste();
    assert_eq!(app.focused_field().unwrap().text(), "2");
    assert!(matches!(app.settings.error, Some((Setting::TabWidth, _))));
    // 失焦回退后原值有效，既不保留草稿的感叹号，也不附带加一。
    click_part(&mut app, SettingsPart::Increase(Setting::TabWidth));
    assert!(app.settings.editing.is_none());
    assert!(app.settings.error.is_none());
    assert_eq!(app.config.tab_width, Some(2));
    assert_eq!(app.store.config_rev, revision);

    // 点击恢复时不先把草稿写入磁盘，运行中的宽度也要恢复。
    click_part(&mut app, SettingsPart::Field(Setting::TabWidth));
    app.insert_field_text("8");
    paint(&mut app);
    click_part(&mut app, SettingsPart::Reset(Setting::TabWidth));
    assert_eq!(app.store.config_rev, revision + 1);
    assert_eq!(app.config.tab_width, None);
    assert_eq!(app.editor.tab_width, Editor::DEFAULT_TAB_WIDTH);
}

/// 编辑过程中切换配置来源，不能把未提交的字体或开始编辑时的旧值写回。
#[test]
fn cancelling_a_font_draft_preserves_an_external_change() {
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_start_editing(Setting::EditorFont);
    app.insert_field_text("draft");
    assert_eq!(app.config.editor_font, None);
    app.config.editor_font = Some("external".into());
    app.settings_cancel_field();
    assert_eq!(app.config.editor_font.as_deref(), Some("external"));
}

#[test]
fn changing_vim_case_options_affects_the_next_substitution() {
    let mut editor = Editor::default();
    editor.open_untitled_with("draft", "abc ABC foo FOO bar BAR");
    let mut app = App::for_test(editor, Config::default());
    app.focus = Focus::Editor;
    app.settings_toggle(Setting::VimMode);
    for (setting, command) in [
        (Setting::VimIgnoreCase, "s/ABC/1/g"),
        (Setting::VimSmartCase, "s/FOO/2/g"),
        (Setting::VimIgnoreCase, "s/bar/3/g"),
    ] {
        app.settings_toggle(setting);
        assert!(app.vim_press(winc_vim::Key::char(':')), "{command}");
        app.edit_field(|field| field.insert(command));
        app.submit_prompt();
    }
    assert_eq!(
        app.editor.active().unwrap().text().rope().unwrap(),
        "1 1 foo 2 3 BAR"
    );
}

#[cfg(windows)]
#[test]
fn standalone_settings_allows_native_resize_below_the_title_bar() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTBOTTOM, HTCLIENT, HTRIGHT};
    let mut app = blank_app(false);
    app.window.settings_only = true;
    app.window.controls = true;
    app.open_settings();
    let hit = app.window_hit_test();
    assert_eq!(hit.hit(799.0, 300.0, 800.0, 600.0, false), HTRIGHT);
    assert_eq!(hit.hit(400.0, 599.0, 800.0, 600.0, false), HTBOTTOM);
    assert_eq!(hit.hit(400.0, 599.0, 800.0, 600.0, true), HTCLIENT);
}

#[test]
fn settings_window_header_clears_window_controls() {
    let mut app = blank_app(false);
    app.config.plugins_enabled = Some(true);
    app.window.settings_only = true;
    app.window.controls = true;
    app.frame.renderer = Some(offscreen(&app, (860.0, 620.0), SCALE));
    app.set_window_controls(WindowControls::default());
    app.relayout();
    app.open_settings();
    app.settings_show_page(SettingsPage::Keys);
    let keys = app.keys_layout().header;
    shoot_if_asked(&mut app, "settings-window-keys");
    app.settings_show_page(SettingsPage::Plugins);
    shoot_if_asked(&mut app, "settings-window-plugins");
    let layout = app.settings_layout();
    let tools = layout.row(Setting::InstallPlugin).unwrap();
    let search = winc_layout::plugin_search_rect(tools);
    assert_eq!(app.window_control_rects().count(), 3);
    let items = [keys.search, keys.record, search, tools.control];
    let end = app.layout.controls.x - 8.0;
    assert!(
        items.iter().all(|r| r.w > 0.0 && r.right() <= end),
        "{items:?}, end = {end}"
    );
    assert!(keys.search.y >= layout.header.y && keys.search.bottom() <= layout.header.bottom());
    app.set_window_controls(WindowControls {
        left: WindowControl::ALL.to_vec(),
        right: Vec::new(),
    });
    let left_search = app.settings_layout().search;
    assert!(left_search.y >= app.layout.controls_left.bottom());
    assert!(left_search.w > 120.0);
}

#[test]
fn remote_settings_page_shows_global_defaults_and_host_overrides() {
    let mut app = blank_app(false);
    app.config.remote_enabled = Some(true);
    app.config.remote_server_dir = Some("~/.local/share/winc-server".into());
    app.config
        .remote_env
        .insert("HTTP_PROXY".into(), "http://127.0.0.1:7890".into());
    app.window.settings_only = true;
    app.frame.renderer = Some(offscreen(&app, (860.0, 680.0), SCALE));
    app.relayout();
    app.open_settings();
    app.settings_show_page(SettingsPage::Remote);

    let layout = app.settings_layout();
    assert!(layout.row(Setting::RemoteServerDir).is_some());
    assert!(layout.row(Setting::AddRemoteEnv).is_some());
    assert!(layout.row(Setting::HostServerDir).is_none());
    shoot_if_asked(&mut app, "settings-remote-global");

    app.settings.listed.remote_host = Some("prod");
    let layout = app.settings_layout();
    assert!(layout.row(Setting::HostServerDir).is_some());
    assert!(layout.row(Setting::AddHostEnv).is_some());
    shoot_if_asked(&mut app, "settings-remote-with-host");
}

/// Markdown 预览缩略图的开关位于预览组，与源码缩略图分别保存和恢复。
#[test]
fn markdown_minimap_is_listed_and_toggles_independently() {
    let mut app = blank_app(false);
    let setting = Setting::MarkdownMinimap;
    assert_eq!(setting.page(), SettingsPage::Markdown);
    assert_eq!(setting.key(), Some("markdown.minimap"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(!app.switch_on(setting));
    assert!(!app.switch_on(Setting::Minimap));
    app.open_settings();
    app.settings_show_page(SettingsPage::Markdown);
    assert!(app.settings_layout().row(setting).is_some());

    app.settings_toggle(setting);
    assert_eq!(app.config.markdown_minimap, Some(true));
    assert!(app.switch_on(setting));
    assert!(!app.switch_on(Setting::Minimap));
    app.settings_toggle(Setting::Minimap);
    app.settings_toggle(setting);
    assert_eq!(app.config.markdown_minimap, Some(false));
    assert!(!app.switch_on(setting));
    assert!(app.switch_on(Setting::Minimap));

    // 重载与重置预览配置不更改源码的缩略图偏好。
    let mut config = app.config.clone();
    config.markdown_minimap = Some(true);
    app.adopt_config(config);
    assert!(app.switch_on(setting));
    assert!(app.switch_on(Setting::Minimap));
    app.settings_reset(setting);
    assert_eq!(app.config.markdown_minimap, None);
    assert!(!app.switch_on(setting));
    assert!(app.switch_on(Setting::Minimap));
}

/// 标签预览缓存默认开启，设置页可持久化关闭，重载与恢复默认立即更新开关。
#[test]
fn markdown_preview_cache_is_listed_persisted_and_enabled_by_default() {
    let dir = sample_folder("settings-markdown-preview-cache");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::MarkdownKeepPreviewCache;
    assert_eq!(setting.page(), SettingsPage::Markdown);
    assert_eq!(setting.key(), Some("markdown.keepPreviewCache"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(app.switch_on(setting));
    app.open_settings();
    app.settings_show_page(SettingsPage::Markdown);
    assert!(app.settings_layout().row(setting).is_some());

    for enabled in [false, true] {
        app.settings_toggle(setting);
        assert_eq!(app.config.markdown_keep_preview_cache, Some(enabled));
        assert_eq!(app.switch_on(setting), enabled);
        let (saved, problems) = Config::load_from(&config_path);
        assert!(problems.is_empty());
        assert_eq!(saved.markdown_keep_preview_cache, Some(enabled));
    }

    let mut config = app.config.clone();
    config.markdown_keep_preview_cache = Some(false);
    app.adopt_config(config);
    assert!(!app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.markdown_keep_preview_cache, None);
    assert!(app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.markdown_keep_preview_cache, None);

    drop(app);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 双档离屏预排默认关闭。设置页可持久化，重载和恢复默认立即更新开关。
#[test]
fn markdown_stop_offscreen_layout_is_listed_persisted_and_resettable() {
    let dir = sample_folder("settings-markdown-stop-offscreen-layout");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::MarkdownStopOffscreenLayout;
    assert_eq!(setting.page(), SettingsPage::Markdown);
    assert_eq!(setting.key(), Some("markdown.stopOffscreenLayout"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(!app.switch_on(setting));
    app.open_settings();
    app.settings_show_page(SettingsPage::Markdown);
    assert!(app.settings_layout().row(setting).is_some());

    for enabled in [true, false] {
        app.settings_toggle(setting);
        assert_eq!(app.config.markdown_stop_offscreen_layout, Some(enabled));
        assert_eq!(app.switch_on(setting), enabled);
        let (saved, problems) = Config::load_from(&config_path);
        assert!(problems.is_empty());
        assert_eq!(saved.markdown_stop_offscreen_layout, Some(enabled));
    }

    let mut config = app.config.clone();
    config.markdown_stop_offscreen_layout = Some(true);
    app.adopt_config(config);
    assert!(app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.markdown_stop_offscreen_layout, None);
    assert!(!app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.markdown_stop_offscreen_layout, None);

    drop(app);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 诊断日志默认关闭，设置页可开关并持久化，重载与恢复默认立即更新开关。
#[test]
fn markdown_diagnostics_is_listed_persisted_and_resettable() {
    let dir = sample_folder("settings-markdown-diagnostics");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::MarkdownDiagnostics;
    assert_eq!(setting.page(), SettingsPage::Markdown);
    assert_eq!(setting.key(), Some("markdown.diagnostics"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(!app.switch_on(setting));
    app.open_settings();
    app.settings_show_page(SettingsPage::Markdown);
    assert!(app.settings_layout().row(setting).is_some());

    for enabled in [true, false] {
        app.settings_toggle(setting);
        assert_eq!(app.config.markdown_diagnostics, Some(enabled));
        assert_eq!(app.switch_on(setting), enabled);
        let (saved, problems) = Config::load_from(&config_path);
        assert!(problems.is_empty());
        assert_eq!(saved.markdown_diagnostics, Some(enabled));
    }

    let mut config = app.config.clone();
    config.markdown_diagnostics = Some(true);
    app.adopt_config(config);
    assert!(app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.markdown_diagnostics, None);
    assert!(!app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.markdown_diagnostics, None);

    drop(app);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn find_diagnostics_setting_persists_and_clears_pending_trace_on_reset() {
    let dir = sample_folder("settings-find-diagnostics");
    let mut app = app_with(&dir.join("short.rs"), false);
    let config_path = dir.join("config.json");
    app.store.config_path = Some(config_path.clone());
    let setting = Setting::FindDiagnostics;
    assert_eq!(setting.page(), SettingsPage::Editor);
    assert_eq!(setting.key(), Some("editor.findDiagnostics"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(!app.switch_on(setting));
    app.open_settings();
    app.settings_show_page(SettingsPage::Editor);
    assert!(app.settings_layout().row(setting).is_some());
    app.settings_toggle(setting);
    assert!(app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.find_diagnostics, Some(true));

    app.begin_find_key_trace(false);
    app.settings_reset(setting);
    assert!(!app.switch_on(setting));
    let (saved, problems) = Config::load_from(&config_path);
    assert!(problems.is_empty());
    assert_eq!(saved.find_diagnostics, None);
    let log = dir.join("logs").join("find-navigation.log");
    assert!(
        std::fs::read_to_string(log)
            .unwrap()
            .contains("end reason=disabled")
    );
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 浮动大纲默认关闭；设置页可独立切换，重新加载和恢复默认也不改变侧栏大纲。
#[test]
fn markdown_toc_is_listed_and_independent_of_the_sidebar_outline() {
    let mut app = blank_app(false);
    let setting = Setting::MarkdownToc;
    assert_eq!(setting.page(), SettingsPage::Markdown);
    assert_eq!(setting.key(), Some("markdown.toc"));
    assert_eq!(setting.control(), crate::layout::SettingControl::Switch);
    assert!(!app.switch_on(setting));
    assert!(app.switch_on(Setting::Outline));
    app.open_settings();
    app.settings_show_page(SettingsPage::Markdown);
    assert!(app.settings_layout().row(setting).is_some());

    app.settings_toggle(setting);
    assert_eq!(app.config.markdown_toc, Some(true));
    assert!(app.switch_on(setting));
    assert!(app.switch_on(Setting::Outline));
    app.settings_toggle(Setting::Outline);
    app.settings_toggle(setting);
    assert_eq!(app.config.markdown_toc, Some(false));
    assert!(!app.switch_on(setting));
    assert!(!app.switch_on(Setting::Outline));

    let mut config = app.config.clone();
    config.markdown_toc = Some(true);
    app.adopt_config(config);
    assert!(app.switch_on(setting));
    app.settings_reset(setting);
    assert_eq!(app.config.markdown_toc, None);
    assert!(!app.switch_on(setting));
    assert!(!app.switch_on(Setting::Outline));
}

/// 首次设置尚未完成时开始页只有「首次设置」：外观、主题和模块的修改立即生效并写入配置，语言
/// 和主题从菜单中选。点击「继续」或按回车进入快捷键一页，选好方案后点击「完成」或按回车换回
/// 开始操作，状态中记下已经完成。
#[test]
fn the_start_page_shows_only_first_time_setup_until_it_is_finished() {
    use crate::app::StartAction;
    use crate::app::input::context_menu::MenuTarget;
    let has = |app: &App, wanted: StartAction| app.hits.start.iter().any(|(_, a)| *a == wanted);
    let mut app = blank_app(false);
    paint(&mut app);
    assert!(has(&app, StartAction::Settings) && !has(&app, StartAction::SetupNext));

    app.state.setup_pending = true;
    paint(&mut app);
    let pick = |app: &mut App, wanted: StartAction| {
        let (rect, _) = *(app.hits.start.iter())
            .find(|(_, action)| *action == wanted)
            .unwrap();
        click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        paint(app);
    };
    // 语言、外观三段、主题、四个模块的开关和「继续」，没有开始操作。
    assert_eq!(app.hits.start.len(), 1 + 3 + 1 + 4 + 1);
    assert!(has(&app, StartAction::Module(Setting::PluginsModule)));
    assert!(!has(&app, StartAction::Settings));
    // 各控件的右端对齐在同一条线上。
    let right = |app: &App, wanted: StartAction| {
        let (rect, _) = *app.hits.start.iter().find(|(_, a)| *a == wanted).unwrap();
        rect.right()
    };
    // 下拉值的箭头与这条线对齐，悬停底色因此向右多出一段。
    let edge = right(&app, StartAction::SetupNext);
    let past = crate::theme::SETTINGS_GLYPH_PAD - 1.0;
    assert_eq!(right(&app, StartAction::Language), edge + past);
    assert_eq!(right(&app, StartAction::Theme), edge + past);
    assert_eq!(
        right(&app, StartAction::Module(Setting::GitModule)) - 6.0,
        edge
    );
    assert_eq!(
        right(&app, StartAction::Appearance(ThemeChoice::Dark)),
        edge - 2.0
    );

    pick(&mut app, StartAction::Appearance(ThemeChoice::Dark));
    assert_eq!(app.config.theme, Some(ThemeChoice::Dark));
    assert!(app.palette.dark);

    // 主题：弹出当前外观（深色）的主题菜单，当前的一项打勾，选中的写入深色主题的设置。
    pick(&mut app, StartAction::Theme);
    let menu = app.overlays.context_menu.as_ref().unwrap();
    assert_eq!(menu.target, MenuTarget::NamedTheme(true));
    let listed: Vec<_> = menu_commands(&app).into_iter().map(|(c, _)| c).collect();
    let all: Vec<_> = (0..app.appearance.themes.list(true).len())
        .map(|i| MenuCommand::NamedTheme(true, i))
        .collect();
    assert_eq!(listed, all);
    assert!(app.menu_checked(MenuCommand::NamedTheme(true, 0)));
    app.run_menu_command(MenuCommand::NamedTheme(true, 2));
    paint(&mut app);
    assert_eq!(app.theme_slot(true), 2);
    assert_eq!(app.config.light_theme, None);
    assert!(appearance::shows_theme(&app, true, 2));

    // 语言：弹出设置中同一个「语言」菜单。
    pick(&mut app, StartAction::Language);
    assert_eq!(
        app.overlays.context_menu.as_ref().unwrap().target,
        MenuTarget::Locale
    );
    app.overlays.context_menu = None;
    paint(&mut app);

    assert!(!app.git_enabled());
    pick(&mut app, StartAction::Module(Setting::GitModule));
    assert!(app.git_enabled());
    pick(&mut app, StartAction::Module(Setting::GitModule));
    assert!(!app.git_enabled());
    // 语言服务器由插件或配置提供，首次设置只切换独立模块。
    for setting in [
        Setting::TerminalModule,
        Setting::RemoteModule,
        Setting::PluginsModule,
    ] {
        assert_eq!(right(&app, StartAction::Module(setting)) - 6.0, edge);
        let before = app.switch_on(setting);
        pick(&mut app, StartAction::Module(setting));
        assert_ne!(app.switch_on(setting), before);
        pick(&mut app, StartAction::Module(setting));
        assert_eq!(app.switch_on(setting), before);
    }
    assert_eq!(app.config.lsp_enabled, None);

    // 快捷键一页：各方案在前，默认选中 IDEA 方案；选 VS Code 后完成，写入配置。「返回」回到
    // 上一页，选择保留。
    pick(&mut app, StartAction::SetupNext);
    assert!(app.setup.shown && app.setup.choice == 0);
    assert!(has(&app, StartAction::SetupKeymap(1)) && has(&app, StartAction::SetupBack));
    assert_eq!(right(&app, StartAction::FinishSetup), edge);
    pick(&mut app, StartAction::SetupKeymap(1));
    pick(&mut app, StartAction::SetupBack);
    assert!(!app.setup.shown && has(&app, StartAction::SetupNext));
    // 两页之间切换途中只有淡入的一页响应点击。
    let total = crate::app::setup::OUTRO;
    let clock = crate::app::animation::Clock::stopped(total, total.mul_f32(0.2));
    app.motion.setup_page = Some(clock);
    paint(&mut app);
    assert!(has(&app, StartAction::SetupNext) && !has(&app, StartAction::SetupBack));
    app.motion.setup_page = None;
    pick(&mut app, StartAction::SetupNext);
    assert_eq!(app.setup.choice, 1);
    pick(&mut app, StartAction::FinishSetup);
    assert!(!app.state.setup_pending);
    assert_eq!(app.config.keymap.as_deref(), Some("vscode"));
    assert_eq!(
        crate::keymap::current_preset(),
        crate::keymap::Preset::VsCode
    );
    assert!(has(&app, StartAction::Settings) && !has(&app, StartAction::FinishSetup));
    assert!(!has(&app, StartAction::Appearance(ThemeChoice::Auto)));

    // 回车等同于「继续」「完成」；启动动画期间各项尚未显示，回车不结束首次设置，点击也不响应。
    use crate::app::animation::Clock;
    use winit::keyboard::{Key, NamedKey};
    let (enter, total) = (Key::Named(NamedKey::Enter), crate::app::setup::INTRO);
    app.state.setup_pending = true;
    app.motion.setup_intro = Some(Clock::stopped(total, total.mul_f32(0.3)));
    paint(&mut app);
    assert!(app.hits.start.is_empty());
    assert!(!app.setup_key(&enter) && app.state.setup_pending);
    app.motion.setup_intro = None;
    app.setup.shown = false;
    paint(&mut app);
    assert!(has(&app, StartAction::SetupNext));
    assert!(!app.setup_key(&Key::Named(NamedKey::Escape)) && app.state.setup_pending);
    assert!(app.setup_key(&enter) && app.setup.shown && app.state.setup_pending);
    // 快捷键一页：上下键换选中的一项，`Esc` 回到上一页。
    let named = |key| Key::Named(key);
    app.setup_choose(0);
    assert!(app.setup_key(&named(NamedKey::ArrowDown)) && app.setup.choice == 1);
    assert!(app.setup_key(&named(NamedKey::ArrowUp)) && app.setup.choice == 0);
    assert!(app.setup_key(&named(NamedKey::Escape)) && !app.setup.shown);
    assert!(app.setup_key(&enter) && app.setup.shown);
    assert!(app.setup_key(&enter) && !app.state.setup_pending);
    assert!(!app.setup_key(&enter));

    // 有打开的标签时开始页不显示：不算正在显示首次设置。
    app.state.setup_pending = true;
    assert!(app.setup_shown());
    app.editor.new_untitled();
    assert!(!app.setup_shown());
}

#[cfg(not(windows))]
#[test]
fn the_window_frame_is_noted_once_resizing_settles() {
    use std::time::Instant;

    use crate::app::lifecycle::placement::FRAME_SETTLE;

    let dir = sample_folder("settings-window-settle");
    let mut app = app_with(&dir.join("short.rs"), false);
    let now = Instant::now();
    assert_eq!(app.window_frame_tick(now), None);

    // 记录时刻为最后一次变化之后 `FRAME_SETTLE`；到达之前不记录，到达之后不再唤醒。
    app.window_frame_changed();
    let due = app.window.frame_due.unwrap();
    assert!(due >= now + FRAME_SETTLE);
    assert_eq!(app.window_frame_tick(now), Some(due));
    assert_eq!(app.window_frame_tick(due), None);
    assert_eq!(app.window.frame_due, None);
    // 4. 项目配置文件：不存在时创建 .winc/config.json 并打开，已存在时不覆写内容。
    let project_config = winc_config::project_config_path(&dir);
    assert!(!project_config.exists());
    assert!(app.run_action(Action::OpenProjectConfigFile));
    assert!(project_config.exists());
    assert_eq!(
        app.editor.active().and_then(|d| d.path.as_deref()),
        Some(project_config.as_path())
    );
    let custom = "{\n  \"files\": {\"exclude\": [\"dist/**\"]}\n}\n";
    std::fs::write(&project_config, custom).unwrap();
    assert!(app.run_action(Action::OpenProjectConfigFile));
    assert_eq!(std::fs::read_to_string(&project_config).unwrap(), custom);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 从搜索结果打开配置，按未保存的文字定位键。新文件在手动保存时才创建，不覆盖后来出现的文件。
#[test]
fn settings_search_locates_config_keys_without_writing_files() {
    let dir = sample_folder("settings-config-key-jump");
    let path = dir.join("preferences/config.json");
    let mut app = app_with(&dir, false);
    app.store.config_path = Some(path.clone());
    app.run_editor_request(crate::winc::EditorRequest::OpenGlobalConfigKey("vim.keys"));
    app.wait_for_file_work();
    assert!(!path.parent().unwrap().exists());
    app.run(Command::Insert("{}".into()));
    app.save_active();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");

    app.select(1, 1);
    app.run(Command::Insert(
        r#"/* 注释中的 "keys" */ "vim": {"keys": []}"#.into(),
    ));

    app.open_settings();
    app.settings.search.set_text("vim.keys");
    app.settings_search_changed();
    click_part(
        &mut app,
        SettingsPart::Action(Setting::ConfigKey("vim.keys")),
    );
    app.wait_for_file_work();
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    assert_eq!(rope.slice(doc.selection.range()), r#""keys""#);
    assert_eq!(rope.char(doc.selection.to()), ':');
    assert!(doc.is_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");

    app.open_settings();
    app.settings.search.set_text("window.color");
    app.settings_search_changed();
    click_part(
        &mut app,
        SettingsPart::Action(Setting::ProjectConfigKey("window.color")),
    );
    app.wait_for_file_work();
    let project = winc_config::project_config_path(&dir);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_ref(), Some(&project));
    assert!(doc.is_new_file() && !doc.is_dirty());
    assert!(!project.parent().unwrap().exists());
    let project_text = r##"{"window":{"color":"#3366cc"}}"##;
    app.run(Command::Insert(project_text.into()));
    app.save_active();
    assert_eq!(std::fs::read_to_string(&project).unwrap(), project_text);

    // 配置窗口在此标签打开后先写出了另一份全局配置。手动保存必须保留双方的修改。
    let other = dir.join("config.json");
    app.store.config_path = Some(other.clone());
    app.open_global_config_key("terminal.shells");
    app.wait_for_file_work();
    app.run(Command::Insert("{}".into()));
    let external = r#"{"theme":"dark"}"#;
    std::fs::write(&other, external).unwrap();
    app.save_active();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), external);
    let doc = app.editor.active().unwrap();
    assert!(doc.is_dirty() && doc.in_conflict());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 关闭设置后记住上次停留的分类页与滚动位置，普通再打开及重启后恢复；
/// 明确入口跳转不被覆盖，搜索等临时状态不记入，模块关闭后安全回退到通用页（#2833）。
#[test]
fn settings_remembers_page_and_scroll_without_overriding_explicit_targets() {
    let dir = search_folder("settings-memory");
    let state_path = dir.join("state.json");
    let mut app = blank_app(false);
    app.store.state_path = Some(state_path.clone());
    app.config.git_enabled = Some(true);
    app.frame.renderer = Some(offscreen(&app, (860.0, 360.0), SCALE));
    app.relayout();

    // 1. 切到编辑器页并滚动后关闭，验证持久化并能在重启（重新加载 State）后恢复。
    app.open_settings_local(crate::winc::SettingsTarget::Default);
    app.settings_show_page(SettingsPage::Editor);
    app.settings.scroll = 140.0;
    app.settings.nav_scroll = 24.0;
    app.close_settings();
    winc_config::state_writer::flush();

    app.state = winc_config::State::load_from(&state_path);
    app.open_settings_local(crate::winc::SettingsTarget::Default);
    assert_eq!(app.settings.selected.page(), SettingsPage::Editor);
    assert!((app.settings.scroll - 140.0).abs() < 0.5);
    assert!((app.settings.nav_scroll - 24.0).abs() < 0.5);

    // 2. 明确入口仍跳到指定设置项，不被上次记忆覆盖。
    app.close_settings();
    app.open_settings_local(crate::winc::SettingsTarget::Setting(Setting::AutoSave));
    assert_eq!(app.settings.selected, Setting::AutoSave);
    assert_eq!(app.settings.selected.page(), SettingsPage::General);

    // 3. 在搜索状态下关闭不记住搜索词与搜索滚动，再次打开回到干净分类页。
    app.settings_show_page(SettingsPage::Markdown);
    app.settings.search.set_text("font");
    app.settings_search_changed();
    app.settings.scroll = 88.0;
    app.close_settings();
    app.open_settings_local(crate::winc::SettingsTarget::Default);
    assert_eq!(app.settings.selected.page(), SettingsPage::Markdown);
    assert_eq!(app.settings.search.text(), "");
    assert_eq!(app.settings.scroll, 0.0);

    // 4. 上次停留在 Git 页、随后关闭 Git 模块：再打开回退到通用页。
    app.settings_show_page(SettingsPage::Git);
    app.close_settings();
    app.config.git_enabled = Some(false);
    app.open_settings_local(crate::winc::SettingsTarget::Default);
    assert_eq!(app.settings.selected.page(), SettingsPage::General);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 查找命令在编辑区优先于全局单键和以此键开头的组合键。只有同范围改绑才会让出该键。
#[test]
fn shortcut_editor_distinguishes_scope_priority_from_reassignment() {
    use winc_keymap::{Action, RowId, When};
    let mut app = blank_app(false);
    app.open_settings();
    app.settings_show_page(SettingsPage::Keys);
    let (key, _) = app.current_keys(Action::FindNext)[0];
    let table = winc_keymap::current();
    let matches = |app: &App| app.settings.key_edit.as_ref().unwrap().matches(&table);

    let expected: &[(Action, When)] = if cfg!(target_os = "macos") {
        &[
            (Action::TerminalRecentDirs, When::Terminal),
            (Action::FindNext, When::EditorOrFind),
        ]
    } else {
        &[(Action::FindNext, When::EditorOrFind)]
    };
    app.start_key_edit(RowId::Action(Action::GitShowLog), true);
    for _ in 0..2 {
        app.key_edit_stroke(key);
        let found = matches(&app);
        assert_eq!(found.priorities, expected);
        assert!(found.conflicts.is_empty());
    }

    app.start_key_edit(RowId::Action(Action::FindPrevious), true);
    app.key_edit_stroke(key);
    let found = matches(&app);
    assert!(found.priorities.is_empty());
    assert!(found.conflicts.contains(&Action::FindNext));
}

/// 「新建终端」的终端专用键被占用后，再改绑仍会覆盖同范围的「滚动到顶部」。
#[test]
fn shortcut_reassignment_uses_all_preset_scopes() {
    use winc_keymap::{Action, Context, Custom, Lookup, Os, Preset, parse_spec};
    let mut custom = Custom::default();
    custom.set(Action::CloseTerminal, vec![parse_spec("cmd+t").unwrap()]);
    let table = custom.apply(Preset::VsCode, Os::Mac);
    let key = parse_spec("cmd+home").unwrap();
    let mut edit = KeyEdit::for_action(Action::NewTerminal, Preset::VsCode, Os::Mac);
    edit.recorded = Some(key);
    let found = edit.matches(&table);
    assert_eq!(found.conflicts, [Action::ScrollTerminalTop]);
    assert!(found.priorities.is_empty());

    custom.set(Action::NewTerminal, vec![key]);
    let saved = custom.apply(Preset::VsCode, Os::Mac);
    assert_eq!(
        winc_keymap::lookup(&saved, key.0, None, Context::Terminal),
        Lookup::Run(vec![Action::NewTerminal])
    );
}
