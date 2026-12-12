//! 表格外退格进入末格时保持排版和结构，并保留分隔段落的空行。

use std::time::Duration;

use super::*;
use crate::app::input::keyboard::EditorKey;
use winc_preview::markdown::Block;
use winc_typeset::Item;
use winit::keyboard::{Key, ModifiersState, NamedKey};

const SAMPLE: &str = "| 韩语      | 中文                                 |\n| --------- | ------------------------------------ |\n| 다시보기  | 回放 / VOD                           |\n\n";

/// 只提交真实重绘入口的一帧；不等待后台解析，以免掩盖短暂的整表源码。
fn draw_once(app: &mut App) {
    app.prepare_frame();
    draw_prepared(app);
}

fn draw_prepared(app: &mut App) {
    let mut renderer = app.frame.renderer.take().unwrap();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    app.frame.renderer = Some(renderer);
}

fn table_rows(blocks: &[Block], rows: &mut Vec<usize>) {
    for block in blocks {
        match block {
            Block::Table(_, cells, _) => rows.push(cells.len()),
            Block::Quote(_, blocks)
            | Block::Footnote(_, blocks)
            | Block::Details { blocks, .. } => table_rows(blocks, rows),
            Block::List(_, items) => {
                for item in items {
                    table_rows(&item.blocks, rows);
                }
            }
            _ => {}
        }
    }
}

fn assert_table(app: &App, rows: usize) {
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Preview
    );
    assert_eq!(app.focus, Focus::Editor);
    let parsed = app.preview.markdown.parsed.as_ref().unwrap();
    let mut tables = Vec::new();
    table_rows(&parsed.blocks, &mut tables);
    assert_eq!(tables, [rows]);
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
    assert_eq!(tables, [rows], "表格必须保持排版，不显示整表源码");
    assert!(
        laid.blocks
            .iter()
            .all(|entry| !entry.block.text.contains("---"))
    );
    if let Some(motion) = &app.preview.markdown.motion {
        assert!(
            motion
                .leaving
                .iter()
                .all(|block| !block.old.text.contains("---"))
        );
    }
}

fn type_text(app: &mut App, text: &str) {
    let key = Key::Character(text.into());
    app.on_key_editor(
        &EditorKey {
            key: &key,
            text: Some(text),
            repeat: false,
        },
        false,
    );
}

