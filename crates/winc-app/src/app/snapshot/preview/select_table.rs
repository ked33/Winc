//! 可编辑 Markdown 表格的分级全选。

use super::*;
use crate::app::input::context_menu::MenuCommand;
use crate::keymap::{Action, KeyCode, Mods, Stroke};

fn select_all(app: &mut App) {
    assert!(app.on_shortcut(Stroke {
        key: KeyCode::Char('a'),
        mods: Mods::from_winit(command_modifiers()),
    }));
}

fn selected(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    doc.text_range(doc.selection.from(), doc.selection.to())
        .unwrap()
}

fn assert_rendered(app: &App) {
    let grid = crate::view::preview::markdown::tests::table_cells(app);
    assert_eq!(grid.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
}

#[test]
fn select_all_expands_from_cell_to_table_to_document() {
    let table = "| 左列 | 右列 |\r\n|---|---|\r\n| **甲** \\| 乙 | 尾部 |";
    let source = format!("前文\r\n\r\n{table}\r\n\r\n后文\r\n");
    let (mut app, dir) = live_doc("md-select-all-table", &source);
    put_caret(&mut app, "甲", true);
    for expected in ["**甲** \\| 乙", table, &source] {
        select_all(&mut app);
        settle(&mut app);
        assert_eq!(selected(&app), expected);
        assert_rendered(&app);
        assert!(app.run_action(Action::Copy));
        assert_eq!(app.clipboard.copied.as_deref(), Some(expected));
    }
    select_all(&mut app);
    assert_eq!(selected(&app), source);

    app.set_preview_mode(PreviewMode::Source);
    put_caret(&mut app, "甲", true);
    select_all(&mut app);
    assert_eq!(selected(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_cell_has_a_first_stage_and_never_copies_the_row() {
    let table = "| 甲 | 乙 |\n|---|---|\n| 丙 |  |";
    let source = format!("前文\n\n{table}\n\n后文");
    let (mut app, dir) = live_doc("md-select-all-empty-cell", &source);
    let cell = crate::view::preview::markdown::tests::table_cells(&app)[1][1];
    let point = (cell.x + 4.0, cell.y + cell.h / 2.0);
    click(&mut app, point);
    assert!(with_caret(&app).contains("| 丙 | | |"));
    select_all(&mut app);
    assert!(selected(&app).is_empty());
    app.clipboard.copied = Some("保留".to_owned());
    app.copy(false);
    app.copy(true);
    assert_eq!(app.clipboard.copied.as_deref(), Some("保留"));
    assert_eq!(doc_text(&app), source);
    select_all(&mut app);
    settle(&mut app);
    assert_eq!(selected(&app), table);
    assert_rendered(&app);
    select_all(&mut app);
    assert_eq!(selected(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn menu_select_all_and_a_reversed_cell_selection_advance_the_same_table() {
    let source = "开头\n\n> | 甲 | 乙 |\n> |---|---|\n> | 丙丁 | 戊 |\n\n后文";
    let after_table = "| 甲 | 乙 |\n> |---|---|\n> | 丙丁 | 戊 |";
    let (mut app, dir) = live_doc("md-menu-select-table", source);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let offset = shown[..shown.find("丙丁").unwrap()].chars().count();
    let point = point_of(&app, offset);
    click(&mut app, point);
    right_click(&mut app, point);
    app.run_menu_command(MenuCommand::SelectAll);
    assert_eq!(selected(&app), "丙丁");

    let from = source[..source.find("丙丁").unwrap()].chars().count();
    app.select(from + 2, from);
    select_all(&mut app);
    settle(&mut app);
    assert_eq!(selected(&app), after_table);
    assert_rendered(&app);
    select_all(&mut app);
    assert_eq!(selected(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn selecting_the_document_keeps_a_final_table_rendered() {
    let table = "| 甲 | 乙 |\n|---|---|\n| 丙 | 丁 |";
    for source in [table.to_owned(), format!("前文\n\n{table}")] {
        let (mut app, dir) = live_doc("md-select-final-table", &source);
        put_caret(&mut app, "丙", true);
        for expected in ["丙", table, &source, &source] {
            select_all(&mut app);
            settle(&mut app);
            assert_eq!(selected(&app), expected);
            assert_rendered(&app);
        }
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(dir);
    }
}
