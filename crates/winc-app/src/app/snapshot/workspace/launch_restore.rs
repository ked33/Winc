//! 显式打开普通文件的冷启动同样恢复旧现场，新目标保持当前标签。

use winc_config::{Session, State, Tab};
use winc_editor::goto::TargetPos;

use super::*;
use crate::cli::{Args, Diff, Target};

fn target(path: &Path) -> Target {
    Target::path(path.to_path_buf())
}

fn state_with_tabs(folder: &Path, paths: &[PathBuf]) -> State {
    let mut state = State::default();
    state.set_session(Session {
        folder: folder.to_path_buf(),
        tabs: paths.iter().cloned().map(Tab::File).collect(),
        active: Some(0),
        ..Session::default()
    });
    state.last = Some(folder.to_path_buf());
    state
}

/// 走实际启动的资格判断与合并顺序，避免仅测试原本就支持合并的恢复函数。
fn launch(args: &Args, state: State, backup: Option<&Path>) -> App {
    launch_with_config(args, state, backup, Config::default())
}

fn launch_with_config(args: &Args, state: State, backup: Option<&Path>, config: Config) -> App {
    let mut editor = Editor::default();
    let opened = crate::open_targets(&mut editor, args);
    assert!(opened.problems.is_empty(), "{:?}", opened.problems);
    let plan = crate::launch_sessions(&state, &config, args, &mut editor, &opened);
    let follow = plan.follow_parents;
    let restored = crate::app::restore_launch(
        &mut editor,
        plan.standalone.or(plan.session),
        backup,
        &config,
    );
    let mut app = App::for_test(editor, config);
    app.state = state;
    app.restore_text_places();
    app.load_at_launch(opened.jumps, None);
    app.backup.root = backup.map(Path::to_path_buf);
    app.adopt_restored(restored);
    if follow {
        app.open_file_parents_at_launch(&args.targets);
    }
    app.run_when_loaded();
    app
}

#[test]
fn disabling_following_uses_workspace_and_standalone_launch_rules() {
    let dir = sample_folder("launch-standard-session");
    let other = sample_folder("launch-standard-outside");
    let paths = [dir.join("short.rs"), dir.join("a.txt")];
    let mut state = state_with_tabs(&dir, &paths);
    let config = Config {
        follow_file_and_restore_tabs: Some(false),
        open_files_in_new_window: Some(true),
        ..Config::default()
    };
    let args = Args {
        targets: vec![target(&other.join("Cargo.toml"))],
        ..Args::default()
    };
    // 指定在新窗口中打开目录外的文件，不恢复无关的标签，也不加载父目录。
    let outside = launch_with_config(&args, state.clone(), None, config.clone());
    assert!(outside.editor.root().is_none());
    assert_eq!(outside.editor.documents.len(), 1);
    drop(outside);

    // 上游仍会恢复匹配的目录及无目录窗口，只有无目标启动才连同其他窗口一起恢复。
    let inside = Args {
        targets: vec![target(&dir.join("src/main.rs"))],
        ..Args::default()
    };
    let matched = launch_with_config(&inside, state.clone(), None, config.clone());
    assert_eq!(matched.editor.root(), Some(dir.as_path()));
    assert_eq!(matched.editor.documents.len(), 3);
    drop(matched);
    let folder = Args {
        targets: vec![target(&dir)],
        ..Args::default()
    };
    let selected = launch_with_config(&folder, state.clone(), None, config.clone());
    assert_eq!(selected.editor.root(), Some(dir.as_path()));
    assert_eq!(selected.editor.documents.len(), paths.len());
    drop(selected);
    state.standalone = Some(Session {
        tabs: vec![Tab::File(other.join("short.rs"))],
        ..Session::default()
    });
    let standalone = launch_with_config(&args, state.clone(), None, config.clone());
    assert!(standalone.editor.root().is_none());
    assert_eq!(standalone.editor.documents.len(), 2);
    drop(standalone);
    for (args, others) in [(&args, false), (&Args::default(), true)] {
        let mut editor = Editor::default();
        let opened = crate::open_targets(&mut editor, args);
        let plan = crate::launch_sessions(&state, &config, args, &mut editor, &opened);
        assert_eq!(plan.restore_others, others);
        assert!(!plan.follow_parents);
    }
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(other);
}

