//! 预览选区的排他终点不能展开空行；整行选择和拖动保留源文本语义。

use super::*;
use crate::keymap::{Action, KeyCode, Mods, Stroke};
use winc_core::Selection;

fn geometry(app: &App) -> (Vec<f32>, f32, f32) {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    (
        laid.tops.clone(),
        app.preview.markdown.height,
        app.preview.markdown.scroll(),
    )
}

fn assert_geometry(app: &App, before: &(Vec<f32>, f32, f32)) {
    let after = geometry(app);
    assert_eq!(after.0.len(), before.0.len());
    for (a, b) in after.0.iter().zip(&before.0) {
        assert!((a - b).abs() < 0.5, "块位置改变：{before:?} -> {after:?}");
    }
    assert!(
        (after.1 - before.1).abs() < 0.5,
        "内容高度改变：{before:?} -> {after:?}"
    );
    assert!(
        (after.2 - before.2).abs() < 0.5,
        "滚动位置改变：{before:?} -> {after:?}"
    );
}

fn point_at(app: &App, needle: &str) -> (f32, f32) {
    let shown = crate::app::preview::markdown::laid::full_text(app).unwrap();
    point_of(app, shown[..shown.find(needle).unwrap()].chars().count())
}

fn press_again(app: &mut App, (x, y): (f32, f32)) {
    app.on_mouse_move(x, y);
    // 软件绘制一帧可能超过系统连击时限；只控制时钟，仍走真实鼠标按下/松开路径。
    if let Some(last) = &mut app.pointer.last_click {
        last.at = std::time::Instant::now();
    }
    app.on_mouse_down(MouseButton::Left);
}

fn selected(app: &App) -> String {
    let doc = app.editor.active().unwrap();
    doc.text_range(doc.selection.from(), doc.selection.to())
        .unwrap()
}

