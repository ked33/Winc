//! 表格结构修改后的首帧不能显示源码，后台解析追上之前也能继续输入。

use std::time::Duration;

use super::*;
use crate::app::snapshot::editor::navigation::press;
use crate::keymap::KeyCode;
use winc_editor::Command;
use winc_typeset::Item;
use winit::keyboard::NamedKey;

// 引用定义使局部解析不能重用旧上下文，配合较慢的历史耗时稳定进入后台解析分支。
const TEXT: &str = "| A | B |\n|---|---|\n| First | Middle |\n| Last | End |\n\nAfter.\n\n[ref]: https://example.com\n";

fn slow_parse(app: &mut App) {
    app.preview.markdown.cost = Some(Duration::from_secs(1));
}

/// 按真实重绘入口准备，但只提交一帧；paint 内部的第二次绘制与 settle 的等待都会掩盖闪帧。
fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn first_frame(app: &mut App) {
    draw_once(app);
    assert_rendered(app);
}

fn assert_rendered(app: &App) -> usize {
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Preview
    );
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let tables: Vec<_> = laid
        .blocks
        .iter()
        .flat_map(|entry| {
            entry.block.items.iter().filter_map(|item| match item {
                Item::Table { rows, .. } => Some(rows.len()),
                _ => None,
            })
        })
        .collect();
    assert_eq!(tables.len(), 1, "首帧必须保留排版表格");
    for entry in &laid.blocks {
        let block = &entry.block;
        assert!(
            !block.text.contains("|---|"),
            "不得显示整表源码：{}",
            block.text
        );
    }
    if let Some(motion) = &app.preview.markdown.motion {
        assert!(
            motion
                .leaving
                .iter()
                .all(|old| !old.old.text.contains("|---|")),
            "过渡动画中也不能残留整表源码"
        );
    }
    let live = app.live_leaf().expect("光标仍在表格中");
    assert!(live.table);
    assert_eq!(
        laid.live.as_ref().map(|key| key.2),
        Some(app.editor.active().unwrap().revision)
    );
    tables[0]
}

