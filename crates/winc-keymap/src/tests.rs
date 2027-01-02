//! `keymap` 的测试：三个系统上绑定表不冲突、组合键等第二段，以及输入法接管的按键。

use super::*;

fn runs(os: Os, mods: Mods, key: KeyCode, context: Context) -> Option<Action> {
    match press(os, mods, key, context) {
        Lookup::Run(actions) => actions.first().copied(),
        _ => None,
    }
}

fn press(os: Os, mods: Mods, key: KeyCode, context: Context) -> Lookup {
    lookup(&bindings(os), Stroke { key, mods }, None, context)
}

fn row_matches(row: &Row, query: &str, os: Os, recorded: bool) -> bool {
    RowQuery::new(query, os, recorded).matches(row)
}

#[test]
fn preview_mode_keys_are_listed_in_all_presets() {
    for os in ALL_OS {
        let mods = Mods::ALT
            | if os == Os::Mac {
                Mods::META
            } else {
                Mods::SHIFT
            };
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            let settings = rows(&table, os);
            for (digit, action) in [
                ('1', Action::ShowPreviewSource),
                ('2', Action::ShowPreviewSplit),
                ('3', Action::ShowPreviewOnly),
            ] {
                let stroke = Stroke {
                    key: KeyCode::Char(digit),
                    mods,
                };
                assert_eq!(
                    lookup(&table, stroke, None, Context::Editor),
                    Lookup::Run(vec![action]),
                    "{os:?} {preset:?}"
                );
                assert!(action.in_palette());
                let mut expected = vec![stroke.label(os)];
                if preset == Preset::VsCode && action == Action::ShowPreviewSplit {
                    let chord = if os == Os::Mac { "cmd+k v" } else { "ctrl+k v" };
                    expected.push(binding_label(parse_spec(chord).unwrap(), os));
                }
                assert!(
                    settings
                        .iter()
                        .flat_map(|(_, rows)| rows)
                        .any(|row| { row.action() == Some(action) && row.keys == expected })
                );
            }
        }
    }
}

#[test]
fn document_edge_keys_take_priority_in_editor_contexts() {
    for os in ALL_OS {
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            for (short, long, action, tab) in [
                (
                    "ctrl+pgup",
                    "ctrl+pageup",
                    Action::ScrollToTop,
                    Action::PreviousTab,
                ),
                (
                    "ctrl+pgdn",
                    "ctrl+pagedown",
                    Action::ScrollToBottom,
                    Action::NextTab,
                ),
            ] {
                let (stroke, second) = parse_spec(short).unwrap();
                assert_eq!(parse_spec(long), Some((stroke, second)));
                assert!(action.in_palette());
                assert_eq!(action.unbound_scope(), When::Editor);
                for context in [Context::Editor, Context::Markdown, Context::MarkdownTable] {
                    let found = lookup(&table, stroke, None, context);
                    assert!(
                        matches!(&found, Lookup::Run(actions) if actions.first() == Some(&action)),
                        "{os:?} {preset:?} {context:?}: {found:?}"
                    );
                }
                let outside = if os != Os::Mac && preset != Preset::Idea {
                    Lookup::Run(vec![tab])
                } else {
                    Lookup::None
                };
                assert_eq!(lookup(&table, stroke, None, Context::Tree), outside);
                assert_eq!(
                    lookup(&table, stroke, None, Context::Terminal),
                    Lookup::None
                );
            }
        }
    }
}

#[test]
fn terminal_switching_uses_one_key_set_and_leaves_program_paging() {
    for os in ALL_OS {
        let cmd = if os == Os::Mac {
            Mods::META
        } else {
            Mods::CTRL
        };
        for (ch, action) in [('[', Action::PreviousTerminal), (']', Action::NextTerminal)] {
            assert_eq!(
                runs(os, cmd | Mods::SHIFT, KeyCode::Char(ch), Context::Terminal),
                Some(action)
            );
        }
        // macOS 上编辑区沿用同一组键切换编辑区标签；其他系统上这组键在编辑区用于折叠。
        for (ch, tab, fold) in [
            ('[', Action::PreviousTab, Action::Fold),
            (']', Action::NextTab, Action::Unfold),
        ] {
            assert_eq!(
                runs(os, cmd | Mods::SHIFT, KeyCode::Char(ch), Context::Editor),
                Some(if os == Os::Mac { tab } else { fold })
            );
        }
        for key in [KeyCode::PageUp, KeyCode::PageDown] {
            assert_eq!(press(os, Mods::CTRL, key, Context::Terminal), Lookup::None);
        }
        let focus = if os == Os::Mac {
            Mods::CTRL
        } else {
            Mods::CTRL | Mods::SHIFT
        };
        for (index, action) in Action::TERMINAL_FOCUS.into_iter().enumerate() {
            assert_eq!(action.terminal_index(), Some(index));
            assert!(ACTIONS.contains(&action));
            let key = KeyCode::Char(char::from(b'1' + index as u8));
            // VS Code 在 Windows、Linux 上用 `Ctrl+Shift+5` 拆分终端，方案的键优先于共用的键。
            let expected = match (os, index) {
                (Os::Windows | Os::Linux, 4) => Action::SplitTerminal,
                _ => action,
            };
            assert_eq!(runs(os, focus, key, Context::Terminal), Some(expected));
            // IDEA 方案没有拆分终端的默认键，共用的键照常。
            let idea = Preset::Idea.bindings(os);
            let stroke = Stroke { key, mods: focus };
            let found = lookup(&idea, stroke, None, Context::Terminal);
            assert_eq!(found, Lookup::Run(vec![action]), "{os:?}");
            // 终端以外同样切换到这个终端，只有 macOS 上 VS Code 方案的 `Ctrl+数字` 切换编辑器
            // 标签。
            let found = lookup(&idea, stroke, None, Context::Tree);
            assert_eq!(found, Lookup::Run(vec![action]), "{os:?}");
            let tab = Action::TAB_FOCUS[index];
            let expected = if os == Os::Mac { tab } else { action };
            assert_eq!(
                runs(os, focus, key, Context::Tree),
                Some(expected),
                "{os:?}"
            );
        }
    }
}

/// 各方案在三个系统上都用 `Ctrl+Tab`、`Ctrl+Shift+Tab` 按最近使用切换标签页；焦点在终端时
/// 两个方向都交给终端程序。
#[test]
fn ctrl_tab_switches_tabs_in_every_preset() {
    for (os, preset) in ALL_OS
        .into_iter()
        .flat_map(|os| Preset::ALL.map(|p| (os, p)))
    {
        let table = preset.bindings(os);
        for (mods, action) in [
            (Mods::CTRL, Action::SwitchTab),
            (Mods::CTRL | Mods::SHIFT, Action::SwitchTabBack),
        ] {
            let stroke = Stroke {
                key: KeyCode::Tab,
                mods,
            };
            let found = lookup(&table, stroke, None, Context::Editor);
            assert_eq!(found, Lookup::Run(vec![action]), "{os:?} {preset:?}");
            let found = lookup(&table, stroke, None, Context::Terminal);
            assert_eq!(found, Lookup::None, "{os:?} {preset:?}");
        }
    }
}