#[test]
fn triple_clicking_a_line_keeps_the_following_blocks_still() {
    for (source, expected) in [
        ("当前行 中文🙂\n\n下方段落", "当前行 中文🙂\n"),
        ("当前行 中文🙂\r\n\r\n下方段落", "当前行 中文🙂\r\n"),
        // 标题标记属于该叶子的原文；整行选择与复制保留既有语义。
        ("# 当前行 中文🙂\n\n下方段落", "# 当前行 中文🙂\n"),
        ("1. 当前行 中文🙂\n\n下方段落", "当前行 中文🙂\n"),
        ("> 当前行 中文🙂\n\n下方段落", "当前行 中文🙂\n"),
    ] {
        let (mut app, dir) = live_doc("md-line-selection-layout", source);
        let before = geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        let point = point_at(&app, "当前行");
        for count in 1..=3 {
            press_again(&mut app, point);
            assert_eq!(app.pointer.last_click.unwrap().count, count);
            paint(&mut app);
            assert_geometry(&app, &before);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_geometry(&app, &before);
        }
        assert_eq!(selected(&app), expected);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        assert_eq!(doc_text(&app), source);
        assert!(app.run_action(Action::Copy));
        assert_eq!(app.clipboard.copied.as_deref(), Some("当前行 中文🙂"));
        app.copy_source(false);
        assert_eq!(app.clipboard.copied.as_deref(), Some(expected));

        // 再次单击时，按住期间也不能把旧选区的下一空行展开。
        press_again(&mut app, point);
        paint(&mut app);
        assert_geometry(&app, &before);
        app.on_mouse_up(MouseButton::Left);
        settle(&mut app);
        assert_geometry(&app, &before);
        assert!(app.editor.active().unwrap().selection.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn triple_clicking_table_rows_keeps_the_table_rendered() {
    let source = "| 名称 | 状态 |\n|---|---|\n| 第一项 | 待办 |\n| 第二项 | 完成 |\n\n后文";
    for (needle, expected) in [
        ("名称", "| 名称 | 状态 |\n"),
        ("第一项", "| 第一项 | 待办 |\n"),
    ] {
        let (mut app, dir) = live_doc("md-table-row-selection-layout", source);
        let before = geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        let point = point_at(&app, needle);
        for count in 1..=3 {
            press_again(&mut app, point);
            assert_eq!(app.pointer.last_click.unwrap().count, count);
            paint(&mut app);
            assert_geometry(&app, &before);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_geometry(&app, &before);
        }
        assert_eq!(selected(&app), expected);
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 这些样本只含普通列表：Fill/Path 是圆点，不能选择的 Text 是序号。
/// 同时记录正文和标记的位置，避免仅检查总高度而漏掉重复圆点、源码或错误缩进。
fn list_items(app: &App) -> Vec<(String, bool, [f32; 4])> {
    use winc_typeset::Item;

    let laid = app.preview.markdown.layout.as_ref().unwrap();
    laid.blocks
        .iter()
        .zip(&laid.tops)
        .flat_map(|(block, top)| {
            block.block.items.iter().filter_map(move |item| match item {
                Item::Text {
                    text,
                    x,
                    baseline,
                    span,
                    ..
                } => Some((
                    text.to_string(),
                    span.is_none(),
                    [*x, top + baseline, 0.0, 0.0],
                )),
                Item::Fill { rect, .. } | Item::Path { rect, .. } => {
                    Some((String::new(), true, [rect.x, top + rect.y, rect.w, rect.h]))
                }
                _ => None,
            })
        })
        .collect()
}

#[test]
fn triple_clicking_at_the_end_of_adjacent_list_items_keeps_text_and_markers() {
    for (source, ending, words) in [
        ("- aaa\n- bbb", "\n", "aaa bbb"),
        ("- aaa\n- bbb\n", "\n", "aaa bbb"),
        ("- aaa\r\n- bbb", "\r\n", "aaa bbb"),
        ("- aaa\r\n- bbb\r\n", "\r\n", "aaa bbb"),
        ("1. aaa\r\n2. bbb\r\n", "\r\n", "aaa bbb"),
        ("- outer\r\n  - aaa\r\n  - bbb", "\r\n", "outer aaa bbb"),
    ] {
        let (mut app, dir) = live_doc("md-tight-list-line-selection", source);
        assert_eq!(doc_text(&app), source, "测试必须保留实际的 CRLF/LF");
        put_caret(&mut app, "aaa", true);
        app.start_live_editing();
        settle(&mut app);
        let caret = source.find("aaa").unwrap() + "aaa".len();
        assert_eq!(app.live_caret_source(), Some(caret));
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let (x, y, h) = laid.caret_point(caret).unwrap();
        let point = (
            laid.left + x,
            app.preview.markdown.area.y - app.preview.markdown.scroll() + y + h / 2.0,
        );
        assert_eq!(
            crate::app::preview::markdown::laid::source_at(&app, point.0, point.1),
            Some(caret),
            "真实鼠标位置应命中 aaa 尾部：{source:?}"
        );
        let before = geometry(&app);
        let items = list_items(&app);
        let revision = app.editor.active().unwrap().revision;
        assert_eq!(
            items.iter().filter(|(_, marker, _)| *marker).count(),
            words.split_whitespace().count()
        );
        let assert_rendered = |app: &App| {
            let shown = crate::app::preview::markdown::laid::full_text(app).unwrap();
            assert_eq!(
                shown.split_whitespace().collect::<Vec<_>>().join(" "),
                words,
                "选择不应泄露列表源码或复制相邻项：{source:?}: {shown:?}"
            );
            let now = list_items(app);
            assert_eq!(
                now.len(),
                items.len(),
                "正文与圆点/序号的数量应稳定：{source:?}\n{items:?}\n{now:?}"
            );
            for ((text, marker, position), (old_text, old_marker, old_position)) in
                now.iter().zip(&items)
            {
                assert_eq!((text, marker), (old_text, old_marker), "{source:?}");
                for (a, b) in position.iter().zip(old_position) {
                    assert!(
                        (a - b).abs() < 0.5,
                        "列表项位置变化：{source:?}\n{items:?}\n{now:?}"
                    );
                }
            }
            assert_geometry(app, &before);
            assert_eq!(doc_text(app), source);
            assert_eq!(app.editor.active().unwrap().revision, revision);
        };
        assert_rendered(&app);
        app.pointer.last_click = None;
        for count in 1..=3 {
            press_again(&mut app, point);
            assert_eq!(app.pointer.last_click.unwrap().count, count);
            paint(&mut app);
            assert_rendered(&app);
            app.on_mouse_up(MouseButton::Left);
            settle(&mut app);
            assert_rendered(&app);
        }
        assert_eq!(selected(&app), format!("aaa{ending}"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn keyboard_selection_across_a_line_ending_does_not_add_a_display_line() {
    for ending in ["\n", "\r\n"] {
        let source = format!("当前行 中文🙂{ending}{ending}下方段落");
        let (mut app, dir) = live_doc("md-keyboard-selection-layout", &source);
        put_caret(&mut app, "当前行", false);
        app.start_live_editing();
        settle(&mut app);
        let before = geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        app.run(Command::WholeLineEnd { extend: true });
        app.run(Command::MoveRight {
            word: false,
            extend: true,
        });
        settle(&mut app);
        assert_eq!(selected(&app), format!("当前行 中文🙂{ending}"));
        assert_eq!(
            app.live_caret_source(),
            Some("当前行 中文🙂".len() + ending.len())
        );
        assert_geometry(&app, &before);

        // 反向选区的活动端属于第一行，不能错误退到前一个字符。
        let selection = app.editor.active().unwrap().selection;
        app.select(selection.head, selection.anchor);
        settle(&mut app);
        assert_eq!(app.live_caret_source(), Some(0));
        assert_geometry(&app, &before);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        assert_eq!(doc_text(&app), source);

        // 删除仍使用真实的完整范围，包含换行；排版定位不能改变编辑语义。
        app.run(Command::Delete { word: false });
        assert_eq!(doc_text(&app), format!("{ending}下方段落"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn selecting_a_document_with_a_final_newline_keeps_its_height() {
    for (ending, trailing) in [("\n", 1), ("\r\n", 1), ("\n", 3)] {
        let source = format!(
            "当前行 中文🙂{ending}{ending}下方段落{}",
            ending.repeat(trailing)
        );
        let (mut app, dir) = live_doc("md-select-all-final-newline", &source);
        put_caret(&mut app, "当前行", false);
        app.start_live_editing();
        settle(&mut app);
        let before = geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        assert!(app.on_shortcut(Stroke {
            key: KeyCode::Char('a'),
            mods: Mods::from_winit(command_modifiers()),
        }));
        settle(&mut app);
        assert_eq!(selected(&app), source);
        assert_geometry(&app, &before);
        assert_eq!(app.live_caret_source(), Some(source.len()));
        assert_eq!(app.editor.active().unwrap().revision, revision);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn selection_endpoints_in_paragraph_separators_do_not_expand_them() {
    for (source, anchor, head) in [
        ("aa\n\nbb", 0, 4),
        ("aa\n\nbb", 4, 3),
        ("aa\n  \nbb", 0, 4),
        ("aa\n\n\nbb", 0, 5),
    ] {
        let (mut app, dir) = live_doc("md-selection-in-separator", source);
        app.start_live_editing();
        settle(&mut app);
        let before = geometry(&app);
        let revision = app.editor.active().unwrap().revision;
        app.select(anchor, head);
        settle(&mut app);
        assert_geometry(&app, &before);
        assert_eq!(
            app.editor.active().unwrap().selection,
            Selection::new(anchor, head)
        );
        assert_eq!(doc_text(&app), source);
        assert_eq!(app.editor.active().unwrap().revision, revision);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn dragging_to_the_next_paragraph_start_keeps_the_separator_height() {
    let source = "甲甲\n\n乙乙\n\n末段";
    let (mut app, dir) = live_doc("md-selection-drag-paragraph", source);
    let before = geometry(&app);
    let revision = app.editor.active().unwrap().revision;
    let from = point_at(&app, "甲甲");
    let to = point_at(&app, "乙乙");
    app.on_mouse_move(from.0, from.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(to.0, to.1);
    paint(&mut app);
    assert_eq!(selected(&app), "甲甲\n\n");
    assert_geometry(&app, &before);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_geometry(&app, &before);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().revision, revision);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn selections_after_code_and_tables_do_not_expand_a_gap() {
    for source in [
        "```text\ncode\n```\n\nafter\n\nlast",
        "| h |\n|---|\n| v |\n\nafter\n\nlast",
        "```text\ncode\n```\n",
        "| h |\n|---|\n| v |\n",
    ] {
        let (mut app, dir) = live_doc("md-selection-after-structured-block", source);
        // 非空选区的端点越过块末换行时，保留阅读排版，不露出围栏或表格源码。
        let before = geometry(&app);
        let rendered = crate::app::preview::markdown::laid::full_text(&app).unwrap();
        let revision = app.editor.active().unwrap().revision;
        let gap = source.find("\n\nafter").map_or(source.len(), |at| at + 1);
        let mut selections = vec![Selection::new(0, gap)];
        if let Some(after) = source.find("after") {
            selections.extend([Selection::new(0, after), Selection::new(after, gap)]);
        }
        for selection in selections {
            app.select(selection.anchor, selection.head);
            app.start_live_editing();
            settle(&mut app);
            assert_geometry(&app, &before);
            assert_eq!(app.editor.active().unwrap().selection, selection);
            assert_eq!(app.live_caret_source(), Some(selection.head));
            // 表格末端仍可映射到最后一个可见字；验证显示内容不变，不限制内部定位值。
            assert_eq!(
                crate::app::preview::markdown::laid::full_text(&app).unwrap(),
                rendered,
                "{source:?}: {selection:?}"
            );
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().revision, revision);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn navigation_resumes_when_a_selection_ends_in_hidden_whitespace() {
    use winit::keyboard::{Key, NamedKey};

    let source = "above\n\ncurrent\n  \nbelow";
    let (mut app, dir) = live_doc("md-selection-gap-navigation", source);
    let start = source.find("current").unwrap();
    let end = start + "current".len();
    let head = end + 2;
    let revision = app.editor.active().unwrap().revision;
    for (key, line) in [
        (NamedKey::Home, 2),
        (NamedKey::End, 2),
        (NamedKey::ArrowUp, 0),
        (NamedKey::ArrowDown, 4),
    ] {
        app.select(start, head);
        app.start_live_editing();
        settle(&mut app);
        // 活动端在分隔空行的空格里，原文位置确实没有排版几何，需使用布局位置继续导航。
        assert!(
            app.preview
                .markdown
                .layout
                .as_ref()
                .unwrap()
                .caret_point(head)
                .is_none()
        );
        assert!(app.markdown_key(&Key::Named(key), false));
        settle(&mut app);
        let doc = app.editor.active().unwrap();
        assert!(doc.selection.is_empty(), "{key:?}");
        assert_eq!(
            doc.text().pos_to_line_col(doc.selection.head).0,
            line,
            "{key:?}"
        );
        match key {
            NamedKey::Home => assert_eq!(doc.selection.head, start),
            NamedKey::End => assert_eq!(doc.selection.head, end),
            _ => {}
        }
        assert_eq!(doc.revision, revision);
        assert_eq!(doc_text(&app), source);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_actual_caret_on_a_blank_line_still_has_room_for_typing() {
    let source = "当前行\n\n下方段落";
    let (mut app, dir) = live_doc("md-blank-caret-still-edits", source);
    let before = geometry(&app);
    let pos = "当前行\n".chars().count();
    app.editor.active_mut().unwrap().selection = Selection::point(pos);
    app.start_live_editing();
    settle(&mut app);
    assert!(app.preview.markdown.height > before.1);
    assert!(
        app.preview
            .markdown
            .layout
            .as_ref()
            .unwrap()
            .caret_point("当前行\n".len())
            .is_some()
    );
    app.insert_typed_text("新段落".into());
    settle(&mut app);
    assert_eq!(doc_text(&app), "当前行\n\n新段落\n\n下方段落");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn triple_click_dragging_keeps_whole_lines_in_both_directions() {
    let source = "1. 第一行 alpha beta\n2. 第二行 alpha beta\n3. 第三行 alpha beta\n\n下方段落";
    let (mut app, dir) = live_doc("md-whole-line-drag", source);
    let revision = app.editor.active().unwrap().revision;
    let point = point_at(&app, "第二行");
    for count in 1..=3 {
        press_again(&mut app, point);
        assert_eq!(app.pointer.last_click.unwrap().count, count);
        paint(&mut app);
        if count < 3 {
            app.on_mouse_up(MouseButton::Left);
        }
    }
    assert_eq!(selected(&app), "第二行 alpha beta\n");
    let before = geometry(&app);

    // 第三次按下之后轻微移动，不得退化为按词选择。
    app.on_mouse_move(point.0 + 1.0, point.1);
    paint(&mut app);
    assert_eq!(selected(&app), "第二行 alpha beta\n");
    assert_geometry(&app, &before);

    let third = point_at(&app, "第三行");
    app.on_mouse_move(third.0, third.1);
    paint(&mut app);
    assert_eq!(selected(&app), "第二行 alpha beta\n3. 第三行 alpha beta\n");

    let first = point_at(&app, "第一行");
    app.on_mouse_move(first.0, first.1);
    paint(&mut app);
    assert_eq!(selected(&app), "第一行 alpha beta\n2. 第二行 alpha beta\n");
    assert!(
        app.editor.active().unwrap().selection.head < app.editor.active().unwrap().selection.anchor
    );
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_geometry(&app, &before);
    assert_eq!(doc_text(&app), source);
    assert_eq!(app.editor.active().unwrap().revision, revision);
    let _ = std::fs::remove_dir_all(dir);
}
