//! 完整表格粘贴后直接显示排版；下一次显式编辑仍遵循原来的源码和单元格语义。

use std::time::Duration;

use super::*;
use winc_core::{LineEnding, Selection};
use winc_typeset::Item;

const TABLE: &str = "| A | B |\n| --- | --- |\n| First | Last |";
const NUTRIENTS: &str = concat!(
    "| 层级 | 包含内容 | 核心逻辑 |\n",
    "| --- | --- | --- |\n",
    "| **必需营养素** | 碳水化合物、蛋白质（9种必需氨基酸）、脂类（2种必需脂肪酸）、水、维生素、矿物质、膳食纤维 | 人体不能合成或合成不足，必须由食物提供，缺乏导致经典缺乏病 |\n",
    "| **条件必需营养素** | 精氨酸、半胱氨酸、甘氨酸、谷氨酰胺、脯氨酸、酪氨酸、牛磺酸；EPA/DHA；胆碱、肉碱、肌醇、泛醇（CoQ10）、硫辛酸 | 健康时可合成，但在发育、应激、疾病等状态下合成不足，需外源补充 |\n",
    "| **生物活性物质** | 多酚类（黄酮、酚酸）、类胡萝卜素（叶黄素、番茄红素）、植物固醇、皂苷、有机硫化物、萜类；辅酶Q10、褪黑素等 | 不预防经典缺乏病，但对慢性病预防和机能调节有明确作用 |",
);

