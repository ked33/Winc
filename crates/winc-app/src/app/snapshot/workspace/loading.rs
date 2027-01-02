//! 后台读取新打开文件的测试：读取期间的跳转、切换标签、关闭标签，以及磁盘上的外部修改。

use std::time::{Duration, Instant, SystemTime};

use winc_editor::LoadJob;

use super::*;

/// 按 `open_path` 的方式打开标签并发起读取，但不立即收下结果。
///
/// 返回文档 ID、读取凭证（ticket）与任务，由测试决定何时交回结果。
fn open_unloaded(app: &mut App, path: &Path) -> (DocumentId, u64, LoadJob) {
    let index = app.editor.open_tab(path);
    let job = app.editor.begin_load(index).unwrap();
    let id = job.id();
    let ticket = app.disk.loads.tickets.issue(id);
    app.disk.loads.since = Some((id, Instant::now()));
    (id, ticket, job)
}

fn deliver(app: &mut App, (id, ticket, job): (DocumentId, u64, LoadJob)) {
    app.disk
        .loads
        .results
        .0
        .send((id, ticket, job.run()))
        .unwrap();
    app.poll_loads();
}

/// 返回打开着 `path` 的标签序号。
fn tab_of(app: &App, path: &Path) -> Option<usize> {
    let path = winc_config::files::canonicalize(path).ok()?;
    app.editor
        .documents
        .iter()
        .position(|d| d.path.as_deref() == Some(path.as_path()))
}

/// 生成 `lines` 行 `line <行号>` 的样本，每行都不同，便于断言跳转到的行。
fn numbered(lines: usize) -> String {
    (0..lines).map(|i| format!("line {i}\n")).collect()
}

/// 没有目录的窗口；这些流程断言只检查应用状态，不需要离屏渲染器。
pub(super) fn unscoped_app(editor: Editor) -> App {
    let config = Config::default();
    let fonts = FontSystem::new(&font_set(&config)).unwrap();
    App::new(
        editor,
        None,
        Bench::off(),
        config,
        fonts,
        Arc::new(Themes::built_in()),
    )
}

