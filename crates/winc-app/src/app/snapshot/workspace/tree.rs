//! 文件树各行的测试：合并显示的目录、新建条目的输入行、排除规则。

use super::*;
use crate::keymap::Action;
use winit::keyboard::{Key, NamedKey};

mod rows;

/// 打开含 `src/main/java/{a,b}` 的目录，展开 `src`，并绘制一帧。
fn compact_app(name: &str) -> (App, PathBuf, usize) {
    let dir = sample_folder(name);
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("src/main/java/a")).unwrap();
    std::fs::create_dir_all(root.join("src/main/java/b")).unwrap();
    let mut app = app_with(&root, true);
    let root = app.editor.root().unwrap().to_path_buf();
    let row = row_of(&app, "src");
    let ws = app.editor.workspace.as_mut().unwrap();
    ws.toggle(row);
    ws.select(None);
    paint(&mut app);
    (app, root, row)
}

/// 返回第 `row` 行里合并显示的目录 `path` 的中点横坐标。
fn segment_x(app: &App, row: usize, path: &Path) -> f32 {
    app.hits
        .tree_segments
        .iter()
        .find(|(index, .., p)| *index == row && p == path)
        .map(|(_, left, right, _)| (left + right) / 2.0)
        .unwrap()
}

#[test]
fn the_compact_folders_setting_applies_at_once() {
    let (mut app, _, row) = compact_app("compact-setting");
    let label = |app: &App| {
        app.editor.workspace.as_ref().unwrap().rows()[row]
            .label()
            .into_owned()
    };
    assert_eq!(label(&app), "src/main/java");

    app.settings_toggle(Setting::CompactFolders);
    assert_eq!(label(&app), "src");
    paint(&mut app);
    assert!(app.hits.tree_segments.is_empty());

    app.settings_toggle(Setting::CompactFolders);
    assert_eq!(label(&app), "src/main/java");
}

#[test]
fn the_compact_setting_also_applies_to_the_folder_opened_at_startup() {
    let dir = sample_folder("compact-startup");
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("src/main/java/a")).unwrap();
    std::fs::create_dir_all(root.join("src/main/java/b")).unwrap();
    let mut editor = Editor::default();
    editor.open_folder(&root).unwrap();
    let config = Config {
        compact_folders: Some(false),
        ..Config::default()
    };
    let mut app = App::for_test(editor, config);
    let ws = app.editor.workspace.as_mut().unwrap();
    ws.toggle(0);
    assert_eq!(ws.rows()[0].label(), "src");
    assert_eq!(ws.rows()[1].label(), "main");
}

#[test]
fn supported_text_file_filter_follows_the_window_settings_and_folder() {
    let root = sample_folder("tree-file-filter");
    let archive = root.join("map.XMIND");
    let folder = root.join("assets.emmx");
    std::fs::write(&archive, []).unwrap();
    std::fs::create_dir(&folder).unwrap();
    let nested = folder.join("map.emmx");
    std::fs::write(&nested, []).unwrap();

    let mut editor = Editor::default();
    editor.open_folder(&root).unwrap();
    let config = Config {
        tree_hide_non_text_files: Some(true),
        ..Config::default()
    };
    let mut app = App::for_test(editor, config);
    let visible = |app: &App, path: &Path| {
        app.editor
            .workspace
            .as_ref()
            .unwrap()
            .row_of(path)
            .is_some()
    };
    assert!(!visible(&app, &archive));
    assert!(visible(&app, &folder));

    app.settings_toggle(Setting::HideNonTextFiles);
    assert!(visible(&app, &archive));
    let text = root.join("short.rs");
    app.start_rename(&text);
    let mut config = app.config.clone();
    config.tree_hide_non_text_files = Some(true);
    app.adopt_config(config);
    assert!(!visible(&app, &archive));
    let (input_row, _) = app.name_input_row().unwrap();
    assert_eq!(
        app.editor.workspace.as_ref().unwrap().rows()[input_row].path,
        text
    );
    app.close_name_input();

    app.open_folder_now(&folder);
    assert_eq!(app.editor.root(), Some(folder.as_path()));
    assert!(!visible(&app, &nested));
    app.settings_toggle(Setting::HideNonTextFiles);
    assert!(visible(&app, &nested));
}