#[test]
fn table_navigation_and_history_keep_the_first_frame_rendered_while_parsing() {
    use_vscode_keys();
    for animations in [false, true] {
        for key in [NamedKey::Tab, NamedKey::Enter] {
            let (mut app, dir) = live_doc("md-table-first-frame", TEXT);
            app.config.ui_animations = Some(animations);
            app.config.ui_preview_animations = Some(animations);
            // 离屏界面没有窗口时不创建动画时钟，显式停在过渡中间验证绘制层。
            app.preview.markdown.frozen =
                animations.then_some(crate::app::animation::MARKDOWN_MOTION / 2);
            app.start_live_editing();
            put_caret(&mut app, "Middle", false);
            let revision = app.editor.active().unwrap().revision;
            app.press_editor_key(key);
            first_frame(&mut app);
            assert_eq!(assert_rendered(&app), 3);
            assert_eq!(
                app.editor.active().unwrap().revision,
                revision,
                "内部移动不修改表格"
            );

            put_caret(&mut app, "End", false);
            let before = app.editor.active().unwrap().selection;
            let parsed = app.preview.markdown.parse_serial;
            slow_parse(&mut app);
            app.press_editor_key(key);
            let after = app.editor.active().unwrap().selection;
            let changed = doc_text(&app);
            assert_ne!(changed, TEXT);
            first_frame(&mut app);
            assert_eq!(
                app.preview.markdown.parse_serial, parsed,
                "本帧后台解析尚未收回"
            );
            settle(&mut app);
            assert_eq!(assert_rendered(&app), 4);
            assert_eq!(app.editor.active().unwrap().selection, after);

            for (mods, expected, selection, rows) in [
                (&["cmd"][..], TEXT, before, 3),
                (&["cmd", "shift"][..], changed.as_str(), after, 4),
            ] {
                slow_parse(&mut app);
                assert!(press(&mut app, mods, KeyCode::Char('z')));
                first_frame(&mut app);
                assert_eq!(doc_text(&app), expected);
                assert_eq!(app.editor.active().unwrap().selection, selection);
                settle(&mut app);
                assert_eq!(assert_rendered(&app), rows);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn rapid_tabs_and_input_do_not_lose_cells_before_the_table_is_reparsed() {
    let (mut app, dir) = live_doc("md-table-rapid-input", TEXT);
    app.start_live_editing();
    put_caret(&mut app, "End", false);
    let parsed = app.preview.markdown.parse_serial;
    slow_parse(&mut app);
    app.press_editor_key(NamedKey::Tab);
    app.press_editor_key(NamedKey::Tab);
    app.run(Command::Insert("first input".into()));
    app.press_editor_key(NamedKey::Tab);
    app.run(Command::Insert("second input".into()));
    first_frame(&mut app);
    assert_eq!(app.preview.markdown.parse_serial, parsed);
    let typed = doc_text(&app);
    let values: Vec<Vec<String>> = typed
        .lines()
        .filter(|line| line.starts_with('|'))
        .filter(|line| !winc_preview::markdown::cells::is_delimiter(line))
        .map(|line| {
            winc_preview::markdown::cells::cells(line)
                .iter()
                .map(|cell| line[cell.content.clone()].to_owned())
                .collect()
        })
        .collect();
    assert_eq!(values.len(), 5);
    assert_eq!(values[3], ["", "first input"]);
    assert_eq!(values[4], ["second input", ""]);
    settle(&mut app);
    assert_eq!(assert_rendered(&app), 5);
    assert_eq!(doc_text(&app), typed);
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("first input")
    );
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("second input")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn entirely_empty_tables_stay_rendered_when_the_first_data_row_is_extended() {
    let original = "|  |  |\n|---|---|\n|  |  |\n\n[ref]: https://example.com\n";
    let (mut app, dir) = live_doc("md-table-empty-first-frame", original);
    app.start_live_editing();
    let doc = app.editor.active_mut().unwrap();
    let pos = doc.text().line_col_to_pos(2, 5);
    doc.selection = winc_core::Selection::point(pos);
    first_frame(&mut app);
    assert_eq!(assert_rendered(&app), 2);
    slow_parse(&mut app);
    app.press_editor_key(NamedKey::Enter);
    first_frame(&mut app);
    settle(&mut app);
    assert_eq!(assert_rendered(&app), 3);
    app.run(Command::Insert("内容".into()));
    first_frame(&mut app);
    settle(&mut app);
    assert!(doc_text(&app).contains("内容"));
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("内容")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breaking_the_table_delimiter_does_not_keep_a_stale_table() {
    let (mut app, dir) = live_doc("md-table-invalid-delimiter", TEXT);
    app.start_live_editing();
    put_caret(&mut app, "Middle", false);
    let start = TEXT.find("---").unwrap();
    app.select(start, start + 3);
    let parsed = app.preview.markdown.parse_serial;
    slow_parse(&mut app);
    app.run(Command::Insert("broken".into()));
    draw_once(&mut app);
    assert_eq!(app.preview.markdown.parse_serial, parsed);
    assert!(
        table_boxes(&app).is_empty(),
        "失效的分隔行不能继续使用旧表格"
    );
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("broken")
    );
    settle(&mut app);
    assert!(table_boxes(&app).is_empty());
    assert_eq!(doc_text(&app), TEXT.replacen("---", "broken", 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn front_matter_with_an_empty_value_keeps_its_source_editable() {
    let original = "---\na: x\nb:\n---\n";
    let (mut app, dir) = live_doc("md-table-front-matter", original);
    assert_eq!(table_boxes(&app).len(), 1, "未编辑时元数据按表格显示");
    app.start_live_editing();
    let at = original.find("b:").unwrap() + 2;
    app.select(at, at);
    draw_once(&mut app);
    assert!(
        table_boxes(&app).is_empty(),
        "YAML 空值不能被当作 GFM 空单元格"
    );
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(shown.contains("a: x") && shown.contains("b:"));
    assert_eq!(doc_text(&app), original);
    let _ = std::fs::remove_dir_all(&dir);
}