#[test]
fn backspace_after_a_table_keeps_rendering_and_enters_the_last_editable_cell() {
    let samples = [
        (SAMPLE, "回放 / VOD", "다시보기", 2),
        ("| 韩语 | 中文 |\n| --- | --- |\n\n", "中文", "韩语", 1),
        (
            "韩语 | 中文\n--- | ---\n다시보기 | 回放 / VOD   \n\n",
            "回放 / VOD",
            "다시보기",
            2,
        ),
        (
            "| 韩语 | 中文 |\n| --- | --- |\n| 다시보기 |  |\n\n",
            "| 다시보기 | ",
            "다시보기",
            2,
        ),
        (
            "| 韩语 | 中文 |\n| --- | --- |\n| 다시보기 | 回放 / VOD | 隐藏列 |   \n\n",
            "回放 / VOD",
            "다시보기",
            2,
        ),
    ];
    for ending in ["\n", "\r\n"] {
        for (source, last, previous, rows) in samples {
            let original = source.replace('\n', ending);
            let (mut app, dir) = live_doc("md-table-boundary", &original);
            app.start_live_editing();
            let end = original.chars().count();
            app.select(end, end);
            settle(&mut app);
            let before = app.editor.active().unwrap().selection;
            app.press_editor_key(NamedKey::Backspace);
            draw_once(&mut app);
            assert_table(&app, rows);
            let changed = original.strip_suffix(ending).unwrap();
            assert_eq!(doc_text(&app), changed, "只删除一个完整逻辑换行");
            let caret = changed.find(last).unwrap() + last.len();
            assert_eq!(app.live_caret_source(), Some(caret));
            assert!(app.live_leaf().unwrap().table);
            let after = app.editor.active().unwrap().selection;

            app.run(Command::Undo);
            draw_once(&mut app);
            assert_eq!(doc_text(&app), original);
            assert_eq!(app.editor.active().unwrap().selection, before);
            assert_table(&app, rows);
            app.run(Command::Redo);
            draw_once(&mut app);
            assert_eq!(doc_text(&app), changed);
            assert_eq!(app.editor.active().unwrap().selection, after);
            assert_table(&app, rows);
            settle(&mut app);

            type_text(&mut app, "X");
            draw_once(&mut app);
            assert_table(&app, rows);
            let mut typed = changed.to_owned();
            typed.insert(caret, 'X');
            assert_eq!(doc_text(&app), typed);
            settle(&mut app);
            app.pointer.modifiers = ModifiersState::SHIFT;
            app.press_editor_key(NamedKey::Tab);
            app.pointer.modifiers = ModifiersState::empty();
            draw_once(&mut app);
            assert_table(&app, rows);
            let doc = app.editor.active().unwrap();
            assert_eq!(
                doc.text_range(doc.selection.from(), doc.selection.to())
                    .unwrap(),
                previous
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn table_boundary_backspace_keeps_a_following_paragraph_separate() {
    for ending in ["\n", "\r\n"] {
        let table = SAMPLE.trim_end_matches('\n').replace('\n', ending);
        let original = format!("{table}{ending}{ending}后续正文{ending}");
        let (mut app, dir) = live_doc("md-table-following-paragraph", &original);
        app.start_live_editing();
        // 最后一个分隔空行不可删掉，否则紧随的正文会被 Markdown 解析为表格的数据行。
        let blank = table.chars().count() + ending.chars().count();
        app.select(blank, blank);
        settle(&mut app);
        app.press_editor_key(NamedKey::Backspace);
        draw_once(&mut app);
        assert_table(&app, 2);
        assert_eq!(doc_text(&app), original);
        assert_eq!(
            app.live_caret_source(),
            Some(original.find("回放 / VOD").unwrap() + "回放 / VOD".len())
        );
        settle(&mut app);
        let parsed = app.preview.markdown.parsed.as_ref().unwrap();
        assert!(
            parsed
                .blocks
                .iter()
                .any(|block| matches!(block, Block::Paragraph(_)))
        );
        // 后续非空段落开头同样只移入末格，不把段落拼进表格行。
        put_caret(&mut app, "后续正文", false);
        app.press_editor_key(NamedKey::Backspace);
        draw_once(&mut app);
        assert_table(&app, 2);
        assert_eq!(doc_text(&app), original);
        assert!(app.live_leaf().unwrap().table);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn repeated_blank_line_backspace_stays_rendered_before_background_parse_is_delivered() {
    let original = format!("{SAMPLE}{}[ref]: https://example.com\n", "\n".repeat(72));
    for animations in [false, true] {
        let (mut app, dir) = live_doc("md-table-boundary-slow-parse", &original);
        app.config.ui_animations = Some(animations);
        app.config.ui_preview_animations = Some(animations);
        app.preview.markdown.frozen =
            animations.then_some(crate::app::animation::MARKDOWN_MOTION / 2);
        app.start_live_editing();
        let before_ref = original.find("[ref]").unwrap();
        let caret = original[..before_ref - 1].chars().count();
        app.select(caret, caret);
        settle(&mut app);
        app.preview.markdown.cost = Some(Duration::from_secs(1));
        let parsed = app.preview.markdown.parse_serial;
        let revision = app.editor.active().unwrap().revision;
        let mut previous = doc_text(&app);
        // 连续编辑超过漂移记录的 64 次上限；每次最多删除一个空行，最后进入末格。
        // 暂不投递后台结果：prepare_frame 会收下快速完成的测试小文档，并恢复同步解析。
        // 保留布局、后台提交和真实绘制，模拟解析尚未返回时连续按键的每一帧。
        for _ in 0..76 {
            app.press_editor_key(NamedKey::Backspace);
            app.relayout();
            app.advance_markdown();
            draw_prepared(&mut app);
            assert_table(&app, 2);
            assert_eq!(app.preview.markdown.parse_serial, parsed);
            let text = doc_text(&app);
            assert!(text.starts_with(SAMPLE.trim_end_matches('\n')));
            assert!(previous.len() - text.len() <= 1);
            previous = text;
            if app.live_leaf().is_some_and(|leaf| leaf.table) {
                break;
            }
        }
        assert!(app.live_leaf().unwrap().table);
        let doc = app.editor.active().unwrap();
        assert!(doc.revision - revision > 64);
        assert!(doc.byte_edit_since(revision).is_none());
        type_text(&mut app, "X");
        app.relayout();
        app.advance_markdown();
        draw_prepared(&mut app);
        assert_table(&app, 2);
        assert_eq!(app.preview.markdown.parse_serial, parsed);
        assert!(doc_text(&app).contains("回放 / VODX"));
        settle(&mut app);
        assert_table(&app, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn an_unpiped_table_delimiter_does_not_force_parse_during_blank_line_backspace() {
    let table = "| 标题 | 另一列 |\n--- | ---\n";
    let original = format!("{table}{}[ref]: https://example.com\n", "\n".repeat(72));
    let (mut app, dir) = live_doc("md-table-unpiped-delimiter-slow-parse", &original);
    app.start_live_editing();
    let before_ref = original.find("[ref]").unwrap();
    let caret = original[..before_ref - 1].chars().count();
    app.select(caret, caret);
    settle(&mut app);
    app.preview.markdown.cost = Some(Duration::from_secs(1));
    let parsed = app.preview.markdown.parse_serial;
    let mut previous = doc_text(&app);
    for _ in 0..76 {
        app.press_editor_key(NamedKey::Backspace);
        app.relayout();
        app.advance_markdown();
        draw_prepared(&mut app);
        assert_table(&app, 1);
        assert_eq!(app.preview.markdown.parse_serial, parsed);
        let text = doc_text(&app);
        assert!(text.starts_with(table.trim_end_matches('\n')));
        assert!(previous.len() - text.len() <= 1);
        previous = text;
        if app.live_leaf().is_some_and(|leaf| leaf.table) {
            break;
        }
    }
    assert!(app.live_leaf().unwrap().table);
    assert!(app.selected_markdown_rule().is_none());
    settle(&mut app);
    assert_table(&app, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_single_trailing_newline_and_blank_tail_enter_the_last_cell_atomically() {
    for ending in ["\n", "\r\n"] {
        for blank in ["", " \t"] {
            let table = SAMPLE.trim_end_matches('\n').replace('\n', ending);
            let original = format!("{table}{ending}{blank}");
            let (mut app, dir) = live_doc("md-table-single-ending", &original);
            app.start_live_editing();
            let end = original.chars().count();
            app.select(end, end);
            settle(&mut app);
            // 光标前的空白先普通退格；到行首才移入表格，不把缩进删除变成跨块跳转。
            for _ in 0..3 {
                if app.live_caret_source() == Some(table.len() + ending.len()) {
                    break;
                }
                app.press_editor_key(NamedKey::Backspace);
                draw_once(&mut app);
                assert_table(&app, 2);
                assert!(doc_text(&app).starts_with(&format!("{table}{ending}")));
            }
            assert_eq!(app.live_caret_source(), Some(table.len() + ending.len()));
            let before = app.editor.active().unwrap().selection;
            let before_text = doc_text(&app);
            app.press_editor_key(NamedKey::Backspace);
            draw_once(&mut app);
            assert_table(&app, 2);
            assert_eq!(doc_text(&app), table);
            assert_eq!(
                app.live_caret_source(),
                Some(table.find("回放 / VOD").unwrap() + "回放 / VOD".len())
            );
            assert!(app.live_leaf().unwrap().table);
            app.run(Command::Undo);
            draw_once(&mut app);
            assert_table(&app, 2);
            assert_eq!(doc_text(&app), before_text);
            assert_eq!(app.editor.active().unwrap().selection, before);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn backspace_in_a_distant_indented_blank_line_does_not_touch_the_table_boundary() {
    for ending in ["\n", "\r\n"] {
        let table = SAMPLE.trim_end_matches('\n').replace('\n', ending);
        let original = format!("{table}{ending}{ending}{ending}  \t");
        let (mut app, dir) = live_doc("md-table-indented-gap", &original);
        app.start_live_editing();
        let end = original.chars().count();
        app.select(end, end);
        settle(&mut app);
        app.press_editor_key(NamedKey::Backspace);
        draw_once(&mut app);
        assert_table(&app, 2);
        let changed = doc_text(&app);
        let prefix = format!("{table}{ending}{ending}{ending}");
        assert!(
            changed.starts_with(&prefix),
            "不能越过可见空行删除表格行尾：{changed:?}"
        );
        assert!(changed.len() < original.len());
        assert_eq!(
            changed.matches('\n').count(),
            original.matches('\n').count()
        );
        assert!(app.live_caret_source().unwrap() >= prefix.len());
        assert!(app.live_leaf().is_none_or(|leaf| !leaf.table));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn table_boundary_navigation_does_not_intercept_selections_or_multiple_carets() {
    use winc_core::Selection;

    let original = format!("{SAMPLE}甲乙\n\n丙丁\n");
    let (mut app, dir) = live_doc("md-table-boundary-selection", &original);
    app.start_live_editing();
    let start = original[..original.find("甲乙").unwrap()].chars().count();
    app.select(start + 2, start);
    settle(&mut app);
    app.press_editor_key(NamedKey::Backspace);
    draw_once(&mut app);
    // 普通删除收回空段落的分隔行，不触发表格边界导航。
    assert_eq!(doc_text(&app), original.replace("甲乙\n", ""));
    assert_eq!(
        app.editor.active().unwrap().selection,
        Selection::point(start)
    );
    app.run(Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), original);

    // 主光标在表后段首，另一光标位于后一段内：两个位置都执行普通退格。
    let other = original[..original.find("丁").unwrap()].chars().count();
    app.editor
        .active_mut()
        .unwrap()
        .set_selections(vec![Selection::point(start), Selection::point(other)], 0);
    app.press_editor_key(NamedKey::Backspace);
    draw_once(&mut app);
    assert_eq!(
        doc_text(&app),
        original.replace("\n\n甲乙", "\n甲乙").replace("丙丁", "丁")
    );
    assert_eq!(app.editor.active().unwrap().selections().0.len(), 2);
    assert_eq!(
        app.editor.active().unwrap().selection,
        Selection::point(start - 1)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn backspace_after_quoted_and_list_tables_enters_the_cell_without_removing_the_container() {
    for (head, prefix, first_prefix) in [
        ("", "> ", "> "),
        ("", "> > ", "> > "),
        ("- 条目\n\n", "  ", "  "),
        ("", "  ", "- "),
    ] {
        for ending in ["\n", "\r\n"] {
            let table: String = SAMPLE
                .trim_end_matches('\n')
                .lines()
                .enumerate()
                .map(|(i, line)| {
                    let prefix = if i == 0 { first_prefix } else { prefix };
                    format!("{prefix}{line}\n")
                })
                .collect();
            let original = format!("{head}{table}\n").replace('\n', ending);
            let (mut app, dir) = live_doc("md-container-table-boundary", &original);
            app.start_live_editing();
            let end = original.chars().count();
            app.select(end, end);
            settle(&mut app);
            assert_table(&app, 2);
            app.press_editor_key(NamedKey::Backspace);
            draw_once(&mut app);
            assert_table(&app, 2);
            let changed = original.strip_suffix(ending).unwrap();
            assert_eq!(doc_text(&app), changed);
            let target = changed.find("回放 / VOD").unwrap() + "回放 / VOD".len();
            assert_eq!(app.live_caret_source(), Some(target));
            assert!(app.live_leaf().unwrap().table);
            app.run(Command::Undo);
            draw_once(&mut app);
            assert_table(&app, 2);
            assert_eq!(doc_text(&app), original);
            assert_eq!(
                app.editor.active().unwrap().selection,
                winc_core::Selection::point(end)
            );
            app.run(Command::Redo);
            type_text(&mut app, "X");
            draw_once(&mut app);
            assert_table(&app, 2);
            assert!(doc_text(&app).contains("回放 / VODX"));
            settle(&mut app);
            assert_table(&app, 2);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
