//! 文件树中的 Vim 按键：按 netrw 的约定新建文件和目录、重命名、删除，以及在目录中查找。

use super::*;
use winc_editor::EntryKind;

/// 选中文件树中名为 `name` 的一行，焦点移到文件树。
fn select(app: &mut App, name: &str) {
    let ws = app.editor.workspace.as_mut().unwrap();
    let row = ws.rows().iter().position(|row| row.name == name).unwrap();
    ws.select(Some(row));
    app.focus = Focus::Tree;
}

#[test]
fn the_file_tree_creates_renames_and_deletes_with_netrw_keys() {
    let (mut app, dir) = vim_app("vim-tree-keys", "one\n");
    app.show_files();
    paint(&mut app);
    let key = |c: &str| Key::Character(c.into());

    // `%` `d` 在选中的行所在的目录中新建文件、目录。
    for (typed, kind) in [("%", EntryKind::File), ("d", EntryKind::Dir)] {
        select(&mut app, "vim.txt");
        assert!(app.vim_list_key(&key(typed), typed), "{typed}");
        let input = app.panels.name_input.take().expect("开始输入名字");
        assert_eq!(
            (input.kind, input.rename.is_none()),
            (kind, true),
            "{typed}"
        );
    }

    // `R` 重命名选中的项。
    select(&mut app, "vim.txt");
    assert!(app.vim_list_key(&key("R"), "R"));
    let input = app.panels.name_input.take().expect("开始重命名");
    assert!(
        input
            .rename
            .is_some_and(|(path, _)| path.ends_with("vim.txt"))
    );

    // `/` 在选中的目录中查找；`Ctrl-D` 是翻页，不作为文件操作。
    select(&mut app, "vim.txt");
    assert!(app.vim_list_key(&key("/"), "/"));
    assert_ne!(app.focus, Focus::Tree);
    select(&mut app, "vim.txt");
    app.pointer.modifiers = ModifiersState::CONTROL;
    assert!(app.vim_list_key(&key("d"), "d"));
    assert!(app.panels.name_input.is_none());
    app.pointer.modifiers = ModifiersState::empty();

    // `D` 删除选中的项（测试中没有窗口，不弹出确认框）。
    select(&mut app, "vim.txt");
    assert!(app.vim_list_key(&key("D"), "D"));
    assert!(!dir.join("vim.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