#[test]
fn language_and_recent_files_have_single_step_defaults_in_both_presets() {
    for os in ALL_OS {
        let (mods, chord) = match os {
            Os::Mac => (Mods::CTRL | Mods::META, "cmd+k m"),
            _ => (Mods::SHIFT | Mods::ALT, "ctrl+k m"),
        };
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            for (key, action) in [
                ('l', Action::ChangeLanguageMode),
                ('o', Action::OpenRecentFiles),
            ] {
                let stroke = Stroke {
                    key: KeyCode::Char(key),
                    mods,
                };
                assert_eq!(
                    lookup(&table, stroke, None, Context::Editor),
                    Lookup::Run(vec![action])
                );
                let shown = table.iter().find(|b| b.action == action).unwrap();
                assert_eq!(shown.label(os), stroke.label(os));
            }
            if preset == Preset::VsCode {
                let (first, second) = parse_spec(chord).unwrap();
                assert_eq!(lookup(&table, first, None, Context::Editor), Lookup::Chord);
                assert_eq!(
                    lookup(&table, second.unwrap(), Some(first), Context::Editor),
                    Lookup::Run(vec![Action::ChangeLanguageMode])
                );
            }
        }
    }
}

#[test]
fn terminal_clipboard_keys_follow_each_system() {
    use Action::{TerminalCopy, TerminalPaste};
    let (ctrl, shift) = (Mods::CTRL, Mods::SHIFT);
    let (c, v) = (KeyCode::Char('c'), KeyCode::Char('v'));
    let shared = [
        (ctrl | shift, c, TerminalCopy),
        (ctrl, KeyCode::Insert, TerminalCopy),
        (ctrl | shift, v, TerminalPaste),
        (shift, KeyCode::Insert, TerminalPaste),
    ];
    for os in [Os::Windows, Os::Linux] {
        for (mods, key, action) in shared {
            assert_eq!(
                runs(os, mods, key, Context::Terminal),
                Some(action),
                "{os:?}"
            );
        }
        // 编辑区的复制、粘贴不变。
        assert_eq!(runs(os, ctrl, v, Context::Editor), Some(Action::Paste));
    }
    // Windows 上单按 Ctrl 的 C、V 也是复制、粘贴；Linux 上留给程序。
    assert_eq!(
        runs(Os::Windows, ctrl, c, Context::Terminal),
        Some(TerminalCopy)
    );
    assert_eq!(
        runs(Os::Windows, ctrl, v, Context::Terminal),
        Some(TerminalPaste)
    );
    for key in [c, v] {
        assert_eq!(press(Os::Linux, ctrl, key, Context::Terminal), Lookup::None);
    }
    assert_eq!(
        runs(Os::Mac, Mods::META, c, Context::Terminal),
        Some(TerminalCopy)
    );
    assert_eq!(
        runs(Os::Mac, Mods::META, v, Context::Terminal),
        Some(TerminalPaste)
    );
}

/// IDEA 方案中连按两下 Shift 是快速打开，在编辑区和终端中都生效。
#[test]
fn idea_double_shift_opens_quick_open_in_the_terminal() {
    let (first, second) = parse_spec("shift shift").unwrap();
    for os in ALL_OS {
        let table = Preset::Idea.bindings(os);
        for context in [Context::Editor, Context::Terminal] {
            assert_eq!(
                lookup(&table, second.unwrap(), Some(first), context),
                Lookup::Run(vec![Action::QuickOpen]),
                "{os:?} {context:?}"
            );
        }
    }
}

/// 终端专用的命令改用编辑区的键时，两者各自生效：编辑区执行原来的命令，终端里执行新绑定。
#[test]
fn terminal_paste_binding_keeps_the_default_editor_paste() {
    let paste = parse_spec("ctrl+v").unwrap();
    let mut custom = Custom::default();
    custom.set(Action::TerminalPaste, vec![paste]);
    let table = custom.apply(Preset::VsCode, Os::Linux);

    assert_eq!(
        lookup(&table, paste.0, None, Context::Editor),
        Lookup::Run(vec![Action::Paste])
    );
    assert_eq!(
        lookup(&table, paste.0, None, Context::Terminal),
        Lookup::Run(vec![Action::TerminalPaste])
    );
}

/// 全局命令改用终端专用的键时，终端专用的命令让出该键，终端里也执行新命令。
#[test]
fn global_and_terminal_bindings_coexist_in_their_own_scopes() {
    let os = Os::CURRENT;
    let base = Preset::VsCode.bindings(os);
    let terminal = base.iter().find(|b| b.action == Action::NewTerminal);
    let key = terminal.map(|b| (b.first, b.second)).unwrap();
    let mut custom = Custom::default();
    custom.set(Action::Settings, vec![key]);
    let table = custom.apply(Preset::VsCode, os);

    assert_eq!(
        lookup(&table, key.0, None, Context::Editor),
        Lookup::Run(vec![Action::Settings])
    );
    assert_eq!(
        lookup(&table, key.0, None, Context::Terminal),
        Lookup::Run(vec![Action::NewTerminal])
    );
}

const ALL_OS: [Os; 3] = [Os::Mac, Os::Windows, Os::Linux];

/// 新增插入命令在设置中可见但不占用默认键；自定义后只在 Markdown 编辑上下文生效。
#[test]
fn markdown_insert_commands_are_configurable_without_global_bindings() {
    let actions = [
        Action::MarkdownTaskList,
        Action::MarkdownContents,
        Action::MarkdownDivider,
    ];
    for os in ALL_OS {
        for preset in Preset::ALL {
            let defaults = preset.bindings(os);
            let rows = page::rows(&defaults, os);
            let mut custom = Custom::default();
            for (index, action) in actions.into_iter().enumerate() {
                assert!(action.markdown_only());
                assert!(!action.edits_in_diff());
                assert_eq!(Action::from_id(&action.id()), Some(action));
                assert!(!defaults.iter().any(|binding| binding.action == action));
                let own: Vec<_> = rows
                    .iter()
                    .flat_map(|(_, rows)| rows)
                    .filter(|row| row.action() == Some(action))
                    .collect();
                assert_eq!(own.len(), 1);
                assert_eq!(own[0].when, When::Markdown);
                assert!(own[0].keys.is_empty());
                assert!(row_matches(own[0], action.title(), os, false));
                let stroke = Stroke {
                    key: KeyCode::F(index as u8 + 8),
                    mods: Mods::CTRL | Mods::ALT | Mods::SHIFT,
                };
                custom.set(action, vec![(stroke, None)]);
            }
            let (restored, problems) = Custom::from_config(&custom.to_config(os));
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(restored, custom);
            let table = restored.apply(preset, os);
            for (index, action) in actions.into_iter().enumerate() {
                let stroke = Stroke {
                    key: KeyCode::F(index as u8 + 8),
                    mods: Mods::CTRL | Mods::ALT | Mods::SHIFT,
                };
                for context in [Context::Markdown, Context::MarkdownTable] {
                    assert_eq!(
                        lookup(&table, stroke, None, context),
                        Lookup::Run(vec![action])
                    );
                }
                for context in [
                    Context::Editor,
                    Context::Find,
                    Context::Replace,
                    Context::Terminal,
                    Context::Other,
                ] {
                    let found = lookup(&table, stroke, None, context);
                    assert!(
                        !matches!(found, Lookup::Run(ref actions) if actions.contains(&action))
                    );
                }
                custom.set(action, Vec::new());
            }
            let removed = custom.apply(preset, os);
            assert!(
                !removed
                    .iter()
                    .any(|binding| actions.contains(&binding.action))
            );
        }
    }
}

/// 默认复制同时提供可见文字和格式；单独的纯文本复制仍可自行绑定。
#[test]
fn markdown_preview_uses_copy_and_keeps_plain_copy_bindable() {
    let action = Action::MarkdownCopyPlain;
    assert!(action.markdown_only());
    assert!(!action.edits_in_diff());
    assert_eq!(Action::from_id("markdownCopyPlain"), Some(action));
    assert_eq!(action.unbound_scope(), When::Markdown);
    for os in ALL_OS {
        let stroke = parse_spec(if os == Os::Mac { "cmd+c" } else { "ctrl+c" })
            .unwrap()
            .0;
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            let rows = page::rows(&table, os);
            let own: Vec<_> = rows
                .iter()
                .flat_map(|(_, rows)| rows)
                .filter(|row| row.action() == Some(action))
                .collect();
            assert_eq!(own.len(), 1, "{os:?} {preset:?}");
            assert_eq!(own[0].when, When::Markdown);
            assert!(own[0].keys.is_empty());
            for context in [Context::Markdown, Context::MarkdownTable] {
                assert_eq!(
                    lookup(&table, stroke, None, context),
                    Lookup::Run(vec![Action::Copy]),
                    "{os:?} {preset:?} {context:?}"
                );
            }
            assert_eq!(
                lookup(&table, stroke, None, Context::Editor),
                Lookup::Run(vec![Action::Copy])
            );
        }
    }
}