/// 只提交真实重绘入口的一帧，避免 paint 的第二次绘制掩盖粘贴后的源码。
fn draw_once(app: &mut App) {
    app.prepare_frame();
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn table_rows(app: &App) -> Vec<usize> {
    app.preview
        .markdown
        .layout
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .flat_map(|entry| {
            entry.block.items.iter().filter_map(|item| match item {
                Item::Table { rows, .. } => Some(rows.len()),
                _ => None,
            })
        })
        .collect()
}

fn assert_rendered(app: &App, rows: usize) {
    assert_eq!(table_rows(app), [rows], "必须显示排版表格");
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert!(
        laid.blocks
            .iter()
            .all(|entry| !entry.block.text.contains("---")),
        "粘贴后不得残留整表源码"
    );
    if let Some(motion) = &app.preview.markdown.motion {
        assert!(
            motion
                .leaving
                .iter()
                .all(|entry| !entry.old.text.contains("---")),
            "过渡中也不能残留整表源码"
        );
    }
}

fn paste(app: &mut App, text: &str, plain: bool) {
    app.clipboard.copied = Some(text.into());
    if plain {
        app.paste_plain();
    } else {
        app.paste();
    }
}

#[test]
fn complete_tables_render_on_the_first_frame_without_changing_the_pasted_source() {
    for ending in [LineEnding::Lf, LineEnding::CrLf] {
        for tail in ["", "\n"] {
            for plain in [false, true] {
                let (mut app, dir) = live_doc("md-paste-table-first-frame", "");
                app.editor.active_mut().unwrap().line_ending = ending;
                if !plain {
                    // 用户刚从源码切到预览，尚未绘制的光标对齐也不能重新激活源码。
                    app.choose_preview_mode(PreviewMode::Source);
                    app.choose_preview_mode(PreviewMode::Preview);
                }
                app.start_live_editing();
                let text = format!("{NUTRIENTS}{tail}").replace('\n', ending.as_str());
                paste(&mut app, &text, plain);
                let selection = Selection::point(text.chars().count());
                assert_eq!(doc_text(&app), text);
                assert_eq!(app.editor.active().unwrap().selection, selection);
                draw_once(&mut app);
                assert_rendered(&app, 4);
                assert!(!app.live_caret_shown(), "完整粘贴后进入阅读态");
                settle(&mut app);
                assert_rendered(&app, 4);
                assert_eq!(doc_text(&app), text);
                assert_eq!(app.editor.active().unwrap().selection, selection);
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

#[test]
fn unpiped_tables_and_prose_replacements_keep_the_original_undo_selection() {
    for table in [TABLE, "A | B\n--- | ---\nFirst | Last"] {
        for original in [
            "Before.\n\nReplace.\n\nAfter.",
            "| Old | Value |\n| --- | --- |\n| One | Two |",
        ] {
            for reverse in [false, true] {
                let (mut app, dir) = live_doc("md-paste-table-selection", original);
                let from = original.find("Replace.").unwrap_or(0);
                let to = if from == 0 {
                    original.len()
                } else {
                    from + "Replace.".len()
                };
                let before = if reverse {
                    Selection::new(to, from)
                } else {
                    Selection::new(from, to)
                };
                app.editor.active_mut().unwrap().selection = before;
                app.start_live_editing();
                paste(&mut app, table, false);
                let changed = format!("{}{table}{}", &original[..from], &original[to..]);
                let after = app.editor.active().unwrap().selection;
                assert_eq!(after, Selection::point(from + table.chars().count()));
                draw_once(&mut app);
                assert_rendered(&app, 2);
                assert_eq!(doc_text(&app), changed);
                app.run(Command::Undo);
                assert_eq!(doc_text(&app), original);
                assert_eq!(app.editor.active().unwrap().selection, before);
                app.run(Command::Redo);
                assert_eq!(doc_text(&app), changed);
                assert_eq!(app.editor.active().unwrap().selection, after);
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

#[test]
fn table_paste_between_blocks_is_atomic_and_background_parse_finishes_without_a_click() {
    let original = "Before.\n\nAfter.\n\n[ref]: https://example.com\n";
    for slow in [false, true] {
        let (mut app, dir) = live_doc("md-paste-table-background", original);
        let caret = original.find("\n\n").unwrap() + 1;
        app.select(caret, caret);
        app.start_live_editing();
        if slow {
            // 引用定义禁止局部重解析，历史耗时超过预算时必须交给后台。
            app.preview.markdown.cost = Some(Duration::from_secs(1));
        }
        let serial = app.preview.markdown.parse_serial;
        paste(&mut app, TABLE, false);
        assert_eq!(app.preview.markdown.parse_serial, serial);
        let changed = format!("Before.\n\n{TABLE}\n\nAfter.\n\n[ref]: https://example.com\n");
        assert_eq!(doc_text(&app), changed);
        let after = app.editor.active().unwrap().selection;
        draw_once(&mut app);
        if slow {
            assert_eq!(
                app.preview.markdown.parse_serial, serial,
                "粘贴和首帧不得强制同步解析全文"
            );
        } else {
            assert_rendered(&app, 2);
        }
        settle(&mut app);
        assert_rendered(&app, 2);
        assert!(!app.live_caret_shown());
        assert_eq!(app.editor.active().unwrap().selection, after);
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), original, "补行和粘贴是一个撤销单元");
        assert_eq!(
            app.editor.active().unwrap().selection,
            Selection::point(caret)
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn tsv_and_html_table_pastes_also_finish_in_preview() {
    for html in [false, true] {
        let (mut app, dir) = live_doc("md-paste-table-converted", "");
        app.start_live_editing();
        if html {
            app.clipboard.copied = Some(String::new());
            app.clipboard.copied_html = Some(
                "<table><tr><th>A</th><th>B</th></tr><tr><td>First</td><td>Last</td></tr></table>"
                    .into(),
            );
            app.paste();
        } else {
            paste(&mut app, "A\tB\nFirst\tLast", false);
        }
        let changed = doc_text(&app);
        let selection = app.editor.active().unwrap().selection;
        draw_once(&mut app);
        assert_rendered(&app, 2);
        assert!(!app.live_caret_shown());
        settle(&mut app);
        assert_rendered(&app, 2);
        assert_eq!(doc_text(&app), changed);
        assert_eq!(app.editor.active().unwrap().selection, selection);
        app.run(Command::Undo);
        assert_eq!(doc_text(&app), "");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn later_cell_input_and_explicit_table_source_editing_remain_available() {
    let (mut app, dir) = live_doc("md-paste-table-resume-editing", "");
    paste(&mut app, TABLE, false);
    draw_once(&mut app);
    assert_rendered(&app, 2);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let offset = shown[..shown.find("Last").unwrap()].chars().count();
    let point = point_of(&app, offset);
    super::click(&mut app, point);
    paste(&mut app, "input ", false);
    draw_once(&mut app);
    assert_rendered(&app, 2);
    assert!(app.live_caret_shown(), "下一次格内输入恢复编辑态");
    assert!(doc_text(&app).contains("input "));

    // 显式把光标移到末尾管道之后，仍可编辑整表源码。
    let end = doc_text(&app).chars().count();
    app.select(end, end);
    app.start_live_editing();
    draw_once(&mut app);
    assert!(table_rows(&app).is_empty());
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("| --- | --- |")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn code_invalid_tables_multiple_cursors_and_source_modes_keep_their_paste_behavior() {
    for mode in [PreviewMode::Source, PreviewMode::Split] {
        let (mut app, dir) = live_doc("md-paste-table-source-mode", "");
        app.set_preview_mode(mode);
        settle(&mut app);
        paste(&mut app, TABLE, false);
        assert_eq!(doc_text(&app), TABLE);
        assert_eq!(app.editor.active().unwrap().preview_mode(), mode);
        assert_eq!(
            app.editor.active().unwrap().selection,
            Selection::point(TABLE.chars().count())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    let original = "```\n\n```";
    let (mut app, dir) = live_doc("md-paste-table-in-code", original);
    app.select(4, 4);
    app.start_live_editing();
    paste(&mut app, TABLE, false);
    draw_once(&mut app);
    assert!(table_rows(&app).is_empty());
    assert_eq!(doc_text(&app), format!("```\n{TABLE}\n```"));
    assert!(app.live_caret_shown());
    let _ = std::fs::remove_dir_all(dir);

    for invalid in [
        "| A | B |\n| --- | broken |\n| First | Last |",
        "    | A | B |\n    | --- | --- |\n    | First | Last |",
        "\t| A | B |\n\t| --- | --- |\n\t| First | Last |",
        ">     | A | B |\n>     | --- | --- |\n>     | First | Last |",
        "a\\|b\n---\ntext",
    ] {
        let (mut app, dir) = live_doc("md-paste-invalid-table", "");
        app.start_live_editing();
        paste(&mut app, invalid, false);
        draw_once(&mut app);
        assert!(table_rows(&app).is_empty(), "{invalid:?}");
        assert_eq!(doc_text(&app), invalid);
        assert!(app.live_caret_shown(), "{invalid:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    let (mut app, dir) = live_doc("md-paste-table-multiple-cursors", "\n\n");
    app.editor
        .active_mut()
        .unwrap()
        .set_selections(vec![Selection::point(0), Selection::point(2)], 0);
    app.start_live_editing();
    paste(&mut app, TABLE, false);
    assert_eq!(doc_text(&app).matches("| A | B |").count(), 2);
    assert_eq!(app.editor.active().unwrap().extra_selections().len(), 1);
    draw_once(&mut app);
    assert!(app.live_caret_shown());
    let _ = std::fs::remove_dir_all(dir);
}
