//! 表格快捷键通过设置保存、按键分派和撤销历史执行，不绕过用户绑定。

use super::*;
use crate::app::input::keyboard::EditorKey;
use crate::app::snapshot::editor::navigation::press;
use crate::keymap::{Action, KeyCode, Mods, Preset, Stroke};
use winit::keyboard::{Key, ModifiersState, NamedKey};

const SOURCE: &str = "前文\n\n| A | B | C |\n|---|---|---|\n| 甲 | 乙 | 丙 |\n| 丁 | 中间 | 己 |\n| 庚 | 辛 | 壬 |\n\n后文\n";
const ACTIONS: [(Action, char); 7] = [
    (Action::MarkdownTableInsertRowAbove, '1'),
    (Action::MarkdownTableInsertRowBelow, '2'),
    (Action::MarkdownTableInsertColumnLeft, '3'),
    (Action::MarkdownTableInsertColumnRight, '4'),
    (Action::MarkdownTableDeleteRow, '5'),
    (Action::MarkdownTableDeleteColumn, '6'),
    (Action::MarkdownTableDelete, '7'),
];

fn command() -> Mods {
    Mods::from_winit(command_modifiers())
}

fn custom_key(key: char) -> Stroke {
    Stroke {
        key: KeyCode::Char(key),
        mods: command() | Mods::ALT | Mods::SHIFT,
    }
}

/// 按真实输入顺序先查快捷键，再把未消费的按键交给编辑器，并保留修饰键。
fn press_key(app: &mut App, stroke: Stroke) -> bool {
    let key = match stroke.key {
        KeyCode::Enter => Key::Named(NamedKey::Enter),
        KeyCode::Backspace => Key::Named(NamedKey::Backspace),
        KeyCode::Char(c) => Key::Character(c.to_string().into()),
        other => panic!("本测试没有使用 {other:?}"),
    };
    let held = app.pointer.modifiers;
    let mut modifiers = ModifiersState::empty();
    for (bit, flag) in [
        (Mods::CTRL, ModifiersState::CONTROL),
        (Mods::META, ModifiersState::SUPER),
        (Mods::SHIFT, ModifiersState::SHIFT),
        (Mods::ALT, ModifiersState::ALT),
    ] {
        if stroke.mods.has(bit) {
            modifiers |= flag;
        }
    }
    app.pointer.modifiers = modifiers;
    let handled = app.on_shortcut(stroke);
    if !handled {
        app.on_key_editor(
            &EditorKey {
                key: &key,
                text: None,
                repeat: false,
            },
            stroke.mods.has(command()),
        );
    }
    app.pointer.modifiers = held;
    handled
}

/// 从设置页的编辑、移除和保存入口更改绑定；`None` 表示清空，而不是恢复默认。
fn save_binding(app: &mut App, action: Action, key: Option<Stroke>) {
    app.open_settings();
    app.settings_show_page(SettingsPage::Keys);
    assert!(
        app.keys_layout()
            .rows()
            .any(|(_, row)| row.action() == Some(action))
    );
    app.click_keys_part(SettingsPart::KeyRow(crate::keymap::RowId::Action(action)));
    while !app.settings.key_edit.as_ref().unwrap().keys.is_empty() {
        app.click_keys_part(SettingsPart::KeyRemove(0));
    }
    if let Some(key) = key {
        app.key_edit_stroke(key);
    }
    app.click_keys_part(SettingsPart::KeySave);
    assert!(app.settings.key_edit.is_none());
    assert_eq!(
        app.current_keys(action),
        key.map(|k| (k, None)).into_iter().collect::<Vec<_>>()
    );
    app.close_settings();
    assert_eq!(app.focus, Focus::Editor);
    settle(app);
}

/// 同时验证表格仍是排版项，以及独立于源码编辑算法的实际行列数。
fn shape(app: &App) -> Option<(usize, usize)> {
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Preview
    );
    let tables: Vec<_> = app
        .preview
        .markdown
        .layout
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .flat_map(|entry| entry.block.items.iter())
        .filter_map(|item| match item {
            winc_typeset::Item::Table { rows, cols, .. } => Some((rows.len(), cols.len())),
            _ => None,
        })
        .collect();
    assert!(tables.len() <= 1);
    let shown = crate::app::preview::markdown::laid::full_text(app).unwrap();
    assert!(!shown.contains("|---|"), "表格不应显示为原文：{shown}");
    tables.first().copied()
}