/// 已有表格的结构操作，以及对应的工具标识。
const TABLE_ACTIONS: [(Action, &str); 7] = [
    (Action::MarkdownTableInsertRowAbove, "row-above"),
    (Action::MarkdownTableInsertRowBelow, "row"),
    (Action::MarkdownTableInsertColumnLeft, "column-left"),
    (Action::MarkdownTableInsertColumnRight, "column"),
    (Action::MarkdownTableDeleteRow, "delete-row"),
    (Action::MarkdownTableDeleteColumn, "delete-column"),
    (Action::MarkdownTableDelete, "delete"),
];

/// 两套方案保留原有的下方插行和删除行默认键，其余操作可单独绑定。
#[test]
fn markdown_table_defaults_and_settings_rows_are_scoped() {
    for os in ALL_OS {
        let command = if os == Os::Mac {
            Mods::META
        } else {
            Mods::CTRL
        };
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            let rows = page::rows(&table, os);
            for (action, op) in TABLE_ACTIONS {
                assert_eq!(action.markdown_table_op(), Some(op));
                assert_eq!(action.group(), Group::Edit);
                assert!(action.markdown_only());
                assert!(!action.edits_in_diff());
                let expected = match action {
                    Action::MarkdownTableInsertRowBelow => Some(Stroke {
                        key: KeyCode::Enter,
                        mods: command,
                    }),
                    Action::MarkdownTableDeleteRow => Some(Stroke {
                        key: KeyCode::Backspace,
                        mods: command | Mods::SHIFT,
                    }),
                    _ => None,
                };
                let own: Vec<_> = table.iter().filter(|b| b.action == action).collect();
                assert_eq!(own.len(), usize::from(expected.is_some()));
                if let Some(stroke) = expected {
                    assert_eq!(own[0].first, stroke);
                    assert_eq!(own[0].second, None);
                    assert_eq!(own[0].when, When::MarkdownTable);
                    let found = lookup(&table, stroke, None, Context::MarkdownTable);
                    assert!(matches!(found, Lookup::Run(ref a) if a.first() == Some(&action)));
                    for context in [
                        Context::Editor,
                        Context::Markdown,
                        Context::Other,
                        Context::Replace,
                    ] {
                        let found = lookup(&table, stroke, None, context);
                        assert!(!matches!(found, Lookup::Run(ref a) if a.contains(&action)));
                    }
                }
                let own: Vec<_> = rows
                    .iter()
                    .flat_map(|(_, rows)| rows)
                    .filter(|row| row.action() == Some(action))
                    .collect();
                assert_eq!(own.len(), 1);
                assert_eq!(own[0].when, When::MarkdownTable);
                assert_eq!(own[0].keys.len(), usize::from(expected.is_some()));
                assert!(row_matches(own[0], "Markdown Table", os, false));
                assert!(row_matches(own[0], action.title(), os, false));
            }
        }
    }
    assert_eq!(Action::MarkdownTable.markdown_table_op(), None);
}

#[test]
fn old_table_shortcut_ids_keep_the_original_directions() {
    let old = std::collections::BTreeMap::from([
        ("markdownTableInsertRow".into(), vec!["ctrl+enter".into()]),
        ("markdownTableInsertColumn".into(), vec!["ctrl+f9".into()]),
    ]);
    let (custom, problems) = Custom::from_config(&old);
    assert!(problems.is_empty(), "{problems:?}");
    let saved = custom.to_config(Os::Windows);
    for (action, spec) in [
        (Action::MarkdownTableInsertRowBelow, "ctrl+enter"),
        (Action::MarkdownTableInsertColumnRight, "ctrl+f9"),
    ] {
        assert_eq!(saved[&action.id()], [spec]);
    }
    assert_eq!(saved.len(), 2);

    let mut mixed = old;
    let below = Action::MarkdownTableInsertRowBelow.id();
    mixed.insert(below.clone(), Vec::new());
    let (custom, problems) = Custom::from_config(&mixed);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(custom.to_config(Os::Windows)[&below].is_empty());
}

/// 没有默认键的表格操作也只绑定到 Markdown 表格；配置读写和移除默认键后保持这个范围。
#[test]
fn markdown_table_custom_keys_round_trip_and_unbind() {
    let bindings = TABLE_ACTIONS
        .into_iter()
        .enumerate()
        .map(|(index, (action, _))| {
            (
                action,
                Stroke {
                    key: KeyCode::F(index as u8 + 1),
                    mods: Mods::CTRL | Mods::ALT | Mods::SHIFT,
                },
            )
        });
    for os in ALL_OS {
        for preset in Preset::ALL {
            let mut custom = Custom::default();
            for (action, stroke) in bindings.clone() {
                custom.set(action, vec![(stroke, None)]);
            }
            let config = custom.to_config(os);
            let (restored, problems) = Custom::from_config(&config);
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(restored, custom);
            let table = restored.apply(preset, os);
            for (action, stroke) in bindings.clone() {
                assert_eq!(
                    lookup(&table, stroke, None, Context::MarkdownTable),
                    Lookup::Run(vec![action])
                );
                assert!(
                    table
                        .iter()
                        .filter(|b| b.action == action)
                        .all(|b| b.when == When::MarkdownTable)
                );
                for context in [
                    Context::Editor,
                    Context::Markdown,
                    Context::Other,
                    Context::Replace,
                    Context::Terminal,
                ] {
                    let found = lookup(&table, stroke, None, context);
                    assert!(!matches!(found, Lookup::Run(ref a) if a.contains(&action)));
                }
                custom.set(action, Vec::new());
            }
            let (removed, problems) = Custom::from_config(&custom.to_config(os));
            assert!(problems.is_empty(), "{problems:?}");
            let table = removed.apply(preset, os);
            assert!(!table.iter().any(|b| b.action.markdown_table_op().is_some()));
        }
    }
}

/// 新绑定不能误认为全局绑定而抢走不相交区域的同键：macOS 替换框仍使用 ⌘Enter。
#[test]
fn unbound_markdown_table_actions_preserve_replace_shortcuts() {
    let keys = parse_spec("cmd+enter").unwrap();
    for action in [
        Action::MarkdownTableInsertRowAbove,
        Action::MarkdownTableInsertColumnLeft,
        Action::MarkdownTableInsertColumnRight,
        Action::MarkdownTableDeleteColumn,
        Action::MarkdownTableDelete,
    ] {
        for preset in Preset::ALL {
            let mut custom = Custom::default();
            custom.set(action, vec![keys]);
            let table = custom.apply(preset, Os::Mac);
            assert_eq!(
                lookup(&table, keys.0, None, Context::MarkdownTable),
                Lookup::Run(vec![action])
            );
            assert_eq!(
                lookup(&table, keys.0, None, Context::Replace),
                Lookup::Run(vec![Action::ReplaceAll])
            );
        }
    }
}

/// VS Code 方案在 `os` 上的绑定表；下面逐键检查的测试都针对这套方案。
fn bindings(os: Os) -> Vec<Binding> {
    Preset::VsCode.bindings(os)
}