#[test]
fn option_clicking_a_folder_expands_and_collapses_it_all_the_way() {
    let dir = sample_folder("recursive-click");
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("a/b/c")).unwrap();
    std::fs::create_dir_all(root.join("a/d/e")).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    let mut app = app_with(&root, true);
    paint(&mut app);
    let row = row_of(&app, "a");
    let click = |app: &mut App, modifiers| {
        let (x, y) = tree_row_center(app, row);
        app.pointer.modifiers = modifiers;
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
        app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
        paint(app);
    };
    let labels = |app: &App| -> Vec<String> {
        let ws = app.editor.workspace.as_ref().unwrap();
        ws.rows().iter().map(|e| e.label().into_owned()).collect()
    };
    let alt = winit::keyboard::ModifiersState::ALT;

    // 一次展开到底，单子目录仍然合并。
    click(&mut app, alt);
    assert_eq!(labels(&app), ["a", "b/c", "d/e", "other"]);

    // 再按 `⌥` 单击全部收起，之后普通单击只展开一层。
    click(&mut app, alt);
    assert_eq!(labels(&app), ["a", "other"]);
    click(&mut app, winit::keyboard::ModifiersState::empty());
    assert_eq!(labels(&app), ["a", "b", "d", "other"]);
}

/// 在文件树中单击（`clicks` 为 2 时双击）名为 `name` 的文件，之后画一帧。
fn click_tree_file(app: &mut App, root: &Path, name: &str, clicks: usize) {
    let ws = app.editor.workspace.as_ref().unwrap();
    let row = ws
        .rows()
        .iter()
        .position(|e| e.path == root.join(name))
        .unwrap();
    let (x, y) = (
        app.layout.tree.x + 60.0,
        app.tree_row_top(row) + TREE_ROW / 2.0,
    );
    // 与上一次单击无关：快速连续的测试步骤不被当成双击。
    app.pointer.last_click = None;
    for _ in 0..clicks {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
    }
    paint(app);
}

