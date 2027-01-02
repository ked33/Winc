//! [`State`] 的测试：多进程读改写、容错读入、徽章颜色、现场与工具选择的记录。

use super::*;

#[test]
fn missing_recents_reopened_or_pinned_during_the_check_are_kept() {
    let mut state = State::default();
    let (dir, file) = (PathBuf::from("project"), PathBuf::from("notes.txt"));
    state.remember(&dir);
    state.remember_file(&file, 1);
    let folders = BTreeMap::from([(dir.clone(), None)]);
    let files = BTreeMap::from([(file.clone(), Some(1))]);

    state.set_recent_pinned(&dir, true);
    state.remember_file(&file, 2);
    state.remove_missing_recents(&folders, &files);
    assert!(state.recent_pinned(&dir));
    assert_eq!(state.recent_files, [file]);
}

#[test]
fn several_windows_keep_each_others_changes() {
    let dir = std::env::temp_dir().join(format!("winc-state-merge-{}", std::process::id()));
    let path = dir.join("state.json");
    let (x, y) = (Path::new("/p/x"), Path::new("/p/y"));

    // 模拟两个进程先后读改写同一个文件：第一个记下 X 的现场与书签，第二个打开 Y。
    let (_, ok) = State::update(&path, &State::default(), |s| s.remember(x));
    ok.unwrap();
    let (_, ok) = State::update(&path, &State::default(), |s| {
        s.set_session(Session {
            folder: x.to_path_buf(),
            bookmarks: vec![(x.join("a.rs"), vec![3])],
            ..Session::default()
        });
    });
    ok.unwrap();
    let (_, ok) = State::update(&path, &State::default(), |s| {
        s.remember(y);
        s.last = Some(y.to_path_buf());
    });
    ok.unwrap();

    // 每次写入前重新读取，因此两次修改都保留在文件中。
    let state = State::load_from(&path);
    assert_eq!(state.recent, [y, x]);
    assert_eq!(state.session_for(x).unwrap().bookmarks.len(), 1);
    assert_eq!(state.last.as_deref(), Some(y));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 状态文件读不出来时不写回空状态；内容损坏时留一份副本，在内存中的状态上重建。
#[test]
fn an_unreadable_or_damaged_file_is_not_overwritten_with_an_empty_state() {
    let dir = std::env::temp_dir().join(format!("winc-state-damaged-{}", std::process::id()));
    let path = dir.join("state.json");
    let (x, y) = (Path::new("/p/x"), Path::new("/p/y"));
    let mut current = State::default();
    current.remember(x);

    // 路径上是一个目录：读取失败（不是「不存在」），不写回，返回在内存状态上修改的结果。
    std::fs::create_dir_all(&path).unwrap();
    assert!(State::read(&path).is_err());
    let (state, result) = State::update(&path, &current, |s| s.remember(y));
    assert!(result.is_err());
    assert_eq!(state.recent, [y, x]);
    assert!(path.is_dir());
    std::fs::remove_dir(&path).unwrap();

    // 没有文件、空文件：从空状态开始。
    assert_eq!(State::read(&path).unwrap(), None);
    std::fs::write(&path, "\n").unwrap();
    assert_eq!(State::read(&path).unwrap(), None);

    // 内容损坏：原文件留作副本，写入的是内存中的状态加上这次修改。
    std::fs::write(&path, "{\"recent\": [\"/p/old\"").unwrap();
    let invalid = State::read(&path).unwrap_err();
    assert_eq!(invalid.kind(), std::io::ErrorKind::InvalidData);
    let (state, result) = State::update(&path, &current, |s| s.remember(y));
    result.unwrap();
    assert_eq!(state.recent, [y, x]);
    assert_eq!(State::read(&path).unwrap().unwrap().recent, [y, x]);
    let kept = std::fs::read_to_string(path.with_extension("damaged")).unwrap();
    assert!(kept.contains("/p/old"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn sample() -> State {
    let mut state = State {
        lsp: LspState {
            approved: vec!["[\"file:///a/%E9%A1%B9%E7%9B%AE\",\"file:///bin/ls\"]".to_owned()],
            ignored: vec![PathBuf::from("/a/项目")],
            ..LspState::default()
        },
        recent: vec![PathBuf::from("/a/项目"), PathBuf::from("/b")],
        recent_details: Default::default(),
        recent_files: vec![
            PathBuf::from("/a/项目/main.rs"),
            PathBuf::from("/c/笔记.md"),
        ],
        places: vec![(
            PathBuf::from("/a/项目/手册.pdf"),
            FilePlace {
                text: Some((40, 2, 31)),
                view: Some((12, 0.375)),
            },
        )],
        sessions: vec![
            Session {
                folder: PathBuf::from("/a/项目"),
                pinned: vec![],
                outline_open: true,
                tabs: vec![
                    Tab::File(PathBuf::from("/a/项目/main.rs")),
                    Tab::Untitled("untitled-1f".into()),
                    Tab::File(PathBuf::from("/a/项目/lib.rs")),
                ],
                active: Some(2),
                bookmarks: vec![(PathBuf::from("/a/项目/main.rs"), vec![0, 41])],
                breakpoints: vec![],
                outline: vec![(
                    PathBuf::from("/a/项目/README.md"),
                    vec!["安装".into(), "用法\u{1f}配置".into()],
                )],
                folds: vec![(PathBuf::from("/a/项目/README.md"), vec![(0, 12), (3, 7)])],
                terminal: Some(TerminalSession {
                    tabs: vec![PathBuf::from("/a/项目"), PathBuf::from("/a/项目/src")],
                    names: vec![String::new(), "服务".into()],
                    shells: vec![String::new(), "/bin/bash".into()],
                    outputs: vec!["19a2f-3c-0".into(), String::new()],
                    kept: vec![String::new(), "19a2f-3c-1".into()],
                    active: 1,
                    open: true,
                    maximized: true,
                    other_open: true,
                    other_maximized: false,
                    right: Some(true),
                    groups: vec![
                        TerminalGroup {
                            other_dock: false,
                            tabs: 1,
                            share: 1.0,
                            editor: None,
                        },
                        TerminalGroup {
                            other_dock: true,
                            tabs: 1,
                            share: 0.5,
                            editor: None,
                        },
                    ],
                }),
                run: Some("后端".into()),
                run_folder: Some(PathBuf::from("/tmp/extra")),
                python: Some(PathBuf::from("/项目/.venv/bin/python")),
                folders: vec![PathBuf::from("/tmp/extra"), PathBuf::from("/tmp/另一个")],
                name: Some("后端组".into()),
                project: Some(PathBuf::from("/a/team.winc-project")),
                readonly: vec![PathBuf::from("/a/项目/main.rs")],
                languages: vec![
                    (PathBuf::from("/a/项目/lib.rs"), "text".into()),
                    (PathBuf::from("/a/项目/main.rs"), "markdown".into()),
                ],
                encodings: vec![(PathBuf::from("/a/项目/旧.txt"), "GBK".into())],
                readonly_all: true,
                sidebar_hidden: true,
                window: Some(WindowFrame {
                    position: Some((0.0, 25.0)),
                    width: 1440.0,
                    height: 875.0,
                    fullscreen: true,
                    scale: 2.0,
                    maximized: true,
                }),
                panes: Some(SessionPanes {
                    tree: PaneNode::Split {
                        column: false,
                        share: 0.25,
                        first: Box::new(PaneNode::Pane(0)),
                        second: Box::new(PaneNode::Pane(1)),
                    },
                    panes: vec![
                        SessionPane {
                            tabs: vec![0],
                            active: Some(0),
                        },
                        SessionPane {
                            tabs: vec![1, 0],
                            active: None,
                        },
                    ],
                    focused: 1,
                    expanded: true,
                }),
                repositories: SessionRepositories::default(),
                aux: Some(AuxSession {
                    tabs: vec![(AuxKind::Search, false), (AuxKind::Bookmarks, true)],
                    search: Some(AuxSearch {
                        query: "fn main".to_owned(),
                        mask: "*.rs".to_owned(),
                        mask_on: true,
                        in_dir: true,
                        dir: Some(PathBuf::from("/a/项目/src")),
                        regex: true,
                        ..AuxSearch::default()
                    }),
                    bookmarks: Some(PathBuf::from("/a/项目/main.rs")),
                    bottom: AuxPanel {
                        open: true,
                        maximized: true,
                        shown: Some(AuxKind::Search),
                    },
                    right: AuxPanel {
                        open: false,
                        maximized: false,
                        shown: Some(AuxKind::Outline),
                    },
                }),
                ..Session::default()
            },
            Session {
                folder: PathBuf::from("/b"),
                pinned: vec![],
                outline_open: false,
                tabs: vec![Tab::File(PathBuf::from("/b/x"))],
                active: None,
                bookmarks: Vec::new(),
                breakpoints: Vec::new(),
                outline: Vec::new(),
                folds: Vec::new(),
                terminal: None,
                run: None,
                run_folder: None,
                python: None,
                folders: Vec::new(),
                name: None,
                project: None,
                readonly: Vec::new(),
                languages: Vec::new(),
                encodings: Vec::new(),
                readonly_all: false,
                sidebar_hidden: false,
                window: None,
                panes: None,
                repositories: SessionRepositories {
                    added: vec![PathBuf::from("/a/项目/vendor/lib")],
                    removed: vec![PathBuf::from("/a/项目/old")],
                },
                aux: None,
                ..Session::default()
            },
        ],
        last: Some(PathBuf::from("/a/项目")),
        standalone: Some(Session {
            tabs: vec![Tab::File(PathBuf::from("/c/笔记.md"))],
            active: Some(0),
            ..Session::default()
        }),
        others: vec![PathBuf::from("/b")],
        commit_tree: true,
        commit_sort: "status".into(),
        commit_all_repositories: Some(true),
        log_branches: Some(false),
        log_details: Some(false),
        log_files_tree: Some(false),
        diff_files_tree: Some(true),
        search_tree: true,
        log_columns: Some(vec!["date".into(), "hash".into()]),
        commit_messages: vec!["修复登录\n\n说明".into(), "first".into()],
        commit_check_todo: true,
        commit_reformat: true,
        commit_fix: true,
        sign_off_repos: vec![PathBuf::from("/a/项目")],
        pdf_thumbnails_hidden: true,
        markdown_toc_pinned: true,
        recent_languages: vec!["markdown".to_owned(), "json".to_owned()],
        vim_marks: vec![('A', PathBuf::from("/a/项目/x.rs"), 12, 3)],
        vim_commands: vec!["%s/a/b/g".into(), "w".into()],
        vim_searches: vec!["\\<词\\>".into()],
        vim_keys_noticed: true,
        stay_outside_applications: true,
        panel_width: Some(360.0),
        sidebar_visible: Some(false),
        outline_open: true,
        panel_sizes: PanelSizes {
            outline: 288.,
            terminal_height: 320.,
            terminal_width: 380.,
            terminal_list: 240.,
            ..PanelSizes::default()
        },
        preview_modes: [
            ("markdown".into(), "preview".into()),
            ("svg".into(), "split".into()),
        ]
        .into(),
        version: Some("0.1.626".into()),
        setup_pending: true,
        window: Some(WindowFrame {
            position: Some((-1280.0, 40.0)),
            width: 900.5,
            height: 600.0,
            scale: 2.0,
            maximized: true,
            fullscreen: false,
        }),
        badges: Vec::new(),
        tool_choices: vec![(PathBuf::from("/a/项目"), true)],
        approved_commands: vec![(PathBuf::from("/a/项目/.winc"), "rustfmt \"$FILE\"".into())],
        trusted_repos: vec![(PathBuf::from("/a/项目"), u64::MAX - 1)],
        remote_keys: Vec::new(),
        ..State::default()
    };
    state.set_remote_key("me@devbox:2200", "~/.ssh/工作 key");
    state.set_remote_key("build", "/keys/build");
    state.assign_badges();
    state
}

#[test]
fn a_key_file_is_kept_per_remote_host_until_cleared() {
    let mut state = sample();
    assert_eq!(state.remote_key("build"), Some("/keys/build"));
    assert_eq!(state.remote_key("me@devbox"), None);
    state.set_remote_key("build", "/keys/other");
    assert_eq!(state.remote_key("build"), Some("/keys/other"));
    state.set_remote_key("build", "");
    assert_eq!(state.remote_key("build"), None);
    assert_eq!(state.remote_key("me@devbox:2200"), Some("~/.ssh/工作 key"));
}

#[test]
fn round_trips_through_json() {
    let state = sample();
    assert_eq!(State::parse(&state.to_json()), state);
    assert_eq!(State::parse(&State::default().to_json()), State::default());
}

/// 布局沿用旧版本默认值；无效尺寸不能进入排版，显式显示与隐藏均可往返。
#[test]
fn sidebar_layout_defaults_and_invalid_sizes_are_tolerated() {
    let old = State::parse("{}");
    assert_eq!(old.sidebar_visible, None);
    assert!(!old.outline_open);
    assert_eq!(old.panel_sizes.outline, 0.);
    for value in ["null", "false", "\"wide\"", "0", "-12", "1e100"] {
        let json = format!("{{\"panelWidth\":{value},\"outlineHeight\":{value}}}");
        let state = State::parse(&json);
        assert_eq!(state.panel_width, None, "{json}");
        assert_eq!(state.panel_sizes.outline, 0., "{json}");
    }
    for visible in [false, true] {
        let state = State {
            sidebar_visible: Some(visible),
            outline_open: visible,
            panel_sizes: PanelSizes {
                outline: 300.5,
                ..Default::default()
            },
            ..State::default()
        };
        assert_eq!(State::parse(&state.to_json()), state);
    }
}

#[test]
fn a_single_editor_terminal_round_trips_with_a_closed_panel() {
    let mut state = State::default();
    state.set_session(Session {
        folder: PathBuf::from("/terminal-only"),
        terminal: Some(TerminalSession {
            tabs: vec![PathBuf::from("/terminal-only")],
            names: vec!["server".into()],
            shells: vec!["/bin/sh".into()],
            groups: vec![TerminalGroup {
                other_dock: false,
                tabs: 1,
                share: 0.75,
                editor: Some(TerminalEditor {
                    pane: 0,
                    tab: 0,
                    active: true,
                }),
            }],
            ..TerminalSession::default()
        }),
        ..Session::default()
    });
    let json = state.to_json();
    assert!(json.contains("\"editor\""));
    let restored = State::parse(&json);
    assert_eq!(restored, state);
    let session = restored.session_for(Path::new("/terminal-only")).unwrap();
    assert!(session.tabs.is_empty());
    assert!(!session.terminal.as_ref().unwrap().open);
}

#[test]
fn mixed_terminal_order_and_terminal_only_panes_round_trip() {
    let placement = |pane, tab, active| Some(TerminalEditor { pane, tab, active });
    let mut state = State::default();
    state.set_session(Session {
        folder: PathBuf::from("/mixed"),
        tabs: vec![
            Tab::File(PathBuf::from("/mixed/a.rs")),
            Tab::File(PathBuf::from("/mixed/b.rs")),
        ],
        panes: Some(SessionPanes {
            tree: PaneNode::Split {
                column: true,
                share: 0.4,
                first: Box::new(PaneNode::Pane(0)),
                second: Box::new(PaneNode::Pane(1)),
            },
            panes: vec![
                SessionPane {
                    tabs: vec![0, 1],
                    active: None,
                },
                SessionPane {
                    tabs: Vec::new(),
                    active: None,
                },
            ],
            focused: 1,
            expanded: false,
        }),
        terminal: Some(TerminalSession {
            tabs: vec![PathBuf::from("/mixed"); 5],
            groups: vec![
                TerminalGroup {
                    other_dock: false,
                    tabs: 1,
                    share: 1.0,
                    editor: placement(0, 3, false),
                },
                TerminalGroup {
                    other_dock: false,
                    tabs: 2,
                    share: 0.5,
                    editor: placement(1, 0, true),
                },
                TerminalGroup {
                    other_dock: false,
                    tabs: 1,
                    share: 0.75,
                    editor: placement(0, 1, true),
                },
                TerminalGroup {
                    other_dock: false,
                    tabs: 1,
                    share: 1.25,
                    editor: placement(0, 2, false),
                },
            ],
            ..TerminalSession::default()
        }),
        ..Session::default()
    });
    assert_eq!(State::parse(&state.to_json()), state);
}

/// 终端输出的保存文件名只认字母、数字和 `-`，各现场中保存的文件名都列出来。
#[test]
fn terminal_outputs_are_plain_names() {
    let state = State::parse(
        r#"{"session":{"folder":"/p","files":[],"terminal":{
            "tabs":["/p","/p","/p"],"outputs":["../x","","19a2f-3c-0"]
        }}}"#,
    );
    let outputs: Vec<_> = state.terminal_outputs().collect();
    assert_eq!(outputs, ["19a2f-3c-0"]);
}

#[test]
fn editor_placement_is_optional_and_bad_placement_keeps_the_shells() {
    let parse = |placement: &str| {
        let text = format!(
            r#"{{"session":{{"folder":"/p","files":[],"terminal":{{
            "tabs":["/p","/p/src"],"names":["one","two"],"shells":["/bin/sh","/bin/bash"],
            "groups":[{{"tabs":1,"share":0.5,"editor":{placement}}},{{"tabs":1,"share":1}}]
        }}}}}}"#
        );
        State::parse(&text)
            .session_for(Path::new("/p"))
            .unwrap()
            .terminal
            .clone()
            .unwrap()
    };
    let expected = TerminalEditor {
        pane: 1,
        tab: 2,
        active: false,
    };
    assert_eq!(
        parse(r#"{"pane":1,"tab":2}"#).groups[0].editor,
        Some(expected)
    );
    for bad in [
        r#"{"pane":-1,"tab":0}"#,
        r#"{"pane":1.5,"tab":0}"#,
        r#"{"pane":0,"tab":-1}"#,
        r#"{"pane":0,"tab":0.5}"#,
        r#"{"pane":1e100,"tab":0}"#,
        r#"{"pane":0}"#,
        r#"{"pane":0,"tab":0,"active":"yes"}"#,
        "null",
    ] {
        let terminal = parse(bad);
        assert_eq!(
            terminal.tabs,
            [PathBuf::from("/p"), PathBuf::from("/p/src")]
        );
        assert_eq!(terminal.names, ["one", "two"]);
        assert_eq!(terminal.shells, ["/bin/sh", "/bin/bash"]);
        assert_eq!(terminal.groups.len(), 2);
        assert_eq!(terminal.groups[0].editor, None, "{bad}");
    }
}