#[test]
fn no_two_bindings_fight_over_a_key() {
    for (os, preset) in ALL_OS
        .into_iter()
        .flat_map(|os| Preset::ALL.map(|p| (os, p)))
    {
        let table = preset.bindings(os);
        for (i, a) in table.iter().enumerate() {
            for b in &table[i + 1..] {
                let same_key = a.first == b.first && a.second == b.second;
                if !same_key || a.when.mask() & b.when.mask() == 0 {
                    continue;
                }
                // 范围重叠时，前面那条的范围必须更小（优先匹配），且两者不能完全相同；
                // 前一个执行不了时才执行后一个的除外。
                let narrower = a.when.mask() & !b.when.mask() == 0 && a.when != b.when;
                let fallback = matches!(
                    (a.action, b.action),
                    (Action::RemoveSecondaryCursors, Action::ClearWordHighlights)
                        | (Action::GitRewordCommit, Action::LspRename)
                        | (Action::GitRewordCommit, Action::LspNextProblem)
                        | (Action::GitRewordCommit, Action::LspHover)
                        | (Action::LspNextProblem, Action::NextDifference)
                        | (Action::LspPreviousProblem, Action::PreviousDifference)
                        | (Action::LatexFocusMode, Action::LspNextProblem)
                        | (Action::StopDebugging, Action::StopConfiguration)
                        | (Action::StepInto, Action::ToggleFullScreen)
                );
                assert!(
                    narrower || fallback || a.action == b.action,
                    "{os:?}: {} 同时是 {:?}（{:?}）和 {:?}（{:?}）",
                    a.label(os),
                    a.action,
                    a.when,
                    b.action,
                    b.when
                );
            }
            // 组合键的第一段不能同时对应一个命令，否则永远等不到第二段。终端里自己的单键
            // （⌘K 清屏）例外：在终端里原本就不等第二段，单键优先（`lookup`）。
            if a.second.is_some() {
                assert!(
                    !table.iter().any(|b| b.first == a.first
                        && b.second.is_none()
                        && b.when != When::Terminal
                        && b.when.mask() & a.when.mask() != 0),
                    "{os:?}: {} 的第一下自己也是命令",
                    a.label(os)
                );
            }
        }
    }
}

#[test]
fn chords_wait_for_the_second_key() {
    let table = bindings(Os::Mac);
    let k = Stroke {
        key: KeyCode::Char('k'),
        mods: Mods::META,
    };
    assert_eq!(lookup(&table, k, None, Context::Editor), Lookup::Chord);
    let s = Stroke {
        key: KeyCode::Char('s'),
        mods: Mods::META,
    };
    assert_eq!(
        lookup(&table, s, Some(k), Context::Editor),
        Lookup::Run(vec![Action::KeyboardShortcuts])
    );
    // 第二段对不上：不执行任何命令。
    assert_eq!(
        lookup(&table, k, Some(k), Context::Editor),
        Lookup::Run(Vec::new())
    );
    // 编辑区用 `⌘K ⌥⌘C` 复制路径，文件树中没有该组合。
    let copy = Stroke {
        key: KeyCode::Char('c'),
        mods: Mods::META | Mods::ALT,
    };
    assert_eq!(
        lookup(&table, copy, Some(k), Context::Editor),
        Lookup::Run(vec![Action::CopyPath])
    );
    assert_eq!(
        lookup(&table, copy, Some(k), Context::Tree),
        Lookup::Run(Vec::new())
    );
}

/// 差异右侧接手的命令正好是这份清单：「编辑」分组去掉折叠、书签和缩进、换行符设置，
/// 加上保存和「选中全部匹配」。
#[test]
fn edits_in_diff_matches_the_diff_command_list() {
    use Action::*;
    let expected = [
        Save,
        SaveWithoutFormatting,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        ToggleComment,
        ToggleBlockComment,
        InsertLineBelow,
        InsertLineAbove,
        DeleteLine,
        DeleteAllLeft,
        CursorLineStart,
        CursorLineEnd,
        CursorParagraphUp,
        CursorParagraphDown,
        SelectParagraphUp,
        SelectParagraphDown,
        DeleteAllRight,
        CutToLineEnd,
        TransposeLetters,
        InsertLineBreak,
        IndentLines,
        OutdentLines,
        MoveLinesUp,
        MoveLinesDown,
        CopyLinesUp,
        CopyLinesDown,
        DuplicateLineOrSelection,
        JoinLines,
        ExpandSelection,
        ShrinkSelection,
        SelectLine,
        AddCursorAbove,
        AddCursorBelow,
        AddNextOccurrence,
        SkipToNextOccurrence,
        SelectAllOccurrences,
        RemoveSecondaryCursors,
        AddCursorsToLineEnds,
        CursorUndo,
        CursorRedo,
        ColumnSelectUp,
        ColumnSelectDown,
        ColumnSelectLeft,
        ColumnSelectRight,
        SelectAllMatches,
        JumpToBracket,
        TransformToUppercase,
        TransformToLowercase,
        TransformToggleCase,
        TransformToTitlecase,
        SortLinesAscending,
        SortLinesDescending,
        RemoveDuplicateLines,
        RemoveBlankLines,
        TrimTrailingWhitespace,
        UnescapeUnicode,
        EscapeUnicode,
        PrettyPrintJson,
        MinifyJson,
        Format,
        FormatSelection,
        FormatSelectionWith,
        Fix,
    ];
    for &action in ACTIONS {
        assert_eq!(
            action.edits_in_diff(),
            expected.contains(&action),
            "{action:?}"
        );
    }
}

#[test]
fn the_tree_gets_plain_letters_and_paging_keys() {
    // 以下按键由文件树自行处理：键入字母、数字跳到对应行，`PageUp`、`PageDown` 翻一屏。
    // `Home`、`End` 在键位表中没有绑定。
    for os in ALL_OS {
        for key in [
            KeyCode::Char('d'),
            KeyCode::Char('7'),
            KeyCode::PageUp,
            KeyCode::PageDown,
        ] {
            assert_eq!(
                runs(os, Mods::NONE, key, Context::Tree),
                None,
                "{os:?} {key:?}"
            );
        }
    }
}

#[test]
fn a_key_taken_by_the_input_method_still_matches_with_ctrl() {
    use winit::keyboard::{
        Key, KeyCode as Code, KeyLocation, ModifiersState, NamedKey, PhysicalKey,
    };

    let stroke = |physical, m| {
        let key = Key::Named(NamedKey::Process);
        Stroke::from_event(&key, "", physical, KeyLocation::Standard, m)
    };
    let comma = PhysicalKey::Code(Code::Comma);

    assert_eq!(
        stroke(comma, ModifiersState::CONTROL),
        Some(Stroke {
            key: KeyCode::Char(','),
            mods: Mods::CTRL,
        })
    );
    assert_eq!(
        stroke(
            PhysicalKey::Code(Code::KeyS),
            ModifiersState::CONTROL | ModifiersState::ALT
        ),
        Some(Stroke {
            key: KeyCode::Char('s'),
            mods: Mods::CTRL | Mods::ALT,
        })
    );
    // 没按 Ctrl 是在打字；不对应字符的键没有快捷键可匹配。
    assert_eq!(stroke(comma, ModifiersState::empty()), None);
    assert_eq!(stroke(comma, ModifiersState::SHIFT), None);
    assert_eq!(
        stroke(PhysicalKey::Code(Code::F1), ModifiersState::CONTROL),
        None
    );
}

