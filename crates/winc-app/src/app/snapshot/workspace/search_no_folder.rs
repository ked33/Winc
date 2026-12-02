//! 未打开目录时的侧栏搜索交互和截图。

use super::*;
use crate::keymap::Action;
use winit::window::CursorIcon;

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

#[test]
fn search_tab_without_folder_keeps_editor_focus() {
    let dir = sample_folder("search-tab-no-folder");
    let mut app = blank_app(false);
    app.open_path(&dir.join("a.txt"));
    app.set_sidebar(true);
    paint(&mut app);

    let tab = app
        .sidebar_tabs()
        .into_iter()
        .find(|&(_, view)| view == SidebarView::Search)
        .unwrap()
        .0;
    click(&mut app, center(tab));

    assert!(app.editor.workspace.is_none());
    assert_eq!(app.panels.sidebar.view, SidebarView::Search);
    assert_eq!(app.focus, Focus::Editor);
    assert!(app.status.message.is_none());
    assert!(app.panels.global.query.text().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_shortcuts_without_folder_keep_query_and_focus() {
    let dir = sample_folder("search-shortcut-no-folder");
    let mut app = blank_app(false);
    app.open_path(&dir.join("a.txt"));
    app.panels.global.query.set_text("previous query");

    for replace in [false, true] {
        app.set_sidebar(false);
        app.focus = Focus::Editor;
        assert!(app.files_search_seed().is_some());

        app.open_global_search(replace);

        assert!(app.sidebar_open());
        assert_eq!(app.panels.sidebar.view, SidebarView::Search);
        assert_eq!(app.focus, Focus::Editor);
        assert!(app.status.message.is_none());
        assert_eq!(app.panels.global.query.text(), "previous query");
        assert!(!app.panels.global.replace_open);
    }

    app.set_sidebar(false);
    app.run_action(Action::FocusSidebar);
    assert!(app.sidebar_open());
    assert_eq!(app.focus, Focus::Editor);
    app.toggle_sidebar();
    app.toggle_sidebar();
    assert_eq!(app.focus, Focus::Editor);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_open_folder_button_hovers_and_hidden_fields_are_inert() {
    let mut app = blank_app(false);
    app.open_global_search(false);
    paint(&mut app);

    let (x, y) = center(app.hits.search_open_folder.unwrap());
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.hover, Hover::Panel(PanelButton::OpenFolder));
    assert_eq!(app.pointer.cursor_icon, CursorIcon::Pointer);
    click(&mut app, (x, y));

    let parts = app.panel_parts();
    for rect in [parts.query, parts.case_toggle, parts.tools[0].0] {
        let (x, y) = center(rect);
        app.on_mouse_move(x, y);
        assert_eq!(app.pointer.hover, Hover::None);
        assert_eq!(app.pointer.cursor_icon, CursorIcon::Default);
        click(&mut app, (x, y));
        assert_eq!(app.focus, Focus::Editor);
    }
}

#[test]
fn search_folder_picker_starts_at_active_local_file_parent() {
    let dir = sample_folder("search-folder-picker-start");
    let mut app = blank_app(false);
    assert_eq!(app.search_folder_start(), None);

    app.new_file();
    assert_eq!(app.search_folder_start(), None);

    app.open_path(&dir.join("src/main.rs"));
    assert_eq!(app.search_folder_start(), Some(dir.join("src").as_path()));

    let target = winc_backend::Target::new("example").unwrap();
    let remote = winc_backend::virtual_path(&target, b"/home/user/main.rs");
    app.editor.active_mut().unwrap().path = Some(remote);
    assert_eq!(app.search_folder_start(), None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_panel_restores_inputs_on_pick_and_empty_state_on_close() {
    let dir = sample_folder("search-panel-folder-transition");
    let mut app = blank_app(false);
    app.open_global_search(false);
    paint(&mut app);
    assert!(app.hits.search_open_folder.is_some());

    app.on_picked(Pick::FolderOf(dir.clone()), Some(dir.clone()));
    paint(&mut app);
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert_eq!(app.panels.sidebar.view, SidebarView::Search);
    assert!(app.hits.search_open_folder.is_none());
    app.focus = Focus::Editor;
    let query = app.panels.global.query.view.area;
    assert!(query.w > 0.0);
    click(&mut app, center(query));
    assert_eq!(app.focus, Focus::GlobalQuery);

    app.close_folder_now();
    app.toggle_sidebar();
    paint(&mut app);
    assert!(app.editor.workspace.is_none());
    assert_eq!(app.panels.sidebar.view, SidebarView::Search);
    assert!(app.hits.search_open_folder.is_some());
    let (x, y) = center(query);
    assert_eq!(app.field_at(x, y), None);
    click(&mut app, (x, y));
    assert_eq!(app.focus, Focus::Editor);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "手动生成截图"]
fn search_sidebar_no_folder_screenshots() {
    let dir = sample_folder("search-sidebar-no-folder-screenshots");
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        let mut app = blank_app(dark);
        app.open_path(&dir.join("a.txt"));
        app.open_global_search(false);
        shoot(&mut app, &format!("search-sidebar-no-folder-{theme}"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn find_in_files_dialog_without_folder_asks_to_open_one() {
    use winit::keyboard::{Key, NamedKey};

    let dir = sample_folder("find-in-files-dialog-no-folder");
    let mut app = blank_app(false);
    app.open_path(&dir.join("a.txt"));
    app.config.find_in_files = Some(winc_config::SearchStyle::Dialog);
    // Esc 选「取消」，回车选「打开目录」：两者都关掉提示框，不打开搜索对话框。
    for key in [NamedKey::Escape, NamedKey::Enter] {
        assert!(app.run_action(Action::FindInFiles));
        let alert = app.overlays.alert.as_ref().expect("提示先打开目录");
        assert_eq!(alert.message, winc_i18n::t!("workspace-search-no-folder"));
        assert_eq!(alert.buttons.len(), 2);
        assert!(!app.search_dialog.open);
        assert!(app.alert_key(&Key::Named(key), false));
        assert!(app.overlays.alert.is_none());
        assert!(!app.search_dialog.open);
        assert_eq!(app.focus, Focus::Editor);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