#[test]
fn an_explicit_launch_file_loads_its_parent_without_restoring_old_tabs() {
    let dir = sample_folder("loading-parent-launch");
    let first = dir.join("src/main.rs");
    let second = dir.join("a.txt");
    let root = first.parent().unwrap().to_path_buf();
    let old_tabs = vec![winc_config::Tab::File(root.join("previous.txt"))];
    let args = crate::cli::parse([
        format!("{}:2:3", first.display()).into(),
        second.clone().into_os_string(),
    ])
    .unwrap();
    let mut editor = Editor::default();
    let opened = crate::open_targets(&mut editor, &args);
    assert!(opened.problems.is_empty());
    let ids: Vec<_> = editor.documents.iter().map(|doc| doc.id).collect();
    let mut app = unscoped_app(editor);
    app.config.terminal_enabled = Some(true);
    app.state.set_session(winc_config::Session {
        folder: root.clone(),
        tabs: old_tabs.clone(),
        active: Some(0),
        terminal: Some(winc_config::TerminalSession {
            tabs: vec![root.clone()],
            open: true,
            ..Default::default()
        }),
        run: Some("old selection".into()),
        ..Default::default()
    });

    app.load_at_launch(opened.jumps, None);
    app.open_file_parents_at_launch(&args.targets);
    assert!(app.editor.workspace.is_none());
    // 模拟建窗口时的恢复顺序：显式打开的文件不带回父目录旧终端与运行配置选择。
    app.load_run_configs_for_window();
    app.restore_terminal_for_window();
    assert!(!app.terminal.primary.open && app.terminal.want.is_empty());
    app.run_when_loaded();
    assert_eq!(app.editor.root(), Some(root.as_path()));
    assert_eq!(
        app.editor
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(app.editor.active, Some(0));
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (1, 2));
    assert_eq!(app.state.session_for(&root).unwrap().tabs, old_tabs);
    assert!(!app.restoring_tabs());
    assert!(!app.terminal.primary.open && app.terminal.want.is_empty());
    assert!(app.run.selected.is_none());
    let ws = app.editor.workspace.as_ref().unwrap();
    assert_eq!(ws.selected_entry().unwrap().path, first);

    // 打开另一个目录的文本标签时跟随其父目录，保留全部标签和顺序。
    app.open_from_outside(&second);
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert_eq!(
        app.editor
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(app.editor.active, Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_a_file_from_outside_preserves_existing_untitled_edits() {
    let dir = sample_folder("loading-parent-outside");
    std::fs::create_dir_all(dir.join(".winc")).unwrap();
    std::fs::write(
        dir.join(".winc/run.json"),
        r#"{"configurations":[{"name":"check","command":"cargo check"}]}"#,
    )
    .unwrap();
    let mut app = unscoped_app(Editor::default());
    app.config.terminal_enabled = Some(true);
    let index = app.editor.new_untitled();
    let id = app.editor.documents[index].id;
    app.run(Command::Insert("unsaved note".into()));
    app.open_from_outside(&dir.join("a.txt"));

    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert_eq!(app.editor.documents.len(), 2);
    assert_eq!(app.editor.documents[0].id, id);
    assert!(app.editor.documents[0].is_dirty());
    assert_eq!(app.editor.active, Some(1));
    assert_eq!(app.focus, Focus::Editor);
    assert!(app.panels.sidebar.visible);
    assert!(!app.restoring_tabs());
    assert_eq!(app.run.list.len(), 1);
    assert_eq!(app.run.list[0].config.name, "check");
    assert!(app.run.selected.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_text_target_after_a_binary_target_can_load_its_parent_when_selected() {
    let dir = sample_folder("loading-parent-mixed-launch");
    let args = crate::cli::parse([
        dir.join("data.bin").into_os_string(),
        dir.join("src/main.rs").into_os_string(),
    ])
    .unwrap();
    let mut editor = Editor::default();
    let opened = crate::open_targets(&mut editor, &args);
    assert!(opened.problems.is_empty());
    let mut app = unscoped_app(editor);
    app.open_file_parents_at_launch(&args.targets);
    app.run_when_loaded();
    assert!(app.editor.workspace.is_none());

    app.activate_tab(1);
    app.run_when_loaded();
    assert_eq!(app.editor.root(), Some(dir.join("src").as_path()));
    assert_eq!(app.editor.active, Some(1));
    assert_eq!(app.editor.documents.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pending_file_loads_its_parent_when_its_tab_becomes_active_again() {
    let dir = sample_folder("loading-parent-pending");
    let mut app = unscoped_app(Editor::default());
    let load = open_unloaded(&mut app, &dir.join("a.txt"));
    let id = load.0;
    app.open_active_file_parent();
    assert!(app.editor.workspace.is_none());

    app.editor.new_untitled();
    deliver(&mut app, load);
    assert!(app.editor.workspace.is_none());
    let index = app.editor.index_of(id).unwrap();
    app.activate_tab(index);
    app.run_when_loaded();
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert_eq!(app.editor.active().unwrap().id, id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loading_a_file_parent_preserves_saved_sidebar_visibility() {
    let dir = sample_folder("loading-parent-sidebar");
    for (global, hidden, visible) in [
        (None, None, true),
        (Some(false), None, false),
        (Some(true), Some(true), false),
        (Some(false), Some(false), true),
    ] {
        let mut app = unscoped_app(Editor::default());
        app.state.sidebar_visible = global;
        if let Some(hidden) = hidden {
            app.state.set_session(winc_config::Session {
                folder: dir.clone(),
                sidebar_hidden: hidden,
                ..Default::default()
            });
        }
        app.open_path(&dir.join("a.txt"));
        assert_eq!(app.panels.sidebar.visible, visible);
        app.restore_sidebar_for_window();
        assert_eq!(app.panels.sidebar.visible, visible);
        assert_eq!(app.state.sidebar_visible, global);
        assert_eq!(app.current_session().unwrap().sidebar_hidden, !visible);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 标签激活只切换浏览目录，跨目录来回不会丢未保存内容；同目录不重建文件树或写现场。
#[test]
fn text_tab_activation_follows_parent_and_keeps_documents() {
    let dir = sample_folder("loading-parent-tabs");
    let first = dir.join("a.txt");
    let second = dir.join("src/main.rs");
    let mut app = unscoped_app(Editor::default());
    app.open_path(&first);
    let first_id = app.editor.active().unwrap().id;
    app.run(Command::Insert("unsaved change".into()));
    let changed = app.editor.active().unwrap().text().end_pos();
    app.open_path(&second);
    let second_id = app.editor.active().unwrap().id;
    assert_eq!(app.editor.root(), second.parent());
    let ids: Vec<_> = app.editor.documents.iter().map(|doc| doc.id).collect();

    app.activate_tab(app.editor.index_of(first_id).unwrap());
    assert_eq!(app.editor.root(), first.parent());
    assert_eq!(
        app.editor.document(first_id).unwrap().text().end_pos(),
        changed
    );
    assert!(app.editor.document(first_id).unwrap().is_dirty());
    assert_eq!(
        app.editor
            .documents
            .iter()
            .map(|doc| doc.id)
            .collect::<Vec<_>>(),
        ids
    );
    // 文件树别名只保存在当前 Workspace 中，同目录激活不能重建它；现场标记也不能变化。
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_alias(Some("same workspace"));
    let recent = app.state.last.clone();
    app.run.selected = Some((dir.clone(), "same run selection".into()));
    app.open_path(&dir.join("short.rs"));
    assert_eq!(
        app.editor.workspace.as_ref().unwrap().alias(),
        Some("same workspace")
    );
    assert_eq!(
        app.run.selected.as_ref().map(|(_, name)| name.as_str()),
        Some("same run selection")
    );
    assert_eq!(app.state.last, recent);

    app.activate_tab(app.editor.index_of(second_id).unwrap());
    assert_eq!(app.editor.root(), second.parent());
    app.cycle_tab(true);
    assert_eq!(app.editor.root(), first.parent());
    app.focus_tab_number(app.editor.index_of(second_id).unwrap());
    assert_eq!(app.editor.root(), second.parent());
    app.switch_tab(true);
    app.accept_tab_switch();
    assert_eq!(app.editor.root(), first.parent());

    app.activate_tab(app.editor.index_of(second_id).unwrap());
    app.remove_tabs(&[second_id]);
    assert_eq!(app.editor.root(), first.parent());
    assert!(app.editor.document(first_id).unwrap().is_dirty());
    assert!(app.history.closed.iter().any(|(path, _)| path == &second));
    app.reopen_closed();
    assert_eq!(app.editor.root(), second.parent());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_file_following_during_load_keeps_the_root_and_explicit_actions() {
    let dir = sample_folder("loading-parent-disabled");
    let mut app = unscoped_app(Editor::default());
    app.open_path(&dir.join("a.txt"));
    let first = app.editor.active().unwrap().id;
    let second = dir.join("src/main.rs");
    let load = open_unloaded(&mut app, &second);
    app.open_active_file_parent();
    app.when_loaded(|app| app.select(1, 1));
    let mut config = app.config.clone();
    config.follow_file_and_restore_tabs = Some(false);
    app.adopt_config(config);
    deliver(&mut app, load);
    app.run_when_loaded();
    assert_eq!(app.editor.active().unwrap().selection.head, 1);
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    app.activate_tab(app.editor.index_of(first).unwrap());
    app.open_path(&second);
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert!(app.can_browse_local_folder(second.parent().unwrap()));
    app.new_file();
    assert!(app.sidebar_has_folder());
    app.activate_tab(app.editor.index_of(first).unwrap());
    app.activate_tab(tab_of(&app, &second).unwrap());
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    app.settings_reset(Setting::FollowFileAndRestoreTabs);
    assert_eq!(app.editor.root(), second.parent());
    let _ = std::fs::remove_dir_all(dir);
}

/// 未读好时重复激活仅登记一次；后台读完的非当前标签不能抢走当前目录。
#[test]
fn a_pending_tab_follows_its_parent_once_when_selected() {
    let dir = sample_folder("loading-parent-deferred-switch");
    let first = dir.join("a.txt");
    let second = dir.join("src/main.rs");
    let mut app = unscoped_app(Editor::default());
    app.open_path(&first);
    let first_id = app.editor.active().unwrap().id;
    let load = open_unloaded(&mut app, &second);
    let second_id = load.0;
    for _ in 0..3 {
        app.open_active_file_parent();
    }
    assert_eq!(
        app.disk
            .loads
            .then
            .iter()
            .filter(|(id, _)| *id == second_id)
            .count(),
        1
    );
    app.activate_tab(app.editor.index_of(first_id).unwrap());
    deliver(&mut app, load);
    assert_eq!(app.editor.root(), first.parent());
    app.activate_tab(app.editor.index_of(second_id).unwrap());
    app.run_when_loaded();
    assert_eq!(app.editor.root(), second.parent());
    assert!(!app.disk.loads.then.iter().any(|(id, _)| *id == second_id));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 自动跟随保留显式项目与多目录工作区；普通目录的旧异步现场不能在切回后恢复旧标签。
#[test]
fn following_file_parents_preserves_projects_and_cancels_old_restore() {
    let dir = sample_folder("loading-parent-project");
    let first = dir.join("a.txt");
    let second = dir.join("src/main.rs");
    let mut app = unscoped_app(Editor::default());
    app.open_path(&first);
    let first_id = app.editor.active().unwrap().id;
    let project = dir.join("project.winc");
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .set_project(Some(project.clone()));
    app.open_path(&second);
    assert_eq!(app.editor.root(), Some(dir.as_path()));
    assert_eq!(
        app.editor.workspace.as_ref().unwrap().project(),
        Some(project.as_path())
    );
    app.editor.workspace.as_mut().unwrap().set_project(None);
    app.disk.restoring = Some(dir.clone());
    app.open_active_file_parent();
    assert_eq!(app.editor.root(), second.parent());
    assert!(!app.restoring_tabs());
    app.activate_tab(app.editor.index_of(first_id).unwrap());
    assert_eq!(app.editor.root(), first.parent());
    assert!(!app.restoring_tabs());
    let extra = sample_folder("loading-parent-project-extra");
    app.editor
        .workspace
        .as_mut()
        .unwrap()
        .add_folder(&extra)
        .unwrap();
    app.activate_tab(tab_of(&app, &second).unwrap());
    assert_eq!(app.editor.root(), first.parent());
    assert_eq!(
        app.editor.workspace.as_ref().unwrap().extra_folders(),
        std::slice::from_ref(&extra)
    );
    let _ = std::fs::remove_dir_all(&extra);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unsupported_new_and_temporary_files_do_not_load_a_parent() {
    let dir = sample_folder("loading-parent-special");
    let mut app = unscoped_app(Editor::default());
    for path in [dir.join("data.bin"), dir.join("missing.txt")] {
        app.open_path(&path);
        assert!(app.editor.workspace.is_none());
    }
    app.open_path_or_new(&dir.join("new.txt"), None);
    assert!(app.editor.active().unwrap().is_new_file());
    assert!(app.editor.workspace.is_none());

    app.editor.show_output("output", "text");
    app.open_active_file_parent();
    assert!(app.editor.workspace.is_none());
    for args in [
        crate::cli::Args {
            wait: true,
            ..Default::default()
        },
        crate::cli::Args {
            stdin: true,
            ..Default::default()
        },
    ] {
        let mut app = unscoped_app(Editor::default());
        // 模拟 start_one_off 保存的启动模式；标准输入不在测试中读取真实进程 stdin。
        app.one_off.enabled = args.one_off();
        app.open_from_outside(&dir.join("a.txt"));
        assert!(app.editor.workspace.is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_line_positions_reveal_the_target_after_layout() {
    let dir = sample_folder("loading-launch-viewport-jump");
    let path = dir.join("long.txt");
    std::fs::write(&path, numbered(300)).unwrap();
    let path = winc_config::files::canonicalize(&path).unwrap();
    for line in [1, 221] {
        let target = format!("{}:{line}:1", path.display());
        let args = crate::cli::parse([target.into()]).unwrap();
        let mut editor = Editor::default();
        let opened = crate::open_targets(&mut editor, &args);
        let mut app = blank_app(false);
        app.editor = editor;
        app.state
            .set_place(&path, |place| place.text = Some((2, 1, 120)));
        app.restore_text_places();
        app.load_at_launch(opened.jumps, None);
        app.prepare_frame();
        paint(&mut app);
        let doc = app.editor.active().unwrap();
        assert_eq!(
            doc.text().pos_to_line_col(doc.selection.head),
            (line - 1, 0)
        );
        assert!(doc.scroll_line <= (line - 1) as f64);
        assert!(doc.scroll_line + app.visible_lines() as f64 > (line - 1) as f64);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn jumps_wait_until_the_file_is_read() {
    let dir = sample_folder("loading-jump");
    let path = dir.join("long.txt");
    std::fs::write(&path, numbered(100)).unwrap();
    let mut app = app_with(&dir, false);

    let load = open_unloaded(&mut app, &path);
    let id = load.0;
    // 还在读：标签是空的，不显示「只读」，跳转先记下。
    assert!(app.editor.active().unwrap().is_pending());
    // 首帧没有旧画面可保留；已经提交画面后才允许短暂保留上一帧。
    assert_eq!(app.frame.presented, 0);
    let started = app.disk.loads.since.unwrap().1;
    assert!(app.holding_frame(started).is_none());
    app.redraw();
    assert_eq!(app.frame.presented, 1);
    assert!(app.holding_frame(started).is_some());
    app.jump_to(42, 2, 0);
    assert_eq!(app.disk.loads.then.len(), 1);

    deliver(&mut app, load);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.id, id);
    assert!(!doc.is_pending());
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (42, 2));
    assert!(app.disk.loads.then.is_empty());
    assert!(app.holding_frame(Instant::now()).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_jump_waits_for_its_tab_and_is_dropped_when_the_tab_closes() {
    let dir = sample_folder("loading-switch");
    let (first, second) = (dir.join("first.txt"), dir.join("second.txt"));
    std::fs::write(&first, numbered(50)).unwrap();
    std::fs::write(&second, numbered(50)).unwrap();
    let mut app = app_with(&first, false);
    let other = app.editor.active.unwrap();
    app.track_navigation();

    // 切换标签后读完：内容换上，当前标签不受影响；跳转留到再次切到该标签时执行
    // （例如 `winc a.rs:10 b.rs:20` 中 `a.rs` 的跳转）。
    let load = open_unloaded(&mut app, &second);
    app.jump_to(30, 0, 0);
    app.track_navigation();
    app.activate_tab(other);
    deliver(&mut app, load);
    let index = tab_of(&app, &second).unwrap();
    assert!(!app.editor.documents[index].is_pending());
    assert_eq!(app.editor.documents[index].selection.head, 0);
    assert_eq!(app.editor.active, Some(other));
    assert_eq!(app.editor.active().unwrap().selection.head, 0);
    assert_eq!(app.disk.loads.then.len(), 1);
    app.activate_tab(index);
    // 已读完但待执行跳转尚未运行时，不把文件开头记入后退历史。
    app.track_navigation();
    // 绘制下一帧之前又有跳转：记录的跳转先执行，以后一次为准。
    app.jump_to(40, 0, 0);
    app.run_when_loaded();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.text().pos_to_line_col(doc.selection.head), (40, 0));
    assert!(app.disk.loads.then.is_empty());

    // 读取期间的空白标签不占历史项，后退一步就回到原文件。
    app.track_navigation();
    app.navigate(false);
    assert_eq!(app.editor.active, Some(other));
    app.navigate(true);
    assert_eq!(app.editor.active, Some(index));

    // 关掉以后读好：什么也不做。
    app.close_tab(index);
    let third = dir.join("third.txt");
    std::fs::write(&third, numbered(50)).unwrap();
    let load = open_unloaded(&mut app, &third);
    app.jump_to(30, 0, 0);
    let index = app.editor.active.unwrap();
    app.close_tab(index);
    deliver(&mut app, load);
    assert!(tab_of(&app, &third).is_none());
    assert!(app.disk.loads.then.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

/// 读取期间排除第一处匹配后，下一处复用了原序号，旧跳转不能再选中已排除的文字。
#[test]
fn removing_a_search_hit_cancels_its_pending_jump() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hits.txt");
    std::fs::write(&path, "hit hit").unwrap();
    let mut app = app_with(dir.path(), false);
    app.show_global_search(false, None);
    app.panels.global.query.set_text("hit");
    app.run_global_search();
    finish_search(&mut app);

    let load = open_unloaded(&mut app, &path);
    app.click_result(1, false);
    app.dismiss_row(1);
    deliver(&mut app, load);
    assert_eq!(app.editor.active().unwrap().selection, Selection::point(0));
    assert!(app.result_match().is_none());

    app.click_result(1, false);
    assert_eq!(app.result_match(), Some(Selection::new(4, 7)));
}

#[test]
fn changes_on_disk_while_reading_are_picked_up() {
    let dir = sample_folder("loading-changed");
    let dir = winc_config::files::canonicalize(&dir).unwrap();
    let path = dir.join("file.txt");
    std::fs::write(&path, "before\n").unwrap();
    let mut app = app_with(&dir, false);

    // 读到的是旧内容，交回之前文件又被改了：换上以后再对一次磁盘，换成新的。
    let (id, ticket, job) = open_unloaded(&mut app, &path);
    let read = job.run();
    std::fs::write(&path, "after, and longer\n").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(1))
        .unwrap();
    app.disk.loads.results.0.send((id, ticket, read)).unwrap();
    app.poll_loads();
    let text = app
        .editor
        .active()
        .unwrap()
        .text()
        .rope()
        .unwrap()
        .to_string();
    assert_eq!(text, "after, and longer\n");

    let _ = std::fs::remove_dir_all(&dir);
}