/// 非拉丁字母的键盘上，按住 Ctrl、Alt 或 ⌘ 时按键位取美式键盘上的字符，快捷键照常生效；
/// 不按修饰键（打字）时不换，Windows 上按 Ctrl+Alt 时只换字母键，键面已是 ASCII 的不换。
#[test]
fn shortcuts_follow_key_positions_on_non_latin_layouts() {
    use winit::keyboard::{Key, KeyCode as Code, ModifiersState as M, PhysicalKey};

    let base =
        |text: &str, code, m| base_of(&Key::Character(text.into()), PhysicalKey::Code(code), m);
    for m in [M::CONTROL, M::CONTROL | M::SHIFT, M::ALT, M::SUPER] {
        assert_eq!(base("ф", Code::KeyA, m), "a", "{m:?}");
        assert_eq!(base("α", Code::KeyA, m), "a", "{m:?}");
    }
    assert_eq!(base("ф", Code::KeyA, M::empty()), "ф");
    assert_eq!(base("ф", Code::KeyA, M::CONTROL | M::ALT), "a");
    let altgr = if cfg!(windows) { "х" } else { "[" };
    assert_eq!(base("х", Code::BracketLeft, M::CONTROL | M::ALT), altgr);
    // 标点键同样按键位；键面已是 ASCII 的按键面（德文键盘上 Y 键输入的是 z），没有对应字符的
    // 键原样保留。
    assert_eq!(base("х", Code::BracketLeft, M::CONTROL), "[");
    assert_eq!(base("z", Code::KeyY, M::CONTROL), "z");
    assert_eq!(base("é", Code::F1, M::CONTROL), "é");

    let stroke = Stroke::from_event(
        &Key::Character("ф".into()),
        &base("ф", Code::KeyA, M::CONTROL),
        PhysicalKey::Code(Code::KeyA),
        winit::keyboard::KeyLocation::Standard,
        M::CONTROL,
    )
    .unwrap();
    assert!(matches!(
        lookup(&bindings(Os::Windows), stroke, None, Context::Editor),
        Lookup::Run(actions) if actions.contains(&Action::SelectAll)
    ));
}

/// 改过的键整组替换命令在方案中的键，并从其他命令上拿走同一个键；配置中的写法读写一致。
#[test]
fn custom_keys_replace_the_preset_and_take_the_key() {
    let mut map = std::collections::BTreeMap::new();
    map.insert("quickOpen".to_owned(), vec!["cmd+p".to_owned()]);
    map.insert("format".to_owned(), vec![]);
    map.insert("noSuchCommand".to_owned(), vec!["cmd+j".to_owned()]);
    map.insert(
        "save".to_owned(),
        vec!["cmd+s".to_owned(), "cmd+".to_owned()],
    );
    let (custom, problems) = Custom::from_config(&map);
    assert_eq!(problems.len(), 2, "{problems:?}");
    let table = custom.apply(Preset::Idea, Os::Mac);
    let keys = |action| {
        (table.iter())
            .filter(|b| b.action == action)
            .map(|b| b.label(Os::Mac))
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(Action::QuickOpen), ["⌘P"]);
    assert!(keys(Action::Format).is_empty());
    assert_eq!(keys(Action::Save), ["⌘S"]);
    let mut written = map.clone();
    written.remove("noSuchCommand");
    written.insert("save".to_owned(), vec!["cmd+s".to_owned()]);
    assert_eq!(custom.to_config(Os::Mac), written);

    // ⌘D 改给「添加下一处匹配」后，「复制行」不再占用它。
    let mut custom = Custom::default();
    let cmd_d = parse_spec("cmd+d").unwrap();
    custom.set(Action::AddNextOccurrence, vec![cmd_d]);
    let table = custom.apply(Preset::Idea, Os::Mac);
    let found = lookup(&table, cmd_d.0, None, Context::Editor);
    assert_eq!(found, Lookup::Run(vec![Action::AddNextOccurrence]));
    // 两个改过的命令抢同一个键时，只有一个命令得到它；去掉其中一个后另一个得到。
    custom.set(Action::Format, vec![cmd_d]);
    let table = custom.apply(Preset::Idea, Os::Mac);
    let Lookup::Run(found) = lookup(&table, cmd_d.0, None, Context::Editor) else {
        panic!("⌘D 应有命令");
    };
    assert_eq!(found.len(), 1);
    custom.release(found[0], cmd_d);
    let table = custom.apply(Preset::Idea, Os::Mac);
    let other = lookup(&table, cmd_d.0, None, Context::Editor);
    assert!(matches!(other, Lookup::Run(ref a) if a.len() == 1 && a[0] != found[0]));
    custom.reset(Action::Format);
    custom.reset(Action::AddNextOccurrence);
    assert_eq!(custom, Custom::default());
    for (i, action) in ACTIONS.iter().enumerate() {
        assert_eq!(Action::from_id(&action.id()), Some(*action));
        assert!(!ACTIONS[i + 1..].iter().any(|a| a.id() == action.id()));
    }
}

/// macOS 上两套方案按各自编辑器的默认键位绑定 `⌃` 字母键：IDEA 占作其他功能的键不绑定，查找条
/// 等输入框里不生效，其他系统不绑定。
#[test]
fn control_letters_follow_each_editor_on_macos() {
    use Action::*;
    use Preset::{Idea, VsCode};
    let run = |preset: Preset, mods: Mods, c: char, context: Context| {
        let stroke = Stroke {
            key: KeyCode::Char(c),
            mods,
        };
        match lookup(&preset.bindings(Os::Mac), stroke, None, context) {
            Lookup::Run(actions) => actions.first().copied(),
            _ => None,
        }
    };
    let ctrl = Mods::CTRL;
    for (c, vscode, idea) in [
        ('a', Some(CursorLineStart), Some(CursorHome)),
        ('e', Some(CursorLineEnd), Some(CursorEnd)),
        ('f', Some(CursorRight), Some(CursorRight)),
        ('b', Some(CursorLeft), Some(CursorLeft)),
        ('n', Some(CursorDown), Some(CursorDown)),
        ('p', Some(CursorUp), Some(CursorUp)),
        ('d', Some(DeleteRight), None),
        ('h', Some(DeleteLeft), None),
        ('k', Some(DeleteAllRight), Some(CutToLineEnd)),
        ('t', Some(TransposeLetters), None),
        ('o', Some(InsertLineBreak), None),
        ('l', None, Some(ScrollToCenter)),
    ] {
        assert_eq!(
            run(VsCode, ctrl, c, Context::Editor),
            vscode,
            "VS Code ⌃{c}"
        );
        assert_eq!(run(Idea, ctrl, c, Context::Editor), idea, "IDEA ⌃{c}");
        assert_eq!(
            run(VsCode, ctrl, c, Context::Markdown),
            vscode,
            "Markdown ⌃{c}"
        );
        assert_eq!(run(VsCode, ctrl, c, Context::Find), None, "查找条 ⌃{c}");
    }
    assert_eq!(
        run(VsCode, ctrl | Mods::SHIFT, 'a', Context::Editor),
        Some(CursorLineStart)
    );
    let windows = Stroke {
        key: KeyCode::Char('a'),
        mods: ctrl,
    };
    assert_eq!(
        lookup(
            &VsCode.bindings(Os::Windows),
            windows,
            None,
            Context::Editor
        ),
        Lookup::Run(vec![SelectAll])
    );
}

