//! 可编辑 Markdown 表格的鼠标、键盘扩选和分级全选。

use super::*;
use crate::app::input::context_menu::MenuCommand;
use crate::keymap::{Action, KeyCode, Mods, Stroke};
use crate::view::preview::markdown::tests::table_cells;
use winit::keyboard::{ModifiersState, NamedKey};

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
    let grid = table_cells(app);
    assert_eq!(grid.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
}

fn table_corners(grid: &[Vec<cpui_render::Rect>], reverse: bool) -> ((f32, f32), (f32, f32)) {
    let first = grid[0][0];
    let last = grid.last().unwrap().last().unwrap();
    let left = (first.x + 4.0, first.y + first.h / 2.0);
    let right = (last.right() - 4.0, last.y + last.h / 2.0);
    if reverse {
        (right, left)
    } else {
        (left, right)
    }
}

#[test]
fn dragging_between_opposite_table_cells_selects_the_source_in_both_directions() {
    let sample = "| 项目 | 内容 |\n|---|---|\n| 分析对象 | 同目录组件 |\n| 产品版本 | 7.1.0.1） |";
    for (prefix, table, suffix) in [
        ("前文\n\n", sample, "\n\n后文"),
        (
            "前文\r\n\r\n> ",
            "| **甲** | 乙 |\r\n> |---|---|\r\n> | 丙 \\| 丁 |  |",
            "\r\n\r\n后文",
        ),
        ("", "| 甲 | 乙 |\n|---|---|", ""),
        ("前文\n\n", "甲 | 乙\n--- | ---\n丙 | 丁", ""),
    ] {
        let source = format!("{prefix}{table}{suffix}");
        for reverse in [false, true] {
            let (mut app, dir) = live_doc("md-drag-table", &source);
            let grid = table_cells(&app);
            let (from, to) = table_corners(&grid, reverse);
            app.on_mouse_move(from.0, from.1);
            app.on_mouse_down(MouseButton::Left);
            assert!(selected(&app).is_empty());
            app.on_mouse_move(to.0, to.1);
            paint(&mut app);
            assert_eq!(selected(&app), table);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_eq!(selected(&app), table);
            let selection = app.editor.active().unwrap().selection;
            assert_eq!(selection.head < selection.anchor, reverse);
            assert_eq!(table_cells(&app).len(), grid.len());
            app.copy_source(false);
            assert_eq!(app.clipboard.copied.as_deref(), Some(table));
            assert_eq!(doc_text(&app), source);
            app.press_editor_key(NamedKey::Delete);
            assert_eq!(doc_text(&app), format!("{prefix}{suffix}"));
            app.run(winc_editor::Command::Undo);
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn shift_click_selects_the_whole_table_at_mouse_down_in_both_directions() {
    for table in [
        "| 项目 | 内容 |\n|---|---|\n| 分析对象 | 同目录组件 |\n| 产品版本 | 7.1.0.1） |",
        "|  | 乙 |\r\n|---|---|\r\n| 丙 \\| 丁 |  |",
        "| 甲 | 乙 |\n|---|---|",
        "| 甲 |\n|---|\n| 乙 |",
    ] {
        let gap = if table.contains('\r') {
            "\r\n\r\n"
        } else {
            "\n\n"
        };
        let source = format!("前文{gap}{table}{gap}后文");
        for reverse in [false, true] {
            let (mut app, dir) = live_doc("md-shift-table", &source);
            let grid = table_cells(&app);
            let (from, to) = table_corners(&grid, reverse);
            click(&mut app, from);
            settle(&mut app);
            let caret = app.editor.active().unwrap().selection;
            assert!(caret.is_empty());
            app.pointer.modifiers = ModifiersState::SHIFT;
            app.on_mouse_move(to.0, to.1);
            app.on_mouse_down(MouseButton::Left);
            assert_eq!(selected(&app), table);
            app.on_mouse_up(MouseButton::Left);
            app.pointer.modifiers = ModifiersState::empty();
            settle(&mut app);
            let selection = app.editor.active().unwrap().selection;
            assert_eq!(selection.head < selection.anchor, reverse);
            assert_eq!(table_cells(&app).len(), grid.len());
            app.copy_source(false);
            assert_eq!(app.clipboard.copied.as_deref(), Some(table));
            app.press_editor_key(NamedKey::Escape);
            assert_eq!(app.editor.active().unwrap().selection, caret);
            assert_eq!(doc_text(&app), source);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn shift_click_and_drag_keep_the_original_anchor_when_adjusting_the_selection() {
    let table = "| 项目 | 内容 |\n|---|---|\n| 版本 | 说明 |";
    let (mut app, dir) = live_doc("md-shift-table-adjust", table);
    put_caret(&mut app, "项目", false);
    let grid = table_cells(&app);
    let (middle, last) = (grid[0][1], grid[1][1]);
    let middle = (middle.right() - 4.0, middle.y + middle.h / 2.0);
    let last = (last.right() - 4.0, last.y + last.h / 2.0);
    app.pointer.modifiers = ModifiersState::SHIFT;
    click(&mut app, last);
    settle(&mut app);
    assert_eq!(selected(&app), table);
    app.on_mouse_move(middle.0, middle.1);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(selected(&app), "项目 | 内容");
    app.on_mouse_move(last.0, last.1);
    assert_eq!(selected(&app), table);
    app.on_mouse_move(middle.0, middle.1);
    app.on_mouse_up(MouseButton::Left);
    app.pointer.modifiers = ModifiersState::empty();
    settle(&mut app);
    assert_eq!(selected(&app), "项目 | 内容");
    assert_rendered(&app);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shift_click_does_not_join_the_corners_of_different_tables() {
    let table = "| 甲 | 乙 |\n|---|---|\n| 丙 | 丁 |";
    let source = format!("{table}\n\n| 戊 | 己 |\n|---|---|\n| 庚 | 辛 |");
    let (mut app, dir) = live_doc("md-shift-two-tables", &source);
    put_caret(&mut app, "辛", true);
    let first = table_cells(&app)[0][0];
    app.pointer.modifiers = ModifiersState::SHIFT;
    click(&mut app, (first.x + 4.0, first.y + first.h / 2.0));
    app.pointer.modifiers = ModifiersState::empty();
    assert_eq!(
        selected(&app),
        source
            .strip_prefix("| ")
            .unwrap()
            .strip_suffix(" |")
            .unwrap()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shift_arrows_only_select_the_table_at_the_outer_text_boundaries() {
    let table = "| 甲乙 | 丙丁 |\n|---|---|\n| 戊己 | 庚辛 |";
    let source = format!("前文\n\n{table}\n\n后文");
    let start = source.chars().position(|c| c == '甲').unwrap();
    let end = source.chars().position(|c| c == '辛').unwrap() + 1;
    for (anchor, head, expand, shrink, edge) in [
        (
            start,
            end - 1,
            NamedKey::ArrowRight,
            NamedKey::ArrowLeft,
            NamedKey::End,
        ),
        (
            end,
            start + 1,
            NamedKey::ArrowLeft,
            NamedKey::ArrowRight,
            NamedKey::Home,
        ),
    ] {
        let (mut app, dir) = live_doc("md-shift-table-keys", &source);
        app.start_live_editing();
        app.select(anchor, head);
        settle(&mut app);
        let partial = app.editor.active().unwrap().selection;
        app.pointer.modifiers = ModifiersState::SHIFT;
        app.press_editor_key(expand);
        assert_eq!(selected(&app), table);
        app.press_editor_key(shrink);
        assert_eq!(app.editor.active().unwrap().selection, partial);
        app.press_editor_key(edge);
        assert_eq!(selected(&app), table);
        app.pointer.modifiers = ModifiersState::empty();
        app.press_editor_key(NamedKey::Escape);
        assert_eq!(
            app.editor.active().unwrap().selection,
            winc_core::Selection::point(anchor)
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn dragging_from_the_inner_edges_copies_the_whole_table_and_escape_restores_the_caret() {
    let table = "| 项目 | 内容 |\n|---|---|\n| 产品版本 | 7.1.0.1） |";
    let (mut app, dir) = live_doc("md-drag-table-inner", &format!("前文\n\n{table}\n\n后文"));
    let grid = table_cells(&app);
    let (first, last) = (grid[0][0], grid[1][1]);
    let from = (first.right() - 4.0, first.y + first.h / 2.0);
    let to = (last.x + 4.0, last.y + last.h / 2.0);
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    let caret = app.editor.active().unwrap().selection;
    assert!(with_caret(&app).contains("项目| "));
    app.on_mouse_move(to.0, to.1);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_eq!(selected(&app), table);
    assert!(app.run_action(Action::Copy));
    assert_eq!(
        app.clipboard.copied_markdown,
        Some((table.to_owned(), true))
    );
    right_click(&mut app, to);
    app.run_menu_command(MenuCommand::CopyMarkdown);
    assert_eq!(app.clipboard.copied.as_deref(), Some(table));
    app.press_editor_key(NamedKey::Escape);
    assert_eq!(app.editor.active().unwrap().selection, caret);
    assert_rendered(&app);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dragging_back_from_the_last_cell_restores_the_original_text_anchor() {
    let table = "| 项目 | 内容 |\n|---|---|\n| 版本 | 说明 |";
    let (mut app, dir) = live_doc("md-drag-table-back", table);
    let grid = table_cells(&app);
    let [first, middle, last] = [grid[0][0], grid[0][1], grid[1][1]];
    app.on_mouse_move(first.x + 4.0, first.y + first.h / 2.0);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(first.right() - 4.0, first.y + first.h / 2.0);
    assert_eq!(selected(&app), "项目");
    app.on_mouse_move(last.x + last.w / 2.0, last.y + last.h / 2.0);
    assert_eq!(selected(&app), table);
    app.on_mouse_move(middle.right() - 4.0, middle.y + middle.h / 2.0);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_eq!(selected(&app), "项目 | 内容");
    assert_rendered(&app);
    let _ = std::fs::remove_dir_all(dir);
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
        let visible = app.clipboard.copied.as_deref().unwrap();
        assert!(visible.contains('甲') && !visible.contains("**") && !visible.contains("---"));
        app.copy_source(false);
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

#[test]
fn selecting_a_tall_wide_table_keeps_both_scroll_positions() {
    let columns = 24;
    let rows = 60;
    let row = |label: &str| format!("| {label} |{}", " 内容 |".repeat(columns - 1));
    let mut table = format!(
        "{}\n|{}\n{}",
        row("表头"),
        "---|".repeat(columns),
        row("起点")
    );
    for _ in 1..rows {
        table.push('\n');
        table.push_str(&row("正文"));
    }
    let source = format!("前文\n\n{table}\n\n后文");
    let (mut app, dir) = live_doc("md-select-scroll-table", &source);
    put_caret(&mut app, "起点", true);
    app.preview.markdown.scroll_to(12.0);
    app.scroll.keyed = true;
    app.config.markdown_typewriter = Some(true);
    let block = app
        .preview
        .markdown
        .layout
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .position(|entry| !entry.block.scrolls.is_empty())
        .expect("表格可横向滚动");
    let scroll = |app: &App| {
        (
            app.preview.markdown.scroll(),
            app.markdown_table_scroll((block, 0)),
        )
    };
    let before = scroll(&app);
    for expected in ["起点", &table, &source] {
        select_all(&mut app);
        paint(&mut app);
        assert_eq!(selected(&app), expected);
        assert_eq!(scroll(&app), before);
        assert_eq!(
            crate::view::preview::markdown::tests::table_cells(&app).len(),
            rows + 1
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn escape_returns_to_the_starting_cell_even_after_selecting_the_document() {
    let table = "| 甲 | 乙 |\r\n|---|---|\r\n| 丙 | |";
    for source in [table.to_owned(), format!("前文\r\n\r\n{table}")] {
        let (mut app, dir) = live_doc("md-select-table-escape", &source);
        let cell = crate::view::preview::markdown::tests::table_cells(&app)[1][1];
        click(&mut app, (cell.x + 4.0, cell.y + cell.h / 2.0));
        paint(&mut app);
        let original = with_caret(&app);
        for stages in [1, 2, 4] {
            for _ in 0..stages {
                select_all(&mut app);
                paint(&mut app);
                assert_rendered(&app);
            }
            if stages == 1 {
                assert!(selected(&app).is_empty());
            } else {
                assert_eq!(selected(&app), if stages == 2 { table } else { &source });
            }
            app.press_editor_key(NamedKey::Escape);
            paint(&mut app);
            assert_eq!(with_caret(&app), original);
            assert_rendered(&app);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn clicking_after_table_select_all_keeps_the_table_rendered_while_pressed() {
    let source = "前文\n\n| 甲 | 乙 |\n|---|---|\n| 丙 | 丁 |\n\n后文";
    for target in ["丁", "后文"] {
        let (mut app, dir) = live_doc("md-select-table-click", source);
        put_caret(&mut app, "丙", true);
        select_all(&mut app);
        select_all(&mut app);
        paint(&mut app);
        assert!(selected(&app).starts_with("| 甲"));
        let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let point = point_of(&app, shown[..shown.find(target).unwrap()].chars().count());
        app.on_mouse_move(point.0, point.1);
        app.on_mouse_down(MouseButton::Left);
        paint(&mut app);
        assert_rendered(&app);
        assert!(selected(&app).is_empty());
        app.on_mouse_up(MouseButton::Left);
        paint(&mut app);
        assert_rendered(&app);
        assert!(with_caret(&app).contains(&format!("|{target}")));
        select_all(&mut app);
        assert_eq!(selected(&app), if target == "丁" { "丁" } else { source });
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn arrow_keys_collapse_the_table_selection_inside_an_edge_cell() {
    for (table, right) in [
        ("| 甲 | 乙 |\n|---|---|\n| 丙 | 丁 |", "丁"),
        ("| 甲 | 乙 |\n|---|---|", "乙"),
    ] {
        let (mut app, dir) = live_doc("md-select-table-arrows", &format!("{table}\n\n后文"));
        for (key, at) in [
            (NamedKey::ArrowLeft, "|甲".to_owned()),
            (NamedKey::ArrowRight, format!("{right}|")),
        ] {
            put_caret(&mut app, "甲", true);
            select_all(&mut app);
            select_all(&mut app);
            assert_eq!(selected(&app), table);
            app.press_editor_key(key);
            paint(&mut app);
            assert!(selected(&app).is_empty());
            assert!(with_caret(&app).contains(&at));
            assert!(!crate::view::preview::markdown::tests::table_cells(&app).is_empty());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