#[test]
fn plugin_sources_ignore_invalid_urls_and_commits() {
    let text = r#"{
        "pluginSources": {
            "acme.ok": {
                "url": "https://example.com/plugin.git",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "acme.cjk": {
                "url": "https://example.com/插件",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "acme.http": {
                "url": "http://example.com/plugin.git",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "acme.secret": {
                "url": "https://user:token@example.com/plugin.git",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "acme.file": {
                "url": "file:///tmp/plugin",
                "commit": "0123456789abcdef0123456789abcdef01234567"
            },
            "acme.badcommit": {
                "url": "https://example.com/plugin.git",
                "commit": "not-a-hash"
            }
        }
    }"#;
    let state = State::parse(text);
    assert_eq!(
        state.plugin_source("acme.ok"),
        Some(&PluginSource {
            registry: None,
            url: "https://example.com/plugin.git".into(),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            path: None,
        })
    );
    for id in ["acme.http", "acme.secret", "acme.file", "acme.badcommit"] {
        assert_eq!(state.plugin_source(id), None, "{id}");
    }
    assert!(state.has_plugin_source_url("https://example.com/plugin.git"));
    assert!(state.has_plugin_source_url("https://EXAMPLE.COM/plugin"));
    assert!(state.has_plugin_source_url("https://example.com/plugin.git/"));
    assert!(state.has_plugin_source_url("https://example.com/插件"));
    assert!(state.has_plugin_source_url("https://EXAMPLE.COM/插件.GIT/"));
    assert!(!state.has_plugin_source_url("https://example.com/other.git"));
    assert!(!state.has_plugin_source_url("https://example.com/其他插件"));
    // GitHub 的所有者和仓库名不区分大小写，其他主机的路径区分。
    let source = |url: &str| PluginSource {
        registry: None,
        url: url.into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        path: None,
    };
    assert!(
        source("https://github.com/Acme/Plugins")
            .same_repository("https://GitHub.com/acme/plugins.git")
    );
    assert!(
        !source("https://example.com/Acme/Plugins")
            .same_repository("https://example.com/acme/plugins")
    );
}

#[test]
fn approved_plugins_round_trip_empty_permissions() {
    let mut state = State::default();
    state.approve_plugin("acme.theme", "1.0.0", &[]);
    let parsed = State::parse(&state.to_json());
    assert_eq!(
        parsed.plugin_grants("acme.theme", "1.0.0", &[]),
        Some(&[][..])
    );
    assert_eq!(parsed.plugin_grants("acme.theme", "1.1.0", &[]), None);
}

/// 再次批准时保留已撤销和待允许的权限，只授予新声明的权限。
#[test]
fn restoring_tools_keeps_full_approval_and_permission_decisions() {
    use crate::plugin::Permission;
    let (git, make) = (
        Permission::Program("git".into()),
        Permission::Program("make".into()),
    );
    let mut state = State::default();
    let first = std::slice::from_ref(&git);
    let id = "winc.c-cpp";
    state.approve_plugin(id, "1.0.0", first);
    state.set_plugin_grant(id, "1.0.0", first, &git, false);
    let pending = Permission::Program("clang".into());
    let tools = [git.clone(), pending.clone()];
    state.approve_plugin_tools(id, "1.0.1", &tools);
    assert!(state.plugin_approved(id.into(), "1.0.1", &tools, false));
    let declared = [git, pending.clone(), make.clone()];
    state.approve_plugin(id, "1.1.0", &declared);
    assert_eq!(
        state.plugin_grants(id, "1.1.0", &declared),
        Some(&[make][..])
    );
    assert_eq!(
        state.plugin_pending(id, "1.1.0", &declared),
        Some(&[pending][..])
    );
}

#[test]
fn plugin_inputs_round_trip_and_limit_to_fifty_projects() {
    let mut state = State::default();
    let project_a = PathBuf::from("/work/alpha");
    let project_b = PathBuf::from("/work/beta");
    let warn = Json::Array(vec![Json::String("-Wall".into())]);
    state.remember_plugin_inputs(
        Some(&project_a),
        "acme.cpp",
        BTreeMap::from([
            ("output".into(), Json::String("build/main".into())),
            ("jobs".into(), Json::Number(8.0)),
            ("debug".into(), Json::Bool(true)),
            ("warn".into(), warn.clone()),
        ]),
        false,
    );
    state.remember_plugin_inputs(
        None,
        "acme.cpp",
        BTreeMap::from([("target".into(), Json::String("standalone".into()))]),
        false,
    );
    state.remember_plugin_inputs(
        Some(&project_a),
        "acme.cpp",
        BTreeMap::from([("std".into(), Json::String("c++20".into()))]),
        false,
    );

    let parsed = State::parse(&state.to_json());
    let saved_a = parsed.plugin_inputs(Some(&project_a), "acme.cpp").unwrap();
    assert_eq!(
        saved_a.get("output"),
        Some(&Json::String("build/main".into()))
    );
    assert_eq!(saved_a.get("jobs"), Some(&Json::Number(8.0)));
    assert_eq!(saved_a.get("debug"), Some(&Json::Bool(true)));
    assert_eq!(saved_a.get("warn"), Some(&warn));
    assert_eq!(saved_a.get("std"), Some(&Json::String("c++20".into())));
    assert_eq!(
        parsed
            .plugin_inputs(None, "acme.cpp")
            .and_then(|map| map.get("target")),
        Some(&Json::String("standalone".into()))
    );

    // 超过 50 个项目时按最近使用顺序淘汰最旧的项目。
    let mut lru = State::default();
    for i in 0..=MAX_PLUGIN_INPUT_PROJECTS {
        let dir = PathBuf::from(format!("/work/p{i}"));
        lru.remember_plugin_inputs(
            Some(&dir),
            "acme.cpp",
            BTreeMap::from([("target".into(), Json::String(format!("t{i}")))]),
            true,
        );
    }
    let parsed_lru = State::parse(&lru.to_json());
    assert!(
        parsed_lru
            .plugin_inputs(Some(Path::new("/work/p0")), "acme.cpp")
            .is_none()
    );
    assert!(
        parsed_lru
            .plugin_inputs(Some(Path::new("/work/p1")), "acme.cpp")
            .is_some()
    );
    assert!(
        parsed_lru
            .plugin_inputs(
                Some(Path::new(&format!("/work/p{MAX_PLUGIN_INPUT_PROJECTS}"))),
                "acme.cpp"
            )
            .is_some()
    );

    // 重新访问旧项目后再新增项目，被访问的旧项目不会被淘汰。
    lru.touch_plugin_inputs(Some(Path::new("/work/p1")));
    lru.remember_plugin_inputs(
        Some(&project_b),
        "acme.cpp",
        BTreeMap::from([("target".into(), Json::String("beta".into()))]),
        true,
    );
    assert!(
        lru.plugin_inputs(Some(Path::new("/work/p1")), "acme.cpp")
            .is_some()
    );
    assert!(
        lru.plugin_inputs(Some(Path::new("/work/p2")), "acme.cpp")
            .is_none()
    );

    lru.forget_plugin_inputs(Some(&project_b), "acme.cpp");
    assert!(lru.plugin_inputs(Some(&project_b), "acme.cpp").is_none());

    // 空的记住值表示该项目已确认过输入，写回后仍然保留。
    lru.remember_plugin_inputs(Some(&project_b), "acme.cpp", BTreeMap::new(), true);
    let confirmed = State::parse(&lru.to_json());
    assert_eq!(
        confirmed.plugin_inputs(Some(&project_b), "acme.cpp"),
        Some(&BTreeMap::new())
    );

    // 容错读取忽略非法插件标识、非法键和非法值类型。
    let dirty = r#"{
        "pluginInputs": [
            {
                "project": "/work/clean",
                "plugins": {
                    "BadID": { "ok": "x" },
                    "acme.cpp": {
                        "ok": "hello",
                        "1bad": "no",
                        "nested": { "a": 1 },
                        "flag": false,
                        "count": 4
                    }
                }
            },
            "ignored"
        ]
    }"#;
    let tolerant = State::parse(dirty);
    let values = tolerant
        .plugin_inputs(Some(Path::new("/work/clean")), "acme.cpp")
        .unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(values.get("ok"), Some(&Json::String("hello".into())));
    assert_eq!(values.get("flag"), Some(&Json::Bool(false)));
    assert_eq!(values.get("count"), Some(&Json::Number(4.0)));
}

#[test]
fn favorite_branches_round_trip_per_repository() {
    let mut state = State::default();
    state.favorite_branches.insert(
        PathBuf::from("/work/repo-a"),
        vec![
            (false, "main".to_owned()),
            (true, "origin/release/v1".to_owned()),
        ],
    );
    let parsed = State::parse(&state.to_json());
    assert_eq!(parsed.favorite_branches, state.favorite_branches);
}

#[test]
fn log_trunk_branches_round_trip_per_repository() {
    let mut state = State::default();
    state
        .log_trunk_branches
        .insert(PathBuf::from("/work/repo-a"), (false, "dev".to_owned()));
    state.log_trunk_branches.insert(
        PathBuf::from("/work/repo-b"),
        (true, "origin/main".to_owned()),
    );
    let parsed = State::parse(&state.to_json());
    assert_eq!(parsed.log_trunk_branches, state.log_trunk_branches);
}

#[test]
fn search_session_round_trip_and_rebases_mask_root() {
    let mut state = State::default();
    let search = SearchSession {
        include: "*.c, *.h".to_owned(),
        exclude: "build".to_owned(),
        mask_root: Some(PathBuf::from("/work/real/sub")),
        mask_off: true,
        include_ignored: true,
        open_only: true,
        details_open: true,
    };
    state.set_session(Session {
        folder: PathBuf::from("/work/real"),
        search: Some(search.clone()),
        ..Session::default()
    });
    let json = state.to_json();
    let mut parsed = State::parse(&json);
    assert_eq!(
        parsed.session_for(Path::new("/work/real")).unwrap().search,
        Some(search)
    );

    parsed.rename_folder(Path::new("/work/real"), Path::new("/work/link"));
    assert_eq!(
        parsed
            .session_for(Path::new("/work/link"))
            .unwrap()
            .search
            .as_ref()
            .and_then(|s| s.mask_root.as_deref()),
        Some(Path::new("/work/link/sub"))
    );

    let mut empty = State::default();
    empty.set_session(Session {
        folder: PathBuf::from("/work/empty"),
        search: Some(SearchSession::default()),
        ..Session::default()
    });
    let empty_json = empty.to_json();
    assert!(!empty_json.contains("\"search\""));

    let dangling = r#"{
        "sessions": [{
            "folder": "/work/dangling",
            "search": { "maskRoot": "/work/dangling/sub", "maskOff": true, "ignored": true }
        }]
    }"#;
    let parsed_dangling = State::parse(dangling);
    let restored = parsed_dangling
        .session_for(Path::new("/work/dangling"))
        .unwrap()
        .search
        .as_ref()
        .unwrap();
    assert_eq!(restored.mask_root, None);
    assert!(!restored.mask_off);
    assert!(restored.include_ignored);
}

#[test]
fn registry_rename_preserves_origin_but_transfer_does_not() {
    let mut a = PluginSource {
        url: "https://github.com/acme/tool".into(),
        commit: "1".repeat(40),
        path: None,
        registry: Some(Box::new(crate::RegistrySource {
            identity: Some((10, 20)),
            ..Default::default()
        })),
    };
    let old = a.clone();
    a.url = "https://github.com/company/tools".into();
    assert!(a.same_origin(&old));
    a.url.clone_from(&old.url);
    a.registry.as_mut().unwrap().identity = Some((30, 20));
    assert!(!a.same_origin(&old));
    a.registry.as_mut().unwrap().identity = Some((10, 21));
    assert!(!a.same_origin(&old));
}