/// 普通文本、预览表格和查找输入各自拥有回车组合键，表格仍继承 Markdown 格式命令。
#[test]
fn insert_line_defaults_are_separate_from_tables_and_find_inputs() {
    assert!(!When::EditorText.overlaps(When::MarkdownTable));
    assert!(!When::EditorText.overlaps(When::FindInput));
    for when in [
        When::Editor,
        When::Markdown,
        When::EditorOrFind,
        When::Global,
    ] {
        assert!(when.covers(Context::MarkdownTable));
    }
    for os in ALL_OS {
        let cmd = if os == Os::Mac {
            Mods::META
        } else {
            Mods::CTRL
        };
        let below = Stroke {
            key: KeyCode::Enter,
            mods: cmd,
        };
        let above = Stroke {
            key: KeyCode::Enter,
            mods: Mods::ALT,
        };
        for preset in Preset::ALL {
            let table = preset.bindings(os);
            for context in [Context::Editor, Context::Markdown] {
                assert_eq!(
                    lookup(&table, below, None, context),
                    Lookup::Run(vec![Action::InsertLineBelow])
                );
                assert_eq!(
                    lookup(&table, above, None, context),
                    Lookup::Run(vec![Action::InsertLineAbove])
                );
            }
            assert_eq!(
                lookup(&table, below, None, Context::MarkdownTable),
                Lookup::Run(vec![Action::MarkdownTableInsertRowBelow])
            );
            assert_eq!(
                lookup(&table, above, None, Context::MarkdownTable),
                Lookup::None
            );
            for context in [Context::Find, Context::Replace] {
                assert_eq!(
                    lookup(&table, above, None, context),
                    Lookup::Run(vec![Action::SelectAllMatches])
                );
            }
            for context in [Context::Other, Context::Terminal] {
                assert_eq!(lookup(&table, below, None, context), Lookup::None);
                assert_eq!(lookup(&table, above, None, context), Lookup::None);
            }
            let bold = Stroke {
                key: KeyCode::Char('b'),
                mods: cmd,
            };
            assert!(
                matches!(lookup(&table, bold, None, Context::MarkdownTable), Lookup::Run(a) if a.first() == Some(&Action::MarkdownBold))
            );
        }
    }
}

/// 两个命令先后自定义同一个键、保存再重载均共存；清除表格绑定不回落为普通插行。
#[test]
fn line_and_table_shortcuts_share_keys_across_customization_and_reload() {
    for os in ALL_OS {
        let mods = if os == Os::Mac {
            Mods::META
        } else {
            Mods::CTRL
        };
        let keys = (
            Stroke {
                key: KeyCode::Enter,
                mods,
            },
            None,
        );
        for preset in Preset::ALL {
            for line in [Action::InsertLineBelow, Action::InsertLineAbove] {
                for order in [
                    [line, Action::MarkdownTableInsertRowBelow],
                    [Action::MarkdownTableInsertRowBelow, line],
                ] {
                    let mut custom = Custom::default();
                    for action in order {
                        custom.set(action, vec![keys]);
                    }
                    let config = custom.to_config(os);
                    assert_eq!(config.len(), 2);
                    let (restored, problems) = Custom::from_config(&config);
                    assert!(problems.is_empty(), "{problems:?}");
                    assert_eq!(restored, custom);
                    let table = restored.apply(preset, os);
                    for context in [Context::Editor, Context::Markdown] {
                        assert_eq!(
                            lookup(&table, keys.0, None, context),
                            Lookup::Run(vec![line])
                        );
                    }
                    assert_eq!(
                        lookup(&table, keys.0, None, Context::MarkdownTable),
                        Lookup::Run(vec![Action::MarkdownTableInsertRowBelow])
                    );
                    custom.set(Action::MarkdownTableInsertRowBelow, Vec::new());
                    let table = custom.apply(preset, os);
                    assert_eq!(
                        lookup(&table, keys.0, None, Context::MarkdownTable),
                        Lookup::None
                    );
                }
            }
        }
    }
}

/// 移除默认键后仍保留受限范围；同一普通编辑范围内的冲突仍按原规则由后者取代。
#[test]
fn unbound_line_actions_keep_their_scope_and_real_conflicts_still_replace() {
    let mut custom = Custom::default();
    for action in [
        Action::InsertLineBelow,
        Action::InsertLineAbove,
        Action::MarkdownTableInsertRowBelow,
    ] {
        custom.set(action, Vec::new());
    }
    let table = custom.apply(Preset::Idea, Os::Windows);
    for (action, expected) in [
        (Action::InsertLineBelow, When::EditorText),
        (Action::InsertLineAbove, When::EditorText),
        (Action::MarkdownTableInsertRowBelow, When::MarkdownTable),
    ] {
        let rows = page::rows(&table, Os::Windows);
        let row = rows
            .iter()
            .flat_map(|(_, rows)| rows)
            .find(|row| row.action() == Some(action))
            .unwrap();
        assert_eq!(row.when, expected);
        assert!(row.keys.is_empty());
        assert_eq!(action.unbound_scope(), expected);
    }
    let keys = parse_spec("alt+enter").unwrap();
    custom.set(Action::InsertLineBelow, vec![keys]);
    custom.set(Action::InsertLineAbove, vec![keys]);
    let table = custom.apply(Preset::Idea, Os::Windows);
    assert_eq!(
        lookup(&table, keys.0, None, Context::Editor),
        Lookup::Run(vec![Action::InsertLineAbove])
    );
    assert_eq!(
        lookup(&table, keys.0, None, Context::Find),
        Lookup::Run(vec![Action::SelectAllMatches])
    );
}
#[test]
fn macos_character_palette_stroke_is_unbound() {
    let stroke = Stroke {
        key: KeyCode::Space,
        mods: Mods::CTRL | Mods::META,
    };
    for preset in Preset::ALL {
        let bindings = preset.bindings(Os::Mac);
        assert!(
            bindings
                .iter()
                .all(|b| b.first != stroke && b.second != Some(stroke))
        );
    }
}