#[cfg(unix)]
#[test]
fn the_tree_reveals_the_spelling_used_to_open_a_file() {
    let dir = sample_folder("symlink-reveal");
    let target = dir.join("a.txt");
    let link = dir.join("b.txt");
    let other = dir.join("short.rs");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let mut app = app_with(&dir, false);
    paint(&mut app);
    let selected = |app: &App| {
        let ws = app.editor.workspace.as_ref().unwrap();
        ws.selected_entry().map(|entry| entry.path.clone())
    };

    click_tree_file(&mut app, &dir, "b.txt", 1);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_deref(), Some(target.as_path()));
    assert_eq!(selected(&app).as_ref(), Some(&link));
    let id = doc.id;

    app.open_path(&other);
    assert_eq!(selected(&app).as_ref(), Some(&other));
    app.activate_tab(app.editor.index_of(id).unwrap());
    assert_eq!(selected(&app).as_ref(), Some(&link));

    app.set_sidebar_view(SidebarView::Search);
    app.editor.workspace.as_mut().unwrap().select(None);
    app.set_sidebar_view(SidebarView::Files);
    assert_eq!(selected(&app).as_ref(), Some(&link));

    app.editor.workspace.as_mut().unwrap().select(None);
    app.locate_active_in_tree();
    assert_eq!(selected(&app).as_ref(), Some(&link));

    let tabs = app.editor.tab_count();
    click_tree_file(&mut app, &dir, "a.txt", 1);
    assert_eq!(app.editor.active().unwrap().id, id);
    assert_eq!(app.editor.tab_count(), tabs);
    assert_eq!(selected(&app).as_ref(), Some(&target));
    click_tree_file(&mut app, &dir, "b.txt", 1);
    assert_eq!(app.editor.active().unwrap().id, id);
    assert_eq!(selected(&app).as_ref(), Some(&link));

    // 用键盘打开文件树中选中的行，同样改用该行的写法。
    let ws = app.editor.workspace.as_mut().unwrap();
    let row = ws.rows().iter().position(|e| e.path == target);
    ws.select(row);
    app.run_action(crate::keymap::Action::OpenSelected);
    assert_eq!(app.editor.active().unwrap().id, id);
    assert_eq!(selected(&app).as_ref(), Some(&target));
    click_tree_file(&mut app, &dir, "b.txt", 1);

    std::fs::remove_file(&link).unwrap();
    app.locate_active_in_tree();
    assert_eq!(selected(&app).as_ref(), Some(&target));
    std::os::unix::fs::symlink(&other, &link).unwrap();
    app.locate_active_in_tree();
    assert_eq!(selected(&app).as_ref(), Some(&target));

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 回归：文件内的跳转以文档路径重新打开当前文件，不应改变文件树中选中的链接。
#[cfg(unix)]
#[test]
fn jumping_inside_a_file_opened_through_a_link_keeps_the_link_selected() {
    let dir = sample_folder("symlink-jump");
    let target = dir.join("usage.py");
    std::fs::write(&target, "def run():\n    total = 1\n    return total\n").unwrap();
    let link = dir.join("usage-link.py");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let mut app = app_with(&dir, false);
    paint(&mut app);
    click_tree_file(&mut app, &dir, "usage-link.py", 1);

    // 光标在局部变量的定义上，只有一处用法：直接跳到该用法（以文档路径打开当前文件）。
    let doc = app.editor.active().unwrap();
    let text = doc.text_range(0, usize::MAX).unwrap();
    let at = text.find("total").unwrap() + 1;
    app.select(at, at);
    app.go_to_definition();
    paint(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().pos_to_line_col(doc.selection.from()), (2, 11));
    let ws = app.editor.workspace.as_ref().unwrap();
    assert_eq!(ws.selected_entry().map(|e| &e.path), Some(&link));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn single_clicks_preview_files_in_one_tab() {
    let dir = sample_folder("preview-click");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dir.join(name), format!("{name}\n")).unwrap();
    }
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(true);
    paint(&mut app);
    // 文件树中是规范化后的路径（macOS 上临时目录经过符号链接）。
    let dir = winc_config::files::canonicalize(&dir).unwrap();
    let tabs = app.editor.documents.len();
    let active_name = |app: &App| {
        let doc = app.editor.active().unwrap();
        doc.path.as_ref().unwrap().file_name().unwrap().to_owned()
    };

    // 单击：在预览标签中打开，焦点留在文件树；单击下一个文件时就地替换，标签数不变。
    click_tree_file(&mut app, &dir, "a.txt", 1);
    assert_eq!(app.editor.documents.len(), tabs + 1);
    let preview = app.editor.active;
    assert_eq!(app.preview_index(), preview);
    assert_eq!(app.focus, Focus::Tree);
    click_tree_file(&mut app, &dir, "b.txt", 1);
    assert_eq!(app.editor.documents.len(), tabs + 1);
    assert_eq!(app.editor.active, preview);
    assert_eq!(active_name(&app), "b.txt");
    assert_eq!(app.preview_index(), preview);

    // 双击使其成为普通标签；之后单击的文件另开预览标签。
    click_tree_file(&mut app, &dir, "b.txt", 2);
    assert_eq!(app.preview_index(), None);
    click_tree_file(&mut app, &dir, "c.txt", 1);
    assert_eq!(app.editor.documents.len(), tabs + 2);
    assert_eq!(app.preview_index(), app.editor.active);

    // 编辑过的预览标签成为普通标签：下一次单击另开标签。
    app.focus = Focus::Editor;
    app.run(Command::Insert("x".into()));
    assert_eq!(app.preview_index(), None);
    click_tree_file(&mut app, &dir, "a.txt", 1);
    assert_eq!(app.editor.documents.len(), tabs + 3);

    // 以其他方式打开预览标签中的文件、双击其标签，都使其成为普通标签。
    app.open_path(&dir.join("a.txt"));
    assert_eq!(app.preview_index(), None);
    let a = app.editor.active().unwrap().id;
    app.remove_tabs(&[a]);
    click_tree_file(&mut app, &dir, "a.txt", 1);
    let index = app.preview_index().unwrap();
    let hit = app.hits.tabs.iter().find(|h| h.index == index).unwrap().tab;
    let (x, y) = (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
    app.pointer.last_click = None;
    for _ in 0..2 {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
    }
    assert_eq!(app.preview_index(), None);

    // 关闭设置后，单击在普通标签中打开。
    app.config.preview_on_click = Some(false);
    let before = app.editor.documents.len();
    click_tree_file(&mut app, &dir, "c.txt", 1);
    click_tree_file(&mut app, &dir, "b.txt", 1);
    assert_eq!(app.editor.documents.len(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截图：预览标签（名称倾斜）和设置中的开关。
#[test]
#[ignore]
fn shoot_preview_tab() {
    let dir = sample_folder("preview-shot");
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(true);
    paint(&mut app);
    let dir = winc_config::files::canonicalize(&dir).unwrap();
    click_tree_file(&mut app, &dir, "Cargo.toml", 2);
    click_tree_file(&mut app, &dir, "short.rs", 1);
    shoot(&mut app, "preview-tab-light");
    app.open_settings();
    app.settings_show_page(crate::layout::SettingsPage::Files);
    app.settings.scroll = app.settings_layout().max_scroll();
    shoot(&mut app, "preview-tab-settings-light");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 关闭「自动定位当前文件」后，打开、切换文件、从搜索切回文件树和恢复标签都不展开、不选中；
/// 工具栏的「定位当前文件」和同名命令仍然定位，文件不在打开的目录中时说明原因。打开后恢复原来的
/// 行为。
#[test]
fn the_tree_follows_the_current_file_only_when_set_to() {
    let dir = search_folder("tree-auto-reveal");
    let mut app = app_with(&dir, false);
    let root = app.editor.workspace.as_ref().unwrap().root.clone();
    // 显式项目固定根目录，单独验证自动定位和目录外文件提示。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(root.join("project.winc")));
    let (main, note) = (root.join("src/main.rs"), root.join("a.txt"));
    let src_expanded = |app: &App| {
        let ws = app.editor.workspace.as_ref().unwrap();
        ws.rows()
            .iter()
            .any(|e| e.path == root.join("src") && e.expanded)
    };
    let selected = |app: &App| {
        let ws = app.editor.workspace.as_ref().unwrap();
        ws.selected_entry().map(|e| e.path.clone())
    };
    app.settings_toggle(Setting::AutoReveal);
    assert_eq!(app.config.tree_auto_reveal, Some(false));
    app.run_tree_tool(crate::app::TreeTool::CollapseAll);

    app.open_path(&main);
    app.open_path(&note);
    app.activate_tab(0);
    app.set_sidebar_view(SidebarView::Search);
    app.set_sidebar_view(SidebarView::Files);
    app.reveal_restored();
    assert!(!src_expanded(&app));
    assert_ne!(selected(&app).as_ref(), Some(&main));

    let elsewhere = search_folder("tree-auto-reveal-elsewhere").join("a.txt");
    app.open_path(&elsewhere);
    app.run_action(crate::keymap::Action::RevealActiveInTree);
    let outside = winc_i18n::t!("workspace-file-outside-folders");
    assert_eq!(app.status.message.as_deref(), Some(outside));
    assert!(!src_expanded(&app));
    app.activate_tab(0);

    app.run_action(crate::keymap::Action::RevealActiveInTree);
    assert!(src_expanded(&app));
    assert_eq!(selected(&app).as_ref(), Some(&main));
    assert_eq!(app.focus, Focus::Tree);

    app.settings_toggle(Setting::AutoReveal);
    app.run_tree_tool(crate::app::TreeTool::CollapseAll);
    app.activate_tab(1);
    app.activate_tab(0);
    assert!(src_expanded(&app));
    assert_eq!(selected(&app).as_ref(), Some(&main));

    std::fs::remove_dir_all(&dir).unwrap();
    let _ = std::fs::remove_dir_all(elsewhere.parent().unwrap());
}

#[test]
fn untitled_tabs_show_an_empty_sidebar_without_losing_the_workspace() {
    use winit::keyboard::{Key, NamedKey};

    use crate::app::input::context_menu::{MenuCommand, MenuTarget};
    use crate::keymap::Action;

    let dir = sample_folder("untitled-empty-sidebar");
    let mut app = app_with(&dir.join("a.txt"), false);
    let file = app.editor.active().unwrap().id;
    app.run(Command::Insert("unsaved file".into()));
    let selected = row_of(&app, "short.rs");
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .select(Some(selected));
    let root = app.editor.root().unwrap().to_path_buf();
    app.new_file();
    app.run(Command::Insert("draft".into()));
    let draft = app.editor.active().unwrap().id;
    paint(&mut app);
    assert!(!app.sidebar_has_folder());
    assert_eq!(app.editor.root(), Some(root.as_path()));
    assert!(app.hits.tree_tools.is_empty() && app.hits.tree_more.is_none());
    assert!(app.tree_sticky().is_empty());
    assert_eq!(app.tree_row_at(app.layout.tree.y + 8.0), None);
    app.open_context_menu(MenuTarget::Project, (0.0, 0.0));
    let commands = menu_commands(&app);
    assert!(commands.contains(&(MenuCommand::CloseFolder, false)));
    assert!(!commands.iter().any(|(command, _)| matches!(
        command,
        MenuCommand::CloseProject
            | MenuCommand::AddFolder
            | MenuCommand::SaveProject
            | MenuCommand::SaveProjectAs
            | MenuCommand::RenameGroup
    )));
    app.overlays.context_menu = None;
    app.focus = Focus::Tree;
    for action in [
        Action::DeleteFile,
        Action::RenameFile,
        Action::CopyAsPrompt,
        Action::NewFolder,
        Action::RefreshTree,
        Action::CollapseTree,
        Action::Paste,
    ] {
        assert!(!app.run_action(action));
    }
    app.on_key_tree(&Key::Named(NamedKey::ArrowDown), false);
    assert_eq!(
        app.editor.workspace.as_ref().unwrap().selected,
        Some(selected)
    );
    assert!(app.panels.name_input.is_none());
    assert!(dir.join("short.rs").exists());
    app.activate_tab(app.editor.index_of(file).unwrap());
    paint(&mut app);
    assert!(app.sidebar_has_folder());
    assert!(!app.hits.tree_tools.is_empty());
    app.open_context_menu(MenuTarget::Project, (0.0, 0.0));
    let commands = menu_commands(&app);
    assert!(commands.contains(&(MenuCommand::CloseFolder, true)));
    assert!(commands.contains(&(MenuCommand::AddFolder, true)));
    assert!(commands.contains(&(MenuCommand::SaveProject, true)));
    app.overlays.context_menu = None;
    assert!(app.editor.document(file).unwrap().is_dirty());
    assert_eq!(
        app.editor
            .document(draft)
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        "draft"
    );
    app.activate_tab(app.editor.index_of(draft).unwrap());
    assert!(!app.sidebar_has_folder());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 文件树中「查找」打开文件树的过滤框（#878）：按名称过滤已展开的部分，留下上级目录；文件树中
/// `Esc` 关掉过滤框；文字为空时焦点一离开就关掉。
#[test]
fn find_in_the_tree_filters_it_by_name() {
    let dir = search_folder("tree-filter");
    let mut app = app_with(&dir, false);
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(dir.join("project.winc")));
    app.open_path(&dir.join("src/main.rs"));
    paint(&mut app);
    let before = app.layout.tree;
    app.focus = Focus::Tree;
    app.run_action(Action::Find);
    assert_eq!(app.focus, Focus::TreeFilter);
    paint(&mut app);
    let (tree, filter) = (app.layout.tree, app.layout.tree_filter);
    assert!(filter.w > 0.0 && filter.bottom() <= tree.y);
    app.edit_field(|f| {
        f.set_text("MAIN");
        true
    });
    let names = |app: &App| -> Vec<String> {
        let rows = app.editor.workspace.as_ref().unwrap().rows();
        rows.iter().map(|e| e.name.clone()).collect()
    };
    assert_eq!(names(&app), ["src", "main.rs"]);
    let selected = app.editor.workspace.as_ref().unwrap().selected_entry();
    assert_eq!(selected.map(|e| e.name.as_str()), Some("main.rs"));
    // 换了打开的目录：之后的第一次按下就按过滤框中的文字过滤新目录。
    let other = search_folder("tree-filter-other");
    app.open_path(&other);
    let text = app.layout.text;
    click(&mut app, (text.x + 40.0, text.y + 10.0));
    assert_eq!(app.editor.workspace.as_ref().unwrap().filter(), "main");
    app.open_path(&dir);
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(dir.join("project.winc")));
    app.open_path(&dir.join("src/main.rs"));

    // 回到文件树后 `Esc` 关掉过滤框，文件树恢复原样。
    app.focus = Focus::Tree;
    app.on_key_tree(&Key::Named(NamedKey::Escape), false);
    assert!(app.panels.tree.filter.is_none());
    assert!(names(&app).len() > 2);
    assert_eq!(app.focus, Focus::Tree);

    // 没有输入文字就点到编辑区：过滤框关掉，文件树让出的一行收回。
    app.run_action(Action::Find);
    paint(&mut app);
    let text = app.layout.text;
    click(&mut app, (text.x + 40.0, text.y + 10.0));
    assert!(app.panels.tree.filter.is_none());
    paint(&mut app);
    assert_eq!(app.layout.tree, before);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}