#[test]
fn opening_a_file_restores_clean_tabs_and_keeps_old_files_lazy() {
    let dir = sample_folder("launch-restore-clean");
    let other = sample_folder("launch-restore-clean-new");
    let paths = [dir.join("a.txt"), dir.join("short.rs")];
    let opened = other.join("Cargo.toml");
    let state = state_with_tabs(&dir, &paths);
    let args = Args {
        targets: vec![target(&opened)],
        ..Args::default()
    };
    let app = launch(&args, state, None);
    let docs = &app.editor.documents;
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[0].path.as_deref(), Some(paths[0].as_path()));
    assert_eq!(docs[1].path.as_deref(), Some(paths[1].as_path()));
    assert_eq!(docs[2].path.as_deref(), Some(opened.as_path()));
    assert_eq!(app.editor.active().unwrap().id, docs[2].id);
    assert!(docs[..2].iter().all(|doc| doc.is_pending()));
    assert!(!docs[2].is_pending());
    assert!(docs.iter().all(|doc| !doc.is_dirty()));
    assert_eq!(app.editor.root(), Some(other.as_path()));
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(other);
}

#[test]
fn opening_a_restored_file_reuses_its_tab_and_keeps_the_requested_position() {
    let dir = sample_folder("launch-restore-same-file");
    let paths = [dir.join("a.txt"), dir.join("short.rs")];
    let state = state_with_tabs(&dir, &paths);
    let args = Args {
        targets: vec![Target {
            pos: Some(TargetPos::point(2, Some(5))),
            ..target(&paths[1])
        }],
        ..Args::default()
    };
    let app = launch(&args, state, None);
    assert_eq!(app.editor.documents.len(), 2);
    let restored_paths: Vec<_> = app
        .editor
        .documents
        .iter()
        .filter_map(|doc| doc.path.as_ref())
        .collect();
    assert_eq!(restored_paths, paths.iter().collect::<Vec<_>>());
    let active = app.editor.active().unwrap();
    assert_eq!(active.path.as_deref(), Some(paths[1].as_path()));
    assert_eq!(
        active.selection,
        winc_core::Selection::point(active.text().line_col_to_pos(1, 4))
    );
    assert!(app.editor.documents[0].is_pending());
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn file_launch_after_interruption_recovers_saved_session_and_dirty_backups() {
    let dir = sample_folder("launch-restore-interrupted");
    let other = sample_folder("launch-restore-interrupted-new");
    let root = super::session::backup_root("launch-restore-interrupted");
    let state_path = dir.join("state.json");
    let edited = dir.join("a.txt");
    let on_disk = std::fs::read_to_string(&edited).unwrap();
    let mut old = app_with(&edited, false);
    old.store.state_path = Some(state_path.clone());
    old.backup.root = Some(root.clone());
    old.run(Command::Insert("未保存的修改 ".into()));
    old.new_file();
    old.run(Command::Insert("未命名草稿".into()));
    super::session::back_up_now(&mut old);
    old.save_session();
    // 不调用退出流程，直接释放旧实例，模拟已有现场和备份后进程中止。
    drop(old);

    let opened = other.join("Cargo.toml");
    let args = Args {
        targets: vec![target(&opened)],
        ..Args::default()
    };
    let next = launch(&args, State::load_from(&state_path), Some(&root));
    let docs = &next.editor.documents;
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[0].path.as_deref(), Some(edited.as_path()));
    assert!(docs[0].is_dirty());
    assert_eq!(
        docs[0].text().rope().unwrap().to_string(),
        format!("未保存的修改 {on_disk}")
    );
    assert!(docs[1].path.is_none() && docs[1].is_dirty());
    assert_eq!(docs[1].text().rope().unwrap().to_string(), "未命名草稿");
    assert_eq!(
        next.editor.active().unwrap().path.as_deref(),
        Some(opened.as_path())
    );
    assert!(next.holds_backup_lock());
    assert_eq!(next.editor.root(), Some(other.as_path()));
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), on_disk);
    drop(next);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(other);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn explicit_first_line_wins_over_previous_place_and_dirty_backup_caret() {
    for dirty in [false, true] {
        let name = if dirty {
            "launch-restore-jump-dirty"
        } else {
            "launch-restore-jump-clean"
        };
        let dir = sample_folder(name);
        let root = super::session::backup_root(name);
        let state_path = dir.join("state.json");
        let path = dir.join("a.txt");
        let mut old = app_with(&path, false);
        old.store.state_path = Some(state_path.clone());
        old.backup.root = Some(root.clone());
        if dirty {
            old.run(Command::Insert("未保存 ".into()));
        }
        let doc = old.editor.active_mut().unwrap();
        doc.selection = winc_core::Selection::point(doc.text().line_col_to_pos(1, 3));
        let expected = doc.text().rope().unwrap().to_string();
        super::session::back_up_now(&mut old);
        old.save_session();
        drop(old);
        let state = State::load_from(&state_path);
        assert_eq!(
            state
                .place_of(&path)
                .unwrap()
                .text
                .map(|(line, col, _)| (line, col)),
            Some((1, 3))
        );
        let args = Args {
            targets: vec![Target {
                pos: Some(TargetPos::point(1, Some(1))),
                ..target(&path)
            }],
            ..Args::default()
        };
        let next = launch(&args, state, Some(&root));
        assert_eq!(next.editor.documents.len(), 1);
        let doc = next.editor.active().unwrap();
        assert_eq!(doc.path.as_deref(), Some(path.as_path()));
        assert_eq!(doc.selection, winc_core::Selection::point(0));
        assert_eq!(doc.is_dirty(), dirty);
        assert_eq!(doc.text().rope().unwrap().to_string(), expected);
        drop(next);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn startup_restore_is_limited_to_normal_local_file_launches() {
    let dir = sample_folder("launch-restore-modes");
    let file = dir.join("a.txt");
    let ordinary = Args {
        targets: vec![target(&file)],
        ..Args::default()
    };
    assert!(crate::restore_previous(&ordinary));
    assert!(crate::restore_previous(&Args::default()));
    // 无目标启动保留原有恢复规则，--new-instance 只改变实例转交。
    assert!(crate::restore_previous(&Args {
        new_instance: true,
        ..Args::default()
    }));
    let diff = Diff {
        left: file.clone(),
        right: dir.join("short.rs"),
    };
    // 只有 --diff 时是独立的临时窗口，不恢复其他文档。
    assert!(!crate::restore_previous(&Args {
        diffs: vec![diff.clone()],
        ..Args::default()
    }));
    for args in [
        Args {
            wait: true,
            ..ordinary.clone()
        },
        Args {
            stdin: true,
            ..ordinary.clone()
        },
        Args {
            new_instance: true,
            ..ordinary.clone()
        },
        Args {
            diffs: vec![diff],
            ..ordinary.clone()
        },
        Args {
            targets: vec![target(&dir)],
            ..Args::default()
        },
        Args {
            targets: vec![target(&dir.join("missing/"))],
            ..Args::default()
        },
        Args {
            targets: vec![target(&dir.join("work.code-workspace"))],
            ..Args::default()
        },
        crate::cli::parse(["ssh://host/tmp/a.txt".into()]).unwrap(),
        Args {
            targets: vec![target(&file), target(&dir)],
            ..Args::default()
        },
    ] {
        assert!(!crate::restore_previous(&args), "{args:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