/// 命令枚举新增条目后必须登记，才能由配置 ID、快捷键设置和命令面板访问。
#[test]
fn every_declared_command_is_registered() {
    let declaration = include_str!("action.rs")
        .split_once("pub enum Action {")
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    let declared: Vec<_> = declaration
        .lines()
        .filter_map(|line| line.trim().strip_suffix(','))
        .filter(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    assert_eq!(declared.len(), ACTIONS.len());
    for name in declared {
        assert!(
            ACTIONS.iter().any(|action| format!("{action:?}") == name),
            "{name}"
        );
    }
}

#[test]
fn additional_commands_are_unbound_and_keep_their_custom_scope() {
    for os in ALL_OS {
        for preset in Preset::ALL {
            for (action, context) in [
                (Action::NewEditorTerminal, Context::Editor),
                (Action::CloseTabsLeft, Context::Editor),
                (Action::CloseTabsRight, Context::Editor),
                (Action::CloseSavedTabs, Context::Editor),
                (Action::TogglePinTab, Context::Editor),
                (Action::NewFolder, Context::Tree),
                (Action::RefreshTree, Context::Tree),
                (Action::CollapseTree, Context::Tree),
                (Action::CompareSelectedFiles, Context::Tree),
                (Action::OpenWithDefaultApp, Context::Editor),
                (Action::LspLog, Context::Editor),
                (Action::LspProblems, Context::Editor),
                (Action::CloseOtherTerminals, Context::Terminal),
            ] {
                assert!(!preset.bindings(os).iter().any(|b| b.action == action));
                assert!(
                    rows(&preset.bindings(os), os)
                        .iter()
                        .flat_map(|(_, rows)| rows)
                        .any(|row| row.action() == Some(action) && row.keys.is_empty())
                );
                let stroke = Stroke {
                    key: KeyCode::F(12),
                    mods: Mods::CTRL | Mods::ALT,
                };
                let mut custom = Custom::default();
                custom.set(action, vec![(stroke, None)]);
                let (reloaded, problems) = Custom::from_config(&custom.to_config(os));
                assert!(problems.is_empty());
                let table = reloaded.apply(preset, os);
                assert_eq!(
                    lookup(&table, stroke, None, context),
                    Lookup::Run(vec![action])
                );
                if matches!(context, Context::Tree | Context::Terminal) {
                    assert!(!matches!(lookup(&table, stroke, None, Context::Editor),
                        Lookup::Run(actions) if actions.contains(&action)));
                }
            }
        }
    }
    let row = Row {
        id: RowId::Action(Action::ShowCommands),
        title: None,
        when: When::Global,
        keys: Vec::new(),
    };
    for query in ["命令面板", "Command Palette", "command palette"] {
        assert!(row_matches(&row, query, Os::Windows, false));
        assert!(!row_matches(&row, query, Os::Windows, true));
    }
}

#[test]
fn common_commands_are_searchable_by_familiar_names() {
    for (action, aliases) in [
        (Action::QuickOpen, &["快速打开", "Quick Open"][..]),
        (Action::Settings, &["首选项", "Preferences"][..]),
        (Action::KeyboardShortcuts, &["热键", "Keybindings"][..]),
        (Action::FindInFiles, &["全局搜索", "Project Search"][..]),
    ] {
        let row = Row {
            id: RowId::Action(action),
            title: None,
            when: When::Global,
            keys: Vec::new(),
        };
        for alias in aliases {
            assert!(row_matches(&row, alias, Os::Windows, false));
        }
    }
}

#[test]
fn shortcut_search_accepts_equivalent_modifier_orders_and_chords() {
    for os in [Os::Mac, Os::Windows, Os::Linux] {
        let (spec, reordered) = if os == Os::Mac {
            ("cmd+shift+p", "Shift+Command+P")
        } else {
            ("ctrl+shift+p", "Shift+Control+P")
        };
        let (first, _) = parse_spec(spec).unwrap();
        let row = Row {
            id: RowId::Action(Action::ShowCommands),
            title: None,
            when: When::Global,
            keys: vec![first.label(os)],
        };
        assert!(row_matches(&row, reordered, os, false));
        assert!(!row_matches(&row, "ctrl+alt+p", os, false));
        assert!(row_matches(&row, "shift", os, false));
        assert!(row_matches(&row, &first.label(os), os, true));

        let (first, second) = parse_spec("ctrl+shift+k ctrl+alt+s").unwrap();
        let row = Row {
            id: RowId::Action(Action::KeyboardShortcuts),
            title: None,
            when: When::Global,
            keys: vec![format!("{} {}", first.label(os), second.unwrap().label(os))],
        };
        assert!(row_matches(&row, "shift+ctrl+k alt+ctrl+s", os, false));
        assert!(row_matches(&row, "shift+ctrl+k", os, false));
        assert!(!row_matches(&row, "shift+ctrl+k alt+ctrl+x", os, false));
    }
}

#[test]
fn plugin_targets_in_shortcuts_parse_and_stay_as_written() {
    let plugin = |id| match parse_target(id) {
        Target::Plugin(target) => Some((target.kind, target.owned_by("acme.keys"))),
        _ => None,
    };
    let command = Some((PluginTargetKind::Command, true));
    assert_eq!(plugin("acme.keys.build"), command);
    // 命令标识不含点号，最后一个点号之前都是插件标识。
    assert_eq!(
        plugin("acme.keys.build.release"),
        Some((PluginTargetKind::Command, false))
    );
    let snippet = Some((PluginTargetKind::Snippet, true));
    assert_eq!(plugin("snippet:acme.keys.Bold Wrap"), snippet);
    assert_eq!(
        plugin("dialog:acme.keys.main"),
        Some((PluginTargetKind::Dialog, true))
    );
    assert_eq!(
        plugin("dialog:other.main"),
        Some((PluginTargetKind::Dialog, false))
    );
    assert_eq!(parse_target("quickOpen"), Target::Action(Action::QuickOpen));
    assert_eq!(parse_target("noSuchCommand"), Target::Unknown);
    for bad in [
        "Acme.Build",
        "acme.",
        "snippet:acme",
        "dialog:acme.Main",
        "snippet:.x",
    ] {
        assert_eq!(parse_target(bad), Target::Malformed, "{bad}");
    }

    let mut map = std::collections::BTreeMap::new();
    map.insert("acme.keys.build".to_owned(), vec!["Ctrl+Alt+B".to_owned()]);
    map.insert(
        "snippet:acme.keys.wrap".to_owned(),
        vec!["nonsense".to_owned()],
    );
    map.insert("dialog:acme.keys.main".to_owned(), vec![]);
    map.insert("Acme.Build".to_owned(), vec!["cmd+j".to_owned()]);
    let (mut custom, problems) = Custom::from_config(&map);
    assert_eq!(problems.len(), 2, "{problems:?}");
    let preset = Custom::default().apply(Preset::Idea, Os::Mac);
    assert_eq!(custom.apply(Preset::Idea, Os::Mac), preset);
    custom.set(Action::Format, vec![]);
    let mut written = map.clone();
    written.remove("Acme.Build");
    written.insert("format".to_owned(), vec![]);
    assert_eq!(custom.to_config(Os::Mac), written);
    let b = parse_spec("ctrl+alt+b").unwrap();
    custom.release_plugin("acme.keys.build", b, Os::Mac);
    custom.set_plugin("dialog:acme.keys.main", &[b], Os::Mac);
    custom.reset_plugin("snippet:acme.keys.wrap");
    let written = custom.to_config(Os::Mac);
    assert_eq!(written["acme.keys.build"], Vec::<String>::new());
    assert_eq!(written["dialog:acme.keys.main"], ["ctrl+alt+b"]);
    assert!(!written.contains_key("snippet:acme.keys.wrap"));
}

#[test]
fn vscode_linux_navigation_and_f13_to_f24_parse_roundtrip() {
    let bindings_of = |all: &[Binding], action: Action| -> Vec<(Stroke, Option<Stroke>)> {
        all.iter()
            .filter(|b| b.action == action)
            .map(|b| (b.first, b.second))
            .collect()
    };
    let linux = Custom::default().apply(Preset::VsCode, Os::Linux);
    assert_eq!(
        bindings_of(&linux, Action::GoBack),
        vec![
            parse_spec("alt+left").unwrap(),
            parse_spec("ctrl+alt+-").unwrap(),
            (
                Stroke {
                    key: KeyCode::MouseBack,
                    mods: Mods::NONE,
                },
                None
            ),
        ]
    );
    assert_eq!(
        bindings_of(&linux, Action::GoForward),
        vec![
            parse_spec("alt+right").unwrap(),
            parse_spec("ctrl+shift+-").unwrap(),
            (
                Stroke {
                    key: KeyCode::MouseForward,
                    mods: Mods::NONE,
                },
                None
            ),
        ]
    );
    let mac_vs = Custom::default().apply(Preset::VsCode, Os::Mac);
    assert_eq!(
        bindings_of(&mac_vs, Action::ToggleBlockComment),
        vec![parse_spec("shift+alt+a").unwrap()]
    );
    assert_eq!(
        bindings_of(&mac_vs, Action::ToggleTerminalPanel),
        vec![parse_spec("cmd+j").unwrap()]
    );
    let win_vs = Custom::default().apply(Preset::VsCode, Os::Windows);
    assert_eq!(
        bindings_of(&win_vs, Action::ToggleBlockComment),
        vec![parse_spec("shift+alt+a").unwrap()]
    );
    assert_eq!(
        bindings_of(&linux, Action::ToggleBlockComment),
        vec![parse_spec("ctrl+shift+a").unwrap()]
    );
    for n in 13..=24 {
        let spec = format!("ctrl+f{n}");
        let binding = parse_spec(&spec).unwrap_or_else(|| panic!("failed to parse {spec}"));
        assert_eq!(binding_spec(binding.0, binding.1, Os::Linux), spec);
    }
}

#[test]
fn jetbrains_import_supports_multi_profile_standalone_xml_and_skipped_list() {
    let bindings_of = |all: &[Binding], action: Action| -> Vec<(Stroke, Option<Stroke>)> {
        all.iter()
            .filter(|b| b.action == action)
            .map(|b| (b.first, b.second))
            .collect()
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("IntelliJIdea2025.3");
    let options = root.join("options");
    let keymaps = root.join("keymaps");
    std::fs::create_dir_all(&options).unwrap();
    std::fs::create_dir_all(&keymaps).unwrap();
    std::fs::write(
        options.join("keymap.xml"),
        r#"<application><component name="KeymapManager"><active_keymap name="Beta" /></component></application>"#,
    )
    .unwrap();
    std::fs::write(
        keymaps.join("Alpha.xml"),
        r#"<keymap version="1" name="Alpha" parent="$default">
            <action id="RenameElement"><keyboard-shortcut first-keystroke="ctrl alt r" /></action>
            <action id="Unknown.CustomAction"><keyboard-shortcut first-keystroke="ctrl alt k" /></action>
        </keymap>"#,
    )
    .unwrap();
    std::fs::write(
        keymaps.join("Beta.xml"),
        r#"<keymap version="1" name="Beta" parent="VSCode">
            <action id="GotoTypeDeclaration"><keyboard-shortcut first-keystroke="F13" /></action>
        </keymap>"#,
    )
    .unwrap();

    // Standalone XML file import resolves shared non-overlapping actions and records exact skipped IDs.
    let imported = import::read_file(&keymaps.join("Alpha.xml"), Os::Linux).unwrap();
    assert_eq!(imported.preset, Preset::Idea);
    assert_eq!(imported.skipped, vec!["Unknown.CustomAction"]);
    let applied = imported.custom.apply(imported.preset, Os::Linux);
    let expected = parse_spec("ctrl+alt+r").unwrap();
    assert_eq!(bindings_of(&applied, Action::RenameFile), vec![expected]);
    assert_eq!(bindings_of(&applied, Action::LspRename), vec![expected]);

    // Standalone VS Code keybindings.json import also works through the unified file importer.
    let vs_file = dir.path().join("keybindings.json");
    std::fs::write(
        &vs_file,
        r#"[
            { "key": "ctrl+alt+p", "command": "workbench.action.quickOpen" },
            { "key": "ctrl+alt+u", "command": "unknown.custom.command" }
        ]"#,
    )
    .unwrap();
    let imported = import::read_file(&vs_file, Os::Linux).unwrap();
    assert_eq!(imported.preset, Preset::VsCode);
    assert_eq!(imported.skipped, vec!["unknown.custom.command"]);
    let applied = imported.custom.apply(imported.preset, Os::Linux);
    assert!(bindings_of(&applied, Action::QuickOpen).contains(&parse_spec("ctrl+alt+p").unwrap()));

    // Profile selection reads the chosen profile and F13 binding.
    let beta = import::Source {
        kind: import::Editor::Idea,
        name: "IntelliJ IDEA 2025.3 · Beta".into(),
        dir: root,
        profile: Some("Beta".into()),
    };
    let imported = import::read(&beta, Os::Linux).unwrap();
    assert_eq!(imported.preset, Preset::VsCode);
    assert!(imported.skipped.is_empty());
    let applied = imported.custom.apply(imported.preset, Os::Linux);
    assert_eq!(
        bindings_of(&applied, Action::GoToTypeDefinition),
        vec![parse_spec("f13").unwrap()]
    );
}

#[test]
fn global_find_in_files_reaches_terminal_while_editor_find_does_not() {
    let table = Custom::default().apply(Preset::Idea, Os::Mac);
    let lookup_mac = |spec: &str| {
        let (first, second) = parse_spec(spec).unwrap();
        assert!(second.is_none());
        lookup(&table, first, None, Context::Terminal)
    };
    assert_eq!(
        lookup_mac("shift+cmd+f"),
        Lookup::Run(vec![Action::FindInFiles])
    );
    assert_eq!(
        lookup_mac("shift+cmd+r"),
        Lookup::Run(vec![Action::ReplaceInFiles])
    );
    assert!(!Action::Replace.reaches_terminal());
    assert!(Action::OpenSearchDialog.reaches_terminal());
}

/// 回归 #1796：严格包含的作用域（如文件树 `FindInFolder` 与全局 `FindInFiles`）绑定到同一个键时
/// 应共存并按窄范围优先匹配；同作用域冲突与挡住组合键的宽范围单键仍按让位处理。
#[test]
fn narrower_scope_coexists_with_global_while_same_scope_yields() {
    let key = parse_spec("ctrl+shift+f").unwrap();
    let mut custom = Custom::default();
    custom.set(Action::FindInFolder, vec![key]);
    custom.set(Action::FindInFiles, vec![key]);
    let table = custom.apply(Preset::VsCode, Os::Windows);

    assert_eq!(
        lookup(&table, key.0, None, Context::Tree),
        Lookup::Run(vec![Action::FindInFolder, Action::FindInFiles])
    );
    assert_eq!(
        lookup(&table, key.0, None, Context::Editor),
        Lookup::Run(vec![Action::FindInFiles])
    );

    // 仅自定义窄范围时，不删掉宽范围的同一键。
    let mut tree_only = Custom::default();
    tree_only.set(Action::FindInFolder, vec![key]);
    let table = tree_only.apply(Preset::VsCode, Os::Windows);
    assert_eq!(
        lookup(&table, key.0, None, Context::Tree),
        Lookup::Run(vec![Action::FindInFolder, Action::FindInFiles])
    );
    assert_eq!(
        lookup(&table, key.0, None, Context::Editor),
        Lookup::Run(vec![Action::FindInFiles])
    );

    // 同作用域冲突仍让位：全局 `FindInFiles` 占用全局 `CommandPalette` 的键时，后者让出。
    let palette_key = parse_spec("ctrl+shift+p").unwrap();
    let mut same_scope = Custom::default();
    same_scope.set(Action::FindInFiles, vec![palette_key]);
    let table = same_scope.apply(Preset::VsCode, Os::Windows);
    assert_eq!(
        lookup(&table, palette_key.0, None, Context::Editor),
        Lookup::Run(vec![Action::FindInFiles])
    );

    // 宽范围单键与窄范围两段组合键（非终端）双向冲突；窄范围单键与宽范围组合键可共存。
    let single = parse_spec("ctrl+k").unwrap();
    let chord = parse_spec("ctrl+k ctrl+f").unwrap();
    assert!(conflicts((single, When::Global), (chord, When::Tree)));
    assert!(conflicts((chord, When::Tree), (single, When::Global)));
    assert!(!conflicts((single, When::Tree), (chord, When::Global)));
    assert!(!conflicts((single, When::Global), (chord, When::Terminal)));

    // 清空绑定后重新查询生效范围时，`FindInFolder` 仍保持 `When::Tree`，不会误退回 `Global`。
    assert_eq!(
        action_scopes(Action::FindInFolder, Preset::VsCode, Os::Windows),
        vec![When::Tree]
    );
    assert_eq!(Action::FindInFolder.unbound_scope(), When::Tree);

    // 没有预设快捷键的编辑区导航命令自定义绑定后应保持 `When::Editor`，
    // 这样才能正确与同范围的预设快捷键（如 `GoToImplementation` 的 ⌘F12）互斥替换。
    assert_eq!(Action::GoToDefinitionBeside.unbound_scope(), When::Editor);
    assert_eq!(Action::OpenLink.unbound_scope(), When::Editor);
    assert_eq!(
        action_scopes(Action::GoToDefinitionBeside, Preset::VsCode, Os::Mac),
        vec![When::Editor]
    );
    assert_eq!(
        action_scopes(Action::OpenLink, Preset::VsCode, Os::Mac),
        vec![When::Editor]
    );
}