#[test]
fn all_table_actions_saved_in_settings_edit_and_restore_rendered_cells() {
    for ending in ["\n", "\r\n"] {
        for (action, key) in ACTIONS {
            use_vscode_keys();
            let original = SOURCE.replace('\n', ending);
            let (mut app, dir) = live_doc("md-table-custom-history", &original);
            app.config.keymap = Some("vscode".into());
            put_caret(&mut app, "中间", true);
            let before = app.editor.active().unwrap().selection;
            let key = custom_key(key);
            save_binding(&mut app, action, Some(key));
            assert!(press_key(&mut app, key));
            settle(&mut app);
            let changed = doc_text(&app);
            let after = app.editor.active().unwrap().selection;
            assert_ne!(changed, original);
            assert!(!changed.contains("\r\r\n"));
            let expected = match action {
                Action::MarkdownTableInsertRowAbove => {
                    let target = format!("| | |  |  |{ending}| 丁 | 中间 | 己 |");
                    assert!(with_caret(&app).contains(&target));
                    Some((5, 3))
                }
                Action::MarkdownTableInsertRowBelow => {
                    let target = format!("| 丁 | 中间 | 己 |{ending}| | |  |  |");
                    assert!(with_caret(&app).contains(&target));
                    Some((5, 3))
                }
                Action::MarkdownTableInsertColumnLeft => {
                    assert!(with_caret(&app).contains("| A | | | B | C |"));
                    Some((4, 4))
                }
                Action::MarkdownTableInsertColumnRight => {
                    assert!(with_caret(&app).contains("| A | B | | | C |"));
                    Some((4, 4))
                }
                Action::MarkdownTableDeleteRow => Some((3, 3)),
                Action::MarkdownTableDeleteColumn => Some((4, 2)),
                Action::MarkdownTableDelete => None,
                _ => unreachable!(),
            };
            assert_eq!(shape(&app), expected, "{action:?}");
            assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
            settle(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().selection, before);
            assert_eq!(shape(&app), Some((4, 3)));
            assert!(press(&mut app, &["cmd", "shift"], KeyCode::Char('z')));
            settle(&mut app);
            assert_eq!(doc_text(&app), changed);
            assert_eq!(app.editor.active().unwrap().selection, after);
            assert_eq!(shape(&app), expected);
            assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
            settle(&mut app);
            save_binding(&mut app, action, None);
            let before = app.editor.active().unwrap().selection;
            assert!(!press_key(&mut app, key));
            settle(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().selection, before);
            assert_eq!(shape(&app), Some((4, 3)));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn table_menu_insertions_preserve_a_quote_and_focus_the_first_new_cell() {
    use crate::app::input::context_menu::MenuCommand;

    let source = "> | 甲 | 乙 |\n> |---|---|\n> | 丙 | 丁 |\n";
    let (mut app, dir) = live_doc("md-quoted-table-insert", source);
    for (op, expected, dimensions) in [
        (
            "column-left",
            "> | 甲 | | | 乙 |\n> |---|---|---|\n> | 丙 |  | 丁 |\n",
            (2, 3),
        ),
        (
            "row-above",
            "> | 甲 | 乙 |\n> |---|---|\n> | | |  |\n> | 丙 | 丁 |\n",
            (3, 2),
        ),
    ] {
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let point = point_of(&app, shown[..shown.find('丁').unwrap()].chars().count());
        right_click(&mut app, point);
        app.run_menu_command(MenuCommand::Table(op));
        settle(&mut app);
        assert_eq!(with_caret(&app), expected);
        assert_eq!(shape(&app), Some(dimensions));
        app.run(winc_editor::Command::Undo);
        settle(&mut app);
        assert_eq!(doc_text(&app), source);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn default_table_shortcuts_work_in_both_presets_and_do_not_fall_through_on_headers() {
    for preset in [Preset::Idea, Preset::VsCode] {
        crate::keymap::install(preset, &Default::default());
        let (mut app, dir) = live_doc("md-table-default-keys", SOURCE);
        put_caret(&mut app, "中间", true);
        assert!(press_key(
            &mut app,
            Stroke {
                key: KeyCode::Enter,
                mods: command()
            }
        ));
        settle(&mut app);
        assert_eq!(shape(&app), Some((5, 3)));
        assert!(press_key(
            &mut app,
            Stroke {
                key: KeyCode::Backspace,
                mods: command() | Mods::SHIFT
            }
        ));
        settle(&mut app);
        assert_eq!(doc_text(&app), SOURCE);
        assert_eq!(shape(&app), Some((4, 3)));
        put_caret(&mut app, "B", true);
        let selection = app.editor.active().unwrap().selection;
        assert!(press_key(
            &mut app,
            Stroke {
                key: KeyCode::Backspace,
                mods: command() | Mods::SHIFT
            }
        ));
        settle(&mut app);
        assert_eq!(
            doc_text(&app),
            SOURCE,
            "不能删表头时应消费快捷键，不能落到普通删除"
        );
        assert_eq!(app.editor.active().unwrap().selection, selection);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn changing_or_clearing_table_bindings_disables_the_old_table_shortcuts() {
    for rebound in [false, true] {
        use_vscode_keys();
        let (mut app, dir) = live_doc("md-table-old-keys", SOURCE);
        app.config.keymap = Some("vscode".into());
        put_caret(&mut app, "中间", true);
        for (action, key) in [
            (Action::MarkdownTableInsertRowBelow, '2'),
            (Action::MarkdownTableDeleteRow, '5'),
        ] {
            save_binding(&mut app, action, rebound.then(|| custom_key(key)));
        }
        let before = app.editor.active().unwrap().selection;
        assert!(!press_key(
            &mut app,
            Stroke {
                key: KeyCode::Enter,
                mods: command()
            }
        ));
        settle(&mut app);
        assert_eq!(doc_text(&app), SOURCE);
        assert_eq!(app.editor.active().unwrap().selection, before);
        assert!(!press_key(
            &mut app,
            Stroke {
                key: KeyCode::Backspace,
                mods: command() | Mods::SHIFT
            }
        ));
        settle(&mut app);
        // 按词退格仍属普通编辑；解绑只应禁用删除整行，不应吞掉编辑器原有行为。
        assert_eq!(doc_text(&app).lines().count(), SOURCE.lines().count());
        assert!(doc_text(&app).contains("| 丁 |"));
        assert!(doc_text(&app).contains("| 己 |"));
        assert_eq!(shape(&app), Some((4, 3)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn custom_table_shortcuts_require_an_editable_preview_table() {
    use_vscode_keys();
    let (mut app, dir) = live_doc("md-table-key-scope", SOURCE);
    app.config.keymap = Some("vscode".into());
    put_caret(&mut app, "中间", true);
    for (action, key) in ACTIONS {
        save_binding(&mut app, action, Some(custom_key(key)));
    }
    let inactive = |app: &mut App| {
        let before = doc_text(app);
        let selection = app.editor.active().unwrap().selection;
        for (action, key) in ACTIONS {
            assert!(!app.action_available(action), "{action:?}");
            assert!(!press_key(app, custom_key(key)), "{action:?}");
            assert_eq!(doc_text(app), before);
            assert_eq!(app.editor.active().unwrap().selection, selection);
        }
    };
    for mode in [PreviewMode::Source, PreviewMode::Split] {
        app.set_preview_mode(mode);
        settle(&mut app);
        inactive(&mut app);
    }
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    app.editor.active_mut().unwrap().readonly = true;
    inactive(&mut app);
    app.editor.active_mut().unwrap().readonly = false;
    app.editor.active_mut().unwrap().set_locked(true);
    inactive(&mut app);
    app.editor.active_mut().unwrap().set_locked(false);
    put_caret(&mut app, "前文", true);
    inactive(&mut app);
    let path = dir.join("plain.txt");
    std::fs::write(&path, SOURCE).unwrap();
    app.open_path(&path);
    settle(&mut app);
    inactive(&mut app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn table_bindings_preserve_command_enter_in_fenced_blocks_and_tasks() {
    for cleared in [false, true] {
        for (source, needle) in [
            ("```rust\ncode\n```\n", "code"),
            ("$$\nx + y\n$$\n", "x + y"),
            ("- [ ] task\n", "task"),
        ] {
            use_vscode_keys();
            let (mut app, dir) = live_doc("md-table-key-fallback", source);
            app.config.keymap = Some("vscode".into());
            put_caret(&mut app, needle, true);
            if cleared {
                save_binding(&mut app, Action::MarkdownTableInsertRowBelow, None);
            }
            assert!(!press_key(
                &mut app,
                Stroke {
                    key: KeyCode::Enter,
                    mods: command()
                }
            ));
            settle(&mut app);
            if needle == "task" {
                assert_eq!(doc_text(&app), "- [x] task\n");
            } else {
                assert!(doc_text(&app).starts_with(source.trim_end()));
                assert_eq!(doc_text(&app).len(), source.len() + 2);
                assert!(app.live_caret_source().unwrap() > source.trim_end().len());
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn table_and_text_insertions_share_a_saved_key_in_either_order_and_after_reload() {
    let actions = [Action::InsertLineBelow, Action::MarkdownTableInsertRowBelow];
    let key = Stroke {
        key: KeyCode::Enter,
        mods: command(),
    };
    for table_first in [false, true] {
        use_vscode_keys();
        let (mut app, dir) = live_doc("md-table-shared-insert-key", SOURCE);
        app.config.keymap = Some("vscode".into());
        let config_path = dir.join("config.json");
        app.store.config_path = Some(config_path.clone());
        // 先移除默认键，覆盖没有有效绑定时恢复命令范围的路径。
        for action in actions {
            save_binding(&mut app, action, None);
        }
        let order = if table_first {
            [actions[1], actions[0]]
        } else {
            actions
        };
        for action in order {
            app.open_settings();
            app.settings_show_page(SettingsPage::Keys);
            app.click_keys_part(SettingsPart::KeyRow(crate::keymap::RowId::Action(action)));
            app.key_edit_stroke(key);
            assert!(
                app.settings
                    .key_edit
                    .as_ref()
                    .unwrap()
                    .matches(&winc_keymap::current())
                    .conflicts
                    .is_empty()
            );
            app.click_keys_part(SettingsPart::KeySave);
            assert!(app.settings.key_edit.is_none());
            app.close_settings();
            settle(&mut app);
        }
        let spec = vec![crate::keymap::binding_spec(
            key,
            None,
            crate::keymap::Os::CURRENT,
        )];
        for action in actions {
            assert_eq!(app.current_keys(action), [(key, None)]);
            assert_eq!(app.config.shortcuts.get(&action.id()), Some(&spec));
        }

        for reload in [false, true] {
            if reload {
                let (config, problems) = Config::load_from(&config_path);
                assert!(problems.is_empty(), "{problems:?}");
                for action in actions {
                    assert_eq!(config.shortcuts.get(&action.id()), Some(&spec));
                }
                // 先丢掉运行中的键位，确保行为来自磁盘保存的配置。
                crate::keymap::install(Preset::Idea, &Default::default());
                assert!(crate::keymap::install_from(&config).is_empty());
                app.config = config;
            }

            put_caret(&mut app, "中间", true);
            let before = app.editor.active().unwrap().selection;
            assert!(press_key(&mut app, key));
            settle(&mut app);
            assert_eq!(shape(&app), Some((5, 3)));
            assert_eq!(doc_text(&app).lines().count(), SOURCE.lines().count() + 1);
            assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
            settle(&mut app);
            assert_eq!(doc_text(&app), SOURCE);
            assert_eq!(app.editor.active().unwrap().selection, before);

            put_caret(&mut app, "后文", true);
            assert!(press_key(&mut app, key));
            settle(&mut app);
            assert_eq!(doc_text(&app), format!("{SOURCE}\n"));
            assert_eq!(shape(&app), Some((4, 3)));
            assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
            settle(&mut app);
            assert_eq!(doc_text(&app), SOURCE);
        }

        // 表格命令解绑后，普通插行仍存在，但不能在单元格内插入裸换行。
        save_binding(&mut app, Action::MarkdownTableInsertRowBelow, None);
        assert_eq!(app.current_keys(Action::InsertLineBelow), [(key, None)]);
        put_caret(&mut app, "中间", true);
        let before = app.editor.active().unwrap().selection;
        assert!(!press_key(&mut app, key));
        settle(&mut app);
        assert_eq!(doc_text(&app), SOURCE);
        assert_eq!(app.editor.active().unwrap().selection, before);
        assert_eq!(shape(&app), Some((4, 3)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
