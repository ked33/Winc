//! 侧栏全局搜索面板与查找条行筛选的测试：搜索与结果行、单个与全部替换、「只显示匹配的
//! 行」、结果菜单、滚动条，以及悬停与按下的目标一致。

use super::*;
use crate::keymap::{Action, Context};
use winit::keyboard::{Key, NamedKey};

#[test]
fn global_regex_replace_all_uses_the_same_groups_as_the_preview() {
    let dir = search_folder("global-regex-replace");
    let open = dir.join("open.txt");
    let closed = dir.join("closed.txt");
    std::fs::write(&open, "Hello World\n").unwrap();
    std::fs::write(&closed, "Hello World\n").unwrap();
    #[cfg(unix)]
    let ext = {
        let ext = dir.with_file_name("global-regex-replace-linked");
        let _ = std::fs::remove_dir_all(&ext);
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("linked_open.txt"), "Hello World\n").unwrap();
        std::os::unix::fs::symlink(&ext, dir.join("linked")).unwrap();
        ext
    };
    let mut app = app_with(&dir, false);
    #[cfg(unix)]
    app.open_path(&dir.join("linked/linked_open.txt"));
    app.open_path(&open);
    app.open_global_search(true);
    app.panels.global.regex = true;
    app.panels.global.query.set_text(r"(Hello)\s+(World)");
    app.panels.global.replace.set_text(r"\2 \1");
    app.run_global_search();
    finish_search(&mut app);
    let expected = if cfg!(unix) { 3 } else { 2 };
    assert_eq!(app.panels.global.engine.total(), expected);
    let preview = app.panels.global.preview().unwrap();
    assert_eq!(
        preview.apply("Hello World", 0..11).as_deref(),
        Some("World Hello")
    );

    app.ask_replace_all();
    finish_search(&mut app);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.name(), "open.txt");
    assert_eq!(doc.text().substring(0, 100), "World Hello\n");
    assert_eq!(std::fs::read_to_string(&closed).unwrap(), "World Hello\n");
    #[cfg(unix)]
    {
        // 软链目录下已打开的文件应替换内存中的标签，而非绕过打开标签直接改写磁盘。
        let linked_doc = app
            .editor
            .documents
            .iter()
            .find(|d| d.name() == "linked_open.txt")
            .unwrap();
        assert_eq!(linked_doc.text().substring(0, 100), "World Hello\n");
        assert!(linked_doc.is_dirty());
        assert_eq!(
            std::fs::read_to_string(ext.join("linked_open.txt")).unwrap(),
            "Hello World\n"
        );
        std::fs::remove_dir_all(&ext).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn global_search_finds_opens_and_replaces() {
    let dir = search_folder("global");
    let mut app = app_with(&dir, false);
    // 显式项目固定替换后的重搜范围，继续覆盖上层 Cargo.toml。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(dir.join("project.winc")));
    paint(&mut app);

    // 点击侧栏顶部的「搜索」：侧栏切换为搜索面板，焦点在查找输入框，文件树高度变为 0。
    let (search_tab, _) = app.sidebar_tabs().nth(1).unwrap();
    app.on_mouse_move(search_tab.x + 4.0, search_tab.y + 4.0);
    assert_eq!(app.pointer.hover, Hover::ViewTab(SidebarView::Search));
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.panels.sidebar.view, SidebarView::Search);
    assert_eq!(app.focus, Focus::GlobalQuery);
    assert_eq!(app.layout.tree.h, 0.0);

    // 输入后延迟一段时间才搜索（`due` 记录触发时间）；回车（这里直接调用）立即搜索。
    app.edit_field(|f| f.insert("config"));
    assert!(app.panels.global.due.is_some());
    app.run_global_search();
    finish_search(&mut app);
    let files: Vec<_> = app
        .panels
        .global
        .engine
        .results
        .iter()
        .map(|f| f.relative.as_str())
        .collect();
    assert_eq!(files, ["Cargo.toml", "src/config.rs", "src/main.rs"]);
    assert_eq!(app.panels.global.engine.total(), 8);
    assert_eq!(app.panels.global.rows().len(), 3 + 8);

    // 点击文件行收起其下的匹配，再次点击展开。
    let file_row = app.result_row_rect(0);
    app.on_mouse_move(file_row.x + 40.0, file_row.y + 10.0);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.panels.global.rows().len(), 3 + 7);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.panels.global.rows().len(), 3 + 8);

    // 依次收起 src 和 Cargo.toml，即使目录里的文件仍记为展开，也应能一次展开全部匹配。
    app.toggle_search_tree();
    let expanded = app.panels.global.rows().to_vec();
    app.fold_result_row(0, true, false);
    app.fold_result_row(1, true, false);
    app.toggle_all_results();
    assert_eq!(app.panels.global.rows(), expanded);
    app.toggle_search_tree();

    // 点击一处匹配：打开文件并选中该匹配，焦点仍在结果列表。
    let index = app
        .panels
        .global
        .rows()
        .iter()
        .position(|&r| r == ResultRow::Match(1, 1))
        .unwrap();
    let row = app.result_row_rect(index);
    app.on_mouse_move(row.x + 60.0, row.y + 10.0);
    assert_eq!(app.pointer.hover, Hover::Result(index));
    app.on_mouse_down(MouseButton::Left);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.name(), "config.rs");
    let selected = doc
        .text_range(doc.selection.from(), doc.selection.to())
        .unwrap();
    assert_eq!(selected, "config");
    assert_eq!(doc.text().line_of(doc.selection.head), 2);
    assert_eq!(app.focus, Focus::Results);

    // F4 跳到下一处匹配。
    app.next_result(false);
    let doc = app.editor.active().unwrap();
    assert_eq!(
        doc.text_range(doc.selection.from(), doc.selection.to())
            .unwrap(),
        "Config"
    );

    // 从结果中移除 `Cargo.toml`（不改动文件），再全部替换：未打开的文件直接写盘，
    // 已打开的文件在文档中修改。
    let version = app.panels.global.engine.version();
    let cargo = app.result_row_rect(0);
    paint(&mut app);
    let (_, dismiss) = row_actions(cargo, false);
    app.on_mouse_move(dismiss.x + 4.0, dismiss.y + 4.0);
    assert_eq!(app.pointer.hover, Hover::RowAction(0, RowAction::Dismiss));
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.panels.global.engine.results.len(), 2);

    // 移除文件前的确认不能用于后来的结果。
    app.panels.global.replace_open = true;
    app.panels.global.replace.set_text("settings");
    let total = app.panels.global.engine.total();
    app.replace_all_confirmed(version, "settings".into());
    assert_eq!(app.panels.global.engine.total(), total);
    assert!(
        std::fs::read_to_string(dir.join("src/main.rs"))
            .unwrap()
            .contains("config")
    );

    // 没有窗口时不弹系统确认框，直接替换。
    app.ask_replace_all();
    finish_search(&mut app);

    assert_eq!(
        std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
        "fn main() {\n    let settings = load_settings();\n    println!(\"{settings:?}\");\n}\n"
    );
    assert!(
        std::fs::read_to_string(dir.join("Cargo.toml"))
            .unwrap()
            .contains("config-demo")
    );
    // `config.rs` 已打开：替换发生在文档中，可以撤销；尚未保存，磁盘上的文件不变。
    let config = app.editor.active().unwrap();
    assert!(config.is_dirty());
    assert!(
        config
            .text()
            .substring(0, config.text().end_pos())
            .contains("load_settings")
    );
    assert!(
        std::fs::read_to_string(dir.join("src/config.rs"))
            .unwrap()
            .contains("load_config")
    );
    // 替换后重新搜索：被移除（因而未被替换）的 `Cargo.toml` 仍有匹配，其余文件已没有匹配。
    let left: Vec<_> = app
        .panels
        .global
        .engine
        .results
        .iter()
        .map(|f| f.relative.as_str())
        .collect();
    assert_eq!(left, ["Cargo.toml"]);

    // 点击「文件」回到文件树，焦点在文件树。
    let (files_tab, _) = app.sidebar_tabs().next().unwrap();
    app.on_mouse_move(files_tab.x + 4.0, files_tab.y + 4.0);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.panels.sidebar.view, SidebarView::Files);
    assert_eq!(app.focus, Focus::Tree);
    assert!(app.layout.tree.h > 0.0);

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 普通目录跟随当前结果的父目录，但保留本次搜索，直到用户再次发起查询。
#[test]
fn browsing_search_results_keeps_the_query_while_the_folder_follows() {
    let dir = search_folder("global-parent-navigation");
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("other/notes.txt"), "config in another folder\n").unwrap();
    let mut app = app_with(&dir, false);
    app.set_sidebar_view(SidebarView::Search);
    app.panels.global.query.set_text("config");
    app.run_global_search();
    finish_search(&mut app);
    assert_eq!(app.panels.global.engine.results.len(), 4);

    // 折叠未浏览的文件，核对切换目录不会丢失结果列表的交互状态。
    app.panels.global.collapsed.insert(dir.join("src/main.rs"));
    app.panels.global.rebuild_rows();
    let collapsed = app.panels.global.collapsed.clone();
    let rows = app.panels.global.rows().to_vec();
    let version = app.panels.global.engine.version();
    let query = app.panels.global.engine.query().cloned();
    let files = |app: &App| {
        app.panels
            .global
            .engine
            .results
            .iter()
            .map(|file| (file.path.clone(), file.relative.clone(), file.matches.len()))
            .collect::<Vec<_>>()
    };
    let before = files(&app);
    for (relative, keep) in [("src/config.rs", false), ("other/notes.txt", true)] {
        let path = dir.join(relative);
        let file = app
            .panels
            .global
            .engine
            .results
            .iter()
            .position(|file| file.path == path)
            .unwrap();
        let index = app
            .panels
            .global
            .rows()
            .iter()
            .position(|&row| row == ResultRow::Match(file, 0))
            .unwrap();
        app.panels.global.select_row(index);
        app.open_result(index, false, keep);
        paint(&mut app);

        assert_eq!(app.editor.root(), path.parent());
        assert_eq!(
            app.editor.active().unwrap().path.as_deref(),
            Some(path.as_path())
        );
        assert_eq!(app.focus, Focus::Results);
        assert_eq!(files(&app), before);
        assert_eq!(app.panels.global.rows(), rows.as_slice());
        assert_eq!(app.panels.global.selected_row(), Some(index));
        assert_eq!(app.panels.global.collapsed, collapsed);
        assert_eq!(app.panels.global.engine.version(), version);
        assert_eq!(app.panels.global.engine.query(), query.as_ref());
        assert_eq!(app.panels.global.query.text(), "config");
        assert!(app.panels.global.due.is_none());
        assert!(!app.panels.global.engine.is_running());
    }

    // 用户重新搜索时才改用当前目录，结果中的相对路径也相应更新。
    app.run_global_search();
    finish_search(&mut app);
    assert_eq!(
        files(&app),
        vec![(dir.join("other/notes.txt"), "notes.txt".to_owned(), 1)]
    );
    assert!(app.panels.global.selected.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 部分文件无法写入时，跨文件替换的结果以警告显示在右上角，说明未替换的文件数。
#[test]
fn replace_all_warns_in_the_corner_when_files_cannot_be_written() {
    let dir = search_folder("global-replace-readonly");
    let main = dir.join("src/main.rs");
    let set_readonly = |readonly: bool| {
        let mut permissions = std::fs::metadata(&main).unwrap().permissions();
        permissions.set_readonly(readonly);
        std::fs::set_permissions(&main, permissions).unwrap();
    };
    set_readonly(true);
    let mut app = app_with(&dir, false);
    app.set_sidebar_view(SidebarView::Search);
    app.focus = Focus::GlobalQuery;
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    app.panels.global.replace_open = true;
    app.panels.global.replace.set_text("settings");
    app.ask_replace_all();
    finish_search(&mut app);

    assert_eq!(app.notices.kind(), Some(crate::app::NoticeKind::Warning));
    assert!(
        app.notices
            .text()
            .is_some_and(|text| text.contains("未替换")),
        "{:?}",
        app.notices.text()
    );
    set_readonly(false);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sidebar_top_buttons_hover_in_both_views() {
    let dir = search_folder("top-hover");
    let mut app = app_with(&dir, false);

    for view in [SidebarView::Files, SidebarView::Search] {
        app.set_sidebar_view(view);
        paint(&mut app);

        // 侧栏开关、两个视图切换按钮和分隔条，在两种视图中都有悬停效果。
        let button = app.layout.sidebar_button;
        app.on_mouse_move(button.x + 4.0, button.y + 4.0);
        assert_eq!(app.pointer.hover, Hover::SidebarButton, "{view:?}");

        for (rect, tab) in app.sidebar_tabs().collect::<Vec<_>>() {
            app.on_mouse_move(rect.x + 4.0, rect.y + 4.0);
            assert_eq!(app.pointer.hover, Hover::ViewTab(tab), "{view:?}");
        }

        let splitter = app.layout.splitter;
        app.on_mouse_move(splitter.x + 1.0, 300.0);
        assert_eq!(app.pointer.hover, Hover::Splitter, "{view:?}");
    }

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 悬停和按下识别的是同一目标（`App::target_at`）：在窗口上按网格逐点检查，悬停在分隔条、
/// 滚动条上时按下分别进入拖动分隔条、拖动滚动条。
#[test]
fn hover_and_click_agree_on_what_is_under_the_mouse() {
    let dir = search_folder("hover-click");
    let mut app = app_with(&dir, false);
    app.open_path(&dir.join("src/main.rs"));

    for view in [SidebarView::Files, SidebarView::Search] {
        app.set_sidebar_view(view);
        paint(&mut app);
        let window = app.layout.window;
        let mut checked = 0;
        // 网格再加上分隔条那一列：分隔条只有几像素宽，网格未必落在上面。
        let splitter = app.layout.splitter.x + app.layout.splitter.w / 2.0;
        let columns = (0..60)
            .map(|gx| window.x + (gx as f32 + 0.5) * window.w / 60.0)
            .chain([splitter]);
        for x in columns {
            for gy in 0..40 {
                let y = window.y + (gy as f32 + 0.5) * window.h / 40.0;
                app.on_mouse_move(x, y);
                let hover = app.pointer.hover;
                let expected = match hover {
                    Hover::Splitter => "splitter",
                    Hover::Scrollbar(_) => "scrollbar",
                    _ => continue,
                };
                app.on_mouse_down(MouseButton::Left);
                let got = match app.pointer.drag {
                    crate::app::Drag::Splitter { .. } => "splitter",
                    crate::app::Drag::Scrollbar { .. } => "scrollbar",
                    _ => "other",
                };
                app.on_mouse_up(MouseButton::Left);
                assert_eq!(got, expected, "{view:?} ({x}, {y}) hover {hover:?}");
                checked += 1;
            }
        }
        assert!(checked > 0, "{view:?}");
    }

    std::fs::remove_dir_all(&dir).unwrap();
}

/// 在文件中查找只在焦点在编辑区时取光标处的词：焦点在文件树上按 `⇧⌘F`（在文件夹中查找）只
/// 限定范围，点击侧栏的搜索按钮只切到这一页，查询都沿用上一次的。
#[test]
fn only_the_editor_seeds_find_in_files() {
    let dir = winc_config::files::canonicalize(search_folder("global-seed")).unwrap();
    let mut app = app_with(&dir, false);
    // 显式项目固定根目录，以验证子目录过滤条件和编辑区取词。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(dir.join("project.winc")));
    app.open_path(&dir.join("src/main.rs"));
    app.config.find_in_files = Some(winc_config::SearchStyle::Sidebar);
    app.panels.global.query.set_text("earlier");

    app.focus = Focus::Tree;
    app.find_in_folder(&dir.join("src/main.rs"));
    assert_eq!(app.panels.global.query.text(), "earlier");
    assert_eq!(app.panels.global.include.text(), "./src");

    app.focus = Focus::Editor;
    app.show_global_search(false, None);
    assert_eq!(app.panels.global.query.text(), "earlier");

    // 快捷键从编辑区打开：取光标所在的词。
    app.focus = Focus::Editor;
    app.open_global_search(false);
    assert_eq!(app.panels.global.query.text(), "fn");
    finish_search(&mut app);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn global_search_replaces_one_match_and_filters() {
    let dir = search_folder("global-one");
    let mut app = app_with(&dir, false);
    app.open_global_search(true);
    assert!(app.panels.global.replace_open);
    paint(&mut app);

    // 只搜 `src` 目录，并排除 `main.rs`。
    app.panels.global.details_open = true;
    app.panels.global.include.set_text("src");
    app.panels.global.exclude.set_text("main.rs");
    app.panels.global.query.set_text("Config");
    app.panels.global.case_sensitive = true;
    app.run_global_search();
    finish_search(&mut app);
    let files: Vec<_> = app
        .panels
        .global
        .engine
        .results
        .iter()
        .map(|f| f.relative.as_str())
        .collect();
    assert_eq!(files, ["src/config.rs"]);
    assert_eq!(app.panels.global.engine.total(), 3);

    // 悬停在一处匹配上并点击「替换」：只替换该处，写回磁盘，之后重新搜索该文件。
    app.panels.global.replace.set_text("Settings");
    paint(&mut app);
    let row = app.result_row_rect(1);
    let (replace, _) = row_actions(row, true);
    let replace = replace.unwrap();
    app.on_mouse_move(replace.x + 4.0, replace.y + 4.0);
    assert_eq!(app.pointer.hover, Hover::RowAction(1, RowAction::Replace));
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(
        std::fs::read_to_string(dir.join("src/config.rs")).unwrap(),
        "pub struct Settings;\n\npub fn load_config() -> Config {\n    Config\n}\n"
    );
    assert_eq!(app.panels.global.engine.total(), 2);

    // 替换输入框中按 ↩：先选中下一处匹配（不替换），再按一次才替换该处，焦点留在替换输入框。
    app.focus = Focus::GlobalReplace;
    app.panels.global.selected = None;
    app.replace_from_field();
    assert_eq!(app.focus, Focus::GlobalReplace);
    assert!(
        app.panels
            .global
            .selected
            .as_ref()
            .is_some_and(|(_, m)| m.is_some())
    );
    assert_eq!(app.panels.global.engine.total(), 2);
    app.replace_from_field();
    assert_eq!(app.panels.global.engine.total(), 1);
    assert_eq!(app.focus, Focus::GlobalReplace);

    // 查找输入框中按 ↩ / ⇧↩：在结果之间跳转，焦点留在查找输入框；搜索条件已改变但尚未搜索时，
    // 先执行搜索。
    app.focus = Focus::GlobalQuery;
    app.step_from_field(false);
    assert_eq!(app.focus, Focus::GlobalQuery);
    app.panels.global.query.set_text("struct");
    app.step_from_field(false);
    assert_eq!(app.panels.global.engine.query().unwrap().text, "struct");

    // 正则表达式有误：统计行显示原因，不执行搜索。
    app.panels.global.regex = true;
    app.panels.global.query.set_text("(");
    app.run_global_search();
    assert!(
        app.panels
            .global
            .engine
            .error()
            .unwrap()
            .starts_with("正则表达式有误")
    );
    assert!(app.panels.global.rows().is_empty());

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn closing_the_last_tab_drops_a_pending_jump() {
    let dir = sample_folder("pending-jump");
    let mut app = app_with(&dir.join("a.txt"), false);
    // 大文件中按 ⌘G，一个时间片内没有搜到下一处：记录待跳转，搜到后再跳。
    app.bars.search.update(app.editor.active().unwrap());
    app.bars.find.pending_jump = Some((
        app.find_context().unwrap(),
        0,
        crate::app::editor::find::FindJump::Next(false),
    ));
    app.run_action(Action::CloseTab);
    assert!(app.editor.documents.is_empty());
    // 已没有标签，等待中的跳转作废；否则每帧都会视为仍在搜索，导致持续重绘。
    app.advance_search();
    assert!(app.bars.find.pending_jump.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switching_folders_keeps_the_search_view_and_searches_the_new_folder() {
    let first = search_folder("switch-keep-a");
    let second = search_folder("switch-keep-b");
    let mut app = app_with(&first, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);

    // 换目录：侧栏还在「搜索」，查的还是「config」，结果是新目录里的。
    app.switch_folder(&second);
    assert_eq!(
        app.editor.root(),
        Some(winc_config::files::canonicalize(&second).unwrap().as_path())
    );
    assert_eq!(app.panels.sidebar.view, SidebarView::Search);
    assert_eq!(app.panels.global.query.text(), "config");
    finish_search(&mut app);
    let root = winc_config::files::canonicalize(&second).unwrap();
    assert!(!app.panels.global.engine.results.is_empty());
    assert!(
        app.panels
            .global
            .engine
            .results
            .iter()
            .all(|r| r.path.starts_with(&root))
    );
    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

#[test]
#[ignore = "截图，手动运行"]
fn shoot_search_no_results() {
    for dark in [false, true] {
        let name = if dark {
            "noresult-dark"
        } else {
            "noresult-light"
        };
        let dir = search_folder(name);
        let mut app = app_with(&dir, dark);
        paint(&mut app);
        app.open_global_search(false);
        app.edit_field(|f| f.insert("1222"));
        app.run_global_search();
        finish_search(&mut app);
        assert!(app.no_search_results());
        assert_eq!(app.panel_parts().summary.h, 0.0);
        shoot(&mut app, name);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn right_clicking_a_search_result_offers_its_menu() {
    crate::app::snapshot::use_vscode_keys();
    use MenuCommand::{
        Copy, CopyAllSearchResults, CopyFileName, CopyPath, CopyRelativePath, DismissResult,
        OpenFiles, OpenSearchInEditor, ReplaceResult, RevealInTree,
    };

    let dir = search_folder("result-menu");
    let mut app = app_with(&dir, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    let root = winc_config::files::canonicalize(&dir).unwrap();
    let main = root.join("src/main.rs");
    let row_of =
        |app: &App, row: ResultRow| app.panels.global.rows().iter().position(|&r| r == row);
    let click_row = |app: &mut App, index: usize| {
        let row = app.result_row_rect(index);
        right_click(app, (row.x + 60.0, row.y + row.h / 2.0));
    };
    let commands = |app: &App| -> Vec<MenuCommand> {
        menu_commands(app).into_iter().map(|(c, _)| c).collect()
    };

    // 文件行：选中它、焦点给结果列表；打开、复制路径、在文件树中显示、从结果中移除。
    let file = row_of(&app, ResultRow::File(2)).unwrap();
    click_row(&mut app, file);
    assert_eq!(
        app.overlays.context_menu.as_ref().map(|m| m.target.clone()),
        Some(MenuTarget::SearchResult(main.clone(), None))
    );
    assert_eq!(app.panels.global.selected_row(), Some(file));
    assert_eq!(app.focus, Focus::Results);
    assert_eq!(
        commands(&app),
        [
            OpenFiles,
            CopyPath,
            CopyRelativePath,
            CopyFileName,
            RevealInTree,
            DismissResult,
            CopyAllSearchResults,
            OpenSearchInEditor
        ]
    );
    app.run_menu_command(CopyRelativePath);
    // 相对路径使用当前系统的路径分隔符。
    let relative = if cfg!(windows) {
        r"src\main.rs"
    } else {
        "src/main.rs"
    };
    assert_eq!(app.clipboard.copied.as_deref(), Some(relative));
    // 焦点在结果列表里时，命令面板的「复制路径」复制的也是选中的结果。macOS 上菜单不写 ⌥⌘C：
    // 在这里它是「区分大小写」开关；其他系统上开关是 Alt+C，菜单上仍写出 Ctrl+Alt+C。
    let in_panel = MenuCommand::CopyPath.shortcut(Context::Panel);
    assert_eq!(in_panel.is_none(), cfg!(target_os = "macos"));
    assert!(MenuCommand::CopyPath.shortcut(Context::Tree).is_some());
    app.run_action(Action::CopyPath);
    // 按路径比较：Windows 上复制的路径一律用 `\`。
    assert_eq!(
        app.clipboard.copied.as_deref().map(Path::new),
        Some(main.as_path())
    );
    // 命令面板的「复制文件名」同样作用于选中的结果。
    app.run_action(Action::CopyFileName);
    assert_eq!(app.clipboard.copied.as_deref(), Some("main.rs"));

    // 匹配行：复制的是原来的整行（预览去掉了行首空白），不带行尾。
    let found = row_of(&app, ResultRow::Match(2, 0)).unwrap();
    click_row(&mut app, found);
    assert_eq!(
        commands(&app),
        [
            OpenFiles,
            Copy,
            DismissResult,
            CopyAllSearchResults,
            OpenSearchInEditor
        ]
    );
    app.run_menu_command(Copy);
    assert_eq!(
        app.clipboard.copied.as_deref(),
        Some("    let config = load_config();")
    );

    // 打开：打开文件并选中这一处，焦点到编辑区。
    click_row(&mut app, found);
    app.run_menu_command(OpenFiles);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.path.as_deref(), Some(main.as_path()));
    assert_eq!(
        doc.text_range(doc.selection.from(), doc.selection.to()),
        Some("config".to_owned())
    );
    assert_eq!(app.focus, Focus::Editor);

    // 「从结果中移除」只修改结果列表，不修改文件，效果与行上的 ✕ 按钮相同。
    let total = app.panels.global.engine.total();
    click_row(&mut app, found);
    app.run_menu_command(DismissResult);
    assert_eq!(app.panels.global.engine.total(), total - 1);
    assert!(
        std::fs::read_to_string(&main)
            .unwrap()
            .contains("let config")
    );

    // 展开替换以后多出「替换」（匹配行）和「全部替换」（文件行，只换这个文件）。
    app.press_panel_button(PanelButton::Expand);
    app.panels.global.replace.set_text("settings");
    paint(&mut app);
    let config = root.join("src/config.rs");
    let found = row_of(&app, ResultRow::Match(1, 0)).unwrap();
    click_row(&mut app, found);
    assert_eq!(
        commands(&app),
        [
            OpenFiles,
            Copy,
            ReplaceResult(false),
            DismissResult,
            CopyAllSearchResults,
            OpenSearchInEditor
        ]
    );
    let file = row_of(&app, ResultRow::File(1)).unwrap();
    click_row(&mut app, file);
    assert_eq!(
        commands(&app),
        [
            OpenFiles,
            CopyPath,
            CopyRelativePath,
            CopyFileName,
            RevealInTree,
            ReplaceResult(true),
            DismissResult,
            CopyAllSearchResults,
            OpenSearchInEditor
        ]
    );
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    app.run_menu_command(ReplaceResult(true));
    assert!(!std::fs::read_to_string(&config).unwrap().contains("onfig"));
    assert_eq!(
        std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
        cargo
    );

    // 在文件树中显示：结果在当前 src 目录之外，切换浏览目录并选中 Cargo.toml，保留编辑状态。
    let active = app.editor.active().unwrap().id;
    let selection = app.editor.active().unwrap().selection;
    let documents: Vec<_> = app.editor.documents.iter().map(|doc| doc.id).collect();
    let src = root.join("src");
    assert_eq!(app.editor.root(), Some(src.as_path()));
    let file = row_of(&app, ResultRow::File(0)).unwrap();
    click_row(&mut app, file);
    let offered = menu_commands(&app);
    assert!(offered.contains(&(CopyRelativePath, false)));
    assert!(offered.contains(&(RevealInTree, true)));
    app.run_menu_command(RevealInTree);
    assert_eq!(app.panels.sidebar.view, SidebarView::Files);
    let ws = app.editor.workspace.as_ref().unwrap();
    assert_eq!(
        ws.selected_entry().map(|e| e.path.clone()),
        Some(root.join("Cargo.toml"))
    );
    assert_eq!(app.editor.root(), Some(root.as_path()));
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(app.editor.active().unwrap().selection, selection);
    assert_eq!(
        app.editor
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        documents
    );

    // 再次激活原文本标签时，仍然跟随它的父目录。
    app.activate_tab(app.editor.index_of(active).unwrap());
    assert_eq!(app.editor.root(), Some(src.as_path()));

    // 显式项目不会因为定位项目外的搜索结果而改变根目录。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(src.join("project.winc")));
    app.open_context_menu(
        MenuTarget::SearchResult(root.join("Cargo.toml"), None),
        (0.0, 0.0),
    );
    assert!(menu_commands(&app).contains(&(RevealInTree, false)));
    app.run_menu_command(RevealInTree);
    // 直接命令入口同样检查目录跟随限制，不能绕过菜单的禁用状态。
    app.run_search_result_command(RevealInTree, root.join("Cargo.toml"), None);
    assert_eq!(app.editor.root(), Some(src.as_path()));
    assert_eq!(app.editor.active().unwrap().id, active);
    assert_eq!(
        app.editor
            .workspace
            .as_ref()
            .unwrap()
            .selected_entry()
            .map(|entry| entry.path.clone()),
        Some(main)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "截图，手动运行"]
fn shoot_result_row_ends() {
    // 结果行右端：文件行的匹配数（一位、两位）、匹配行的行号（一到三位）；鼠标分别停在文件行、
    // 匹配行上，替换收起和展开各一张。
    for dark in [false, true] {
        let tag = if dark { "dark" } else { "light" };
        let dir = search_folder(&format!("row-ends-{tag}"));
        let long: String = (1..=130)
            .map(|n| match n {
                7 | 42 | 118 => "    let config = 1;\n".to_owned(),
                _ => format!("// {n}\n"),
            })
            .collect();
        std::fs::write(dir.join("src/long.rs"), long).unwrap();
        let many = "config\n".repeat(12);
        std::fs::write(dir.join("src/many.rs"), many).unwrap();
        let mut app = app_with(&dir, dark);
        paint(&mut app);
        app.open_global_search(false);
        app.edit_field(|f| f.insert("config"));
        app.run_global_search();
        finish_search(&mut app);
        app.panels.global.collapsed.insert(
            winc_config::files::canonicalize(&dir)
                .unwrap()
                .join("src/many.rs"),
        );
        app.panels.global.rebuild_rows();

        for replace in [false, true] {
            if app.panels.global.replace_open != replace {
                app.press_panel_button(PanelButton::Expand);
                app.panels.global.replace.set_text("settings");
            }
            app.focus = Focus::Results;
            app.panels.global.selected = None;
            paint(&mut app);
            let mode = if replace { "replace" } else { "find" };
            for (what, row) in [
                ("file", ResultRow::File(2)),
                ("match", ResultRow::Match(2, 2)),
            ] {
                let index = app
                    .panels
                    .global
                    .rows()
                    .iter()
                    .position(|&r| r == row)
                    .unwrap();
                let rect = app.result_row_rect(index);
                app.on_mouse_move(rect.x + 60.0, rect.y + rect.h / 2.0);
                shoot(&mut app, &format!("row-ends-{mode}-{what}-{tag}"));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn result_keys_jump_to_the_ends_and_page() {
    let dir = search_folder("global-paging");
    let many: String = (0..80).map(|i| format!("let config_{i} = 0;\n")).collect();
    std::fs::write(dir.join("src/many.rs"), many).unwrap();
    let mut app = app_with(&dir, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    app.focus = Focus::Results;
    let key = |app: &mut App, key: NamedKey| app.results_key(&Key::Named(key));
    let rows = app.panels.global.rows().len();
    let page = app.result_page();
    assert!(rows > 2 * page);

    // `End` 选中最后一行并滚动到可见，`Home` 回到第一行；到达两端后不绕回。
    key(&mut app, NamedKey::End);
    assert_eq!(app.panels.global.selected_row(), Some(rows - 1));
    let last = app.result_row_rect(rows - 1);
    assert!(app.panels.global.scroll > 0.0 && last.bottom() <= app.panel_parts().results.bottom());
    key(&mut app, NamedKey::PageDown);
    assert_eq!(app.panels.global.selected_row(), Some(rows - 1));
    key(&mut app, NamedKey::Home);
    assert_eq!(app.panels.global.selected_row(), Some(0));
    assert_eq!(app.panels.global.scroll, 0.0);
    key(&mut app, NamedKey::PageUp);
    assert_eq!(app.panels.global.selected_row(), Some(0));

    // 每次翻页移动的行数为可见整行数减一。
    key(&mut app, NamedKey::PageDown);
    assert_eq!(app.panels.global.selected_row(), Some(page));
    key(&mut app, NamedKey::PageDown);
    assert_eq!(app.panels.global.selected_row(), Some(2 * page));
    key(&mut app, NamedKey::PageUp);
    assert_eq!(app.panels.global.selected_row(), Some(page));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `⌘↓` 从查找框进入结果列表并打开第一处匹配；方向键逐条打开匹配，焦点留在列表，连续按键时
/// 防抖到期后才打开最后选中的一处；`⌘↑` 回到查找框。
#[test]
fn arrow_keys_browse_the_results() {
    let dir = search_folder("global-browse");
    let mut app = app_with(&dir, false);
    app.panels.sidebar.view = SidebarView::Search;
    app.relayout();
    paint(&mut app);
    app.focus = Focus::GlobalQuery;
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    let name = |app: &App| app.editor.active().map(|d| d.name().to_string());
    let selected = |app: &App| app.panels.global.rows()[app.panels.global.selected_row().unwrap()];
    let key = |app: &mut App, key: NamedKey| {
        app.results_key(&Key::Named(key));
        paint(app);
    };

    app.step_panel_focus(false);
    paint(&mut app);
    assert_eq!(app.focus, Focus::Results);
    assert_eq!(selected(&app), ResultRow::Match(0, 0));
    assert_eq!(name(&app).as_deref(), Some("Cargo.toml"));

    key(&mut app, NamedKey::ArrowDown);
    key(&mut app, NamedKey::ArrowDown);
    assert_eq!(selected(&app), ResultRow::Match(1, 0));
    assert_eq!(name(&app).as_deref(), Some("Cargo.toml"));
    app.poll_browse(Instant::now() + crate::app::workspace::global::BROWSE_DELAY);
    paint(&mut app);
    assert_eq!(name(&app).as_deref(), Some("config.rs"));
    assert_eq!(app.focus, Focus::Results);

    app.pointer.modifiers = command_modifiers();
    key(&mut app, NamedKey::ArrowUp);
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    assert_eq!(app.focus, Focus::GlobalQuery);
    app.step_panel_focus(true);
    assert_eq!(app.focus, Focus::GlobalQuery);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn replace_and_filter_rows_slide_open() {
    use crate::app::Clock;
    use crate::app::animation::TREE_ANIMATION;

    let dir = search_folder("global-rows");
    let mut app = app_with(&dir, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    let closed = app.panel_parts();
    assert_eq!(closed.replace.h, 0.0);

    // 没有窗口时不播放动画，两行直接完全展开。
    app.panels.global.replace_open = true;
    app.panels.global.details_open = true;
    paint(&mut app);
    let open = app.panel_parts();
    assert!(!app.panels.global.rows_moving());
    // 最下面的输入框获得焦点时外圈完整显示，露出范围不裁掉外圈的底边。
    app.focus = Focus::GlobalExclude;
    shoot(&mut app, "search-rows-open");
    assert_eq!(
        open.replace_band.h,
        open.replace.bottom() - closed.query.bottom()
    );

    // 展开到一半时两行各露出一部分：输入框从上一行下方滑出，下沿与露出部分的下沿对齐；
    // 结果列表位于收起与完全展开时的位置之间。
    let half = Clock::frozen(TREE_ANIMATION / 2, TREE_ANIMATION);
    app.panels.global.replace_open = false;
    app.panels.global.details_open = false;
    paint(&mut app);
    app.panels.global.replace_open = true;
    app.panels.global.details_open = true;
    app.panels.global.replace_fx.track(true, Some(half));
    app.panels.global.details_fx.track(true, Some(half));
    let parts = app.panel_parts();
    let share = app.panels.global.replace_share();
    assert!(share > 0.0 && share < 1.0);
    assert!(parts.replace_band.h > 0.0 && parts.replace_band.h < open.replace_band.h);
    assert_eq!(parts.replace.bottom(), parts.replace_band.bottom());
    assert_eq!(parts.exclude.bottom(), parts.details_band.bottom());
    assert!(parts.results.y > closed.results.y && parts.results.y < open.results.y);
    assert!(app.animating());
    shoot(&mut app, "search-rows-sliding");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn folding_a_result_file_slides_its_matches() {
    use crate::app::Clock;
    use crate::app::animation::TREE_ANIMATION;
    use crate::app::workspace::global::{ResultMotion, ResultRow};

    let dir = search_folder("global-fold");
    let mut app = app_with(&dir, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    let before = app.panels.global.rows().to_vec();
    let results = &app.panels.global.engine.results;
    let f = results.iter().position(|r| r.matches.len() > 1).unwrap();
    let count = results[f].matches.len();
    let parent = before
        .iter()
        .position(|&r| r == ResultRow::File(f))
        .unwrap();

    // 没有窗口时直接完成折叠，不播放动画。
    app.focus = Focus::Results;
    app.panels.global.select_row(parent);
    app.results_key(&Key::Named(NamedKey::ArrowLeft));
    assert_eq!(app.panels.global.rows().len(), before.len() - count);
    assert!(app.panels.global.motion.is_none());

    // 折叠到一半时，匹配行收回一部分，下一个文件行随之上移，箭头转过一部分。
    app.panels.global.motion = Some(ResultMotion {
        rows: before.clone(),
        parent,
        count,
        expanding: false,
        clock: Clock::frozen(TREE_ANIMATION / 2, TREE_ANIMATION),
    });
    let motion = app.panels.global.motion.as_ref().unwrap();
    let hidden = motion.hidden();
    assert!(hidden > 0.0 && hidden < count as f32 * TREE_ROW);
    assert!(motion.turned() > 0.0 && motion.turned() < 1.0);
    shoot(&mut app, "search-result-folding");

    // 结果行重新生成后，不再绘制旧的动画。
    app.panels.global.rebuild_rows();
    assert!(app.panels.global.motion.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleting_the_query_clears_the_results_at_once() {
    let dir = search_folder("global-clear");
    let mut app = app_with(&dir, false);
    paint(&mut app);
    app.open_global_search(false);
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    assert!(!app.panels.global.rows().is_empty());
    assert!(app.panel_parts().summary.h > 0.0);

    // 删空查找内容时，统计行与结果在同一帧清除，不等待搜索延迟结束。
    app.edit_field(|f| {
        f.select_all();
        f.delete(crate::field::Unit::Char, false)
    });
    assert!(app.panels.global.query.text().is_empty());
    assert!(app.panels.global.due.is_none());
    assert!(app.panels.global.rows().is_empty());
    assert_eq!(app.panel_parts().summary.h, 0.0);

    // 查找内容非空时，仍然等待搜索延迟结束后再搜索。
    app.edit_field(|f| f.insert("c"));
    assert!(app.panels.global.due.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_results_open_in_the_preview_tab_until_double_clicked() {
    let dir = search_folder("global-preview");
    let mut app = app_with(&dir, false);
    app.config.preview_on_click = Some(true);
    app.panels.sidebar.view = SidebarView::Search;
    app.relayout();
    paint(&mut app);
    app.focus = Focus::GlobalQuery;
    app.edit_field(|f| f.insert("config"));
    app.run_global_search();
    finish_search(&mut app);
    paint(&mut app);
    let press = |app: &mut App, row: ResultRow| {
        let index = app
            .panels
            .global
            .rows()
            .iter()
            .position(|&r| r == row)
            .unwrap();
        let rect = app.result_row_rect(index);
        app.on_mouse_move(rect.x + 60.0, rect.y + 10.0);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
        paint(app);
    };
    let name = |app: &App| app.editor.active().unwrap().name().to_string();
    let tabs = app.editor.documents.len();

    // 单击一处匹配：在预览标签中打开，焦点留在结果列表。
    press(&mut app, ResultRow::Match(1, 0));
    assert_eq!(name(&app), "config.rs");
    assert_eq!(app.preview_index(), app.editor.active);
    assert_eq!(app.focus, Focus::Results);
    let opened = app.editor.documents.len();
    assert!(opened <= tabs + 1);

    // 单击另一个文件中的匹配：复用预览标签，标签数量不变。
    press(&mut app, ResultRow::Match(2, 0));
    assert_eq!(name(&app), "main.rs");
    assert_eq!(app.editor.documents.len(), opened);
    assert_eq!(app.preview_index(), app.editor.active);

    // 双击：成为普通标签，焦点进入编辑区；此后单击其他结果新开预览标签。
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.preview_index(), None);
    assert_eq!(app.focus, Focus::Editor);
    press(&mut app, ResultRow::Match(1, 0));
    assert_eq!(app.editor.documents.len(), opened + 1);
    assert_eq!(app.preview_index(), app.editor.active);

    // 未启用预览标签时，单击在普通标签中打开。
    app.settings_toggle(Setting::PreviewOnClick);
    assert_eq!(app.preview_index(), None);
    press(&mut app, ResultRow::Match(0, 0));
    assert_eq!(app.preview_index(), None);
    assert_eq!(name(&app), "Cargo.toml");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 结果标签页中第 `line` 行第 `col` 个字符中点的窗口坐标。
fn editor_text_point(app: &App, line: usize, col: usize) -> (f32, f32) {
    let t = app.layout.text;
    let doc = app.editor.active().unwrap();
    let axis = app.metrics.text_x(t.x + TEXT_PAD - doc.scroll_x);
    let at = |c| axis.x(doc.col_to_x(line, c, app.editor.active_tab_width()));
    (
        (at(col) + at(col + 1)) / 2.0,
        t.y + ((line as f64 - doc.scroll_line) as f32 + 0.5) * app.fonts.line_height,
    )
}

/// 结果标签页中 `⌘`/`Ctrl` 单击分组标题或结果行、双击结果行均可跳回原始位置；编辑后映射失效。
#[test]
fn search_results_editor_jumps_back_and_drops_links_after_edit() {
    let dir = search_folder("global-results-editor-jump");
    let mut app = app_with(&dir, false);
    app.open_global_search(true);
    app.panels.global.query.set_text("let config");
    app.run_global_search();
    finish_search(&mut app);

    app.open_search_results_in_editor();
    let result_id = app.editor.active().unwrap().id;
    let text = app
        .editor
        .active()
        .unwrap()
        .text()
        .substring(0, app.editor.active().unwrap().text().end_pos());
    let header = text
        .lines()
        .position(|line| line == "src/main.rs:")
        .unwrap();
    let line = text
        .lines()
        .position(|line| {
            line.trim_start().starts_with(|c: char| c.is_ascii_digit())
                && line.contains("let config")
        })
        .unwrap();
    paint(&mut app);

    // 按住主修饰键单击分组标题：打开对应文件。
    app.pointer.modifiers = command_modifiers();
    let point = editor_text_point(&app, header, 2);
    click(&mut app, point);
    app.pointer.modifiers = ModifiersState::empty();
    assert_eq!(app.editor.active().unwrap().name(), "main.rs");

    // 按住主修饰键单击结果行：跳到原始行与列。
    app.activate_tab(app.editor.index_of(result_id).unwrap());
    paint(&mut app);
    app.pointer.modifiers = command_modifiers();
    let line_text = text.lines().nth(line).unwrap();
    let col = line_text.find("config").unwrap();
    let point = editor_text_point(&app, line, col);
    click(&mut app, point);
    app.pointer.modifiers = ModifiersState::empty();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.name(), "main.rs");
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (1, 8));

    let double_click = |app: &mut App, point: (f32, f32)| {
        app.pointer.last_click = None;
        click(app, point);
        if let Some(last) = &mut app.pointer.last_click {
            last.at = std::time::Instant::now();
        }
        click(app, point);
    };

    // 双击结果行：同样跳到原始行与列。
    app.activate_tab(app.editor.index_of(result_id).unwrap());
    paint(&mut app);
    let point = editor_text_point(&app, line, col);
    double_click(&mut app, point);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.name(), "main.rs");
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (1, 8));

    // 编辑结果标签页后，旧的行号映射自动失效，双击不再误跳转。
    app.activate_tab(app.editor.index_of(result_id).unwrap());
    app.run(Command::Insert("\n".into()));
    paint(&mut app);
    let shifted = editor_text_point(&app, line + 1, col);
    double_click(&mut app, shifted);
    assert_eq!(app.editor.active().unwrap().id, result_id);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn folder_replace_writes_only_the_confirmed_root() {
    let dir = sample_folder("search-separate-roots");
    let a = dir.join("one/repo");
    let b = dir.join("two/repo");
    // 同名根、同名子目录，名称里的 glob 字符也必须按字面匹配。
    let sub = "a[b],c";
    for root in [&a, &b] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
        std::fs::write(root.join(sub).join("hit"), "blue").unwrap();
        std::fs::write(root.join("other"), "blue").unwrap();
    }
    let mut app = app_with(&a, false);
    app.add_folder(&b);
    app.config.find_in_files = Some(winc_config::SearchStyle::Sidebar);
    app.panels.global.query.set_text("blue");
    app.panels.global.replace.set_text("green");
    app.find_in_folder(&a.join(sub));
    finish_search(&mut app);
    let version = app.panels.global.engine.version();
    app.find_in_folder(&b.join(sub));
    finish_search(&mut app);

    // 两次搜索的匹配数相同。结果或替换文字变了，旧确认都不能写盘。
    let target = b.join(sub).join("hit");
    app.replace_all_confirmed(version, "green".into());
    app.replace_all_confirmed(app.panels.global.engine.version(), "red".into());
    finish_search(&mut app);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "blue");
    app.ask_replace_all();
    finish_search(&mut app);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "green");
    assert_eq!(
        std::fs::read_to_string(a.join(sub).join("hit")).unwrap(),
        "blue"
    );
    assert_eq!(std::fs::read_to_string(b.join("other")).unwrap(), "blue");

    // 根目录本身也有范围；只搜打开文件、切换到对话框时仍不能混入另一个根。
    app.open_path(&a.join("other"));
    app.open_path(&b.join("other"));
    app.panels.global.open_only = true;
    app.find_in_folder(&b);
    finish_search(&mut app);
    app.open_search_dialog_from_panel();
    app.search_dialog.engine.wait();
    for engine in [&app.panels.global.engine, &app.search_dialog.engine] {
        assert_eq!(engine.total(), 1);
        assert_eq!(engine.results[0].path, b.join("other"));
    }
    app.close_search_dialog();
    // 移除根后，原绝对路径不能被当成主根内的相对 glob，也不能让对话框重新打开旧目录。
    #[cfg(unix)]
    {
        let shadow = a.join(b.strip_prefix("/").unwrap());
        std::fs::create_dir_all(&shadow).unwrap();
        std::fs::write(shadow.join("other"), "blue").unwrap();
    }
    app.remove_folder(&b);
    app.panels.global.open_only = false;
    app.run_global_search();
    finish_search(&mut app);
    assert_eq!(app.panels.global.engine.total(), 0);
    app.open_search_dialog_from_panel();
    app.search_dialog.engine.wait();
    assert_eq!(app.search_dialog.engine.total(), 0);
    app.close_search_dialog();
    app.panels.global.include.set_text("");
    app.run_global_search();
    finish_search(&mut app);
    assert!(app.panels.global.engine.total() > 0);
    std::fs::remove_dir_all(dir).unwrap();
}
