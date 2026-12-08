//! 表格预览的测试：工作表、列宽、滚动和单元格的选择。

use super::*;

mod shortcuts;
mod transitions;

/// 改变离屏窗口尺寸，重新排版并限制滚动位置。
fn resize_table_view(app: &mut App, size: (f32, f32)) {
    app.frame.renderer = Some(offscreen(app, (size.0, size.1), SCALE));
    app.relayout();
    app.clamp_scroll();
}

/// 表格在内容中的范围（含顶部留白）、表头高度及块内身份。
fn table_boxes(app: &App) -> Vec<(usize, usize, Rect, f32)> {
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    laid.blocks
        .iter()
        .enumerate()
        .flat_map(|(i, entry)| {
            let block = &entry.block;
            block.tables.iter().map(move |&k| {
                let k = k as usize;
                let winc_typeset::Item::Table { rect, rows, .. } = &block.items[k] else {
                    unreachable!()
                };
                (
                    i,
                    k,
                    Rect::new(
                        laid.left + rect.x,
                        laid.pad + laid.tops[i] + rect.y,
                        rect.w,
                        rect.h,
                    ),
                    rows[0],
                )
            })
        })
        .collect()
}

#[test]
fn deleting_formatted_text_stays_inside_the_rendered_table_cell() {
    for (source, original_cell) in [
        ("| **加粗** | keep |\r\n|---|---|\r\n", "**加粗**"),
        (
            "> | first | second |\r\n> |---|---|\r\n> | a\\|b | ==加粗== |\r\n",
            "==加粗==",
        ),
    ] {
        for word in [false, true] {
            let (mut app, dir) = live_doc("md-remove-cell-format", source);
            put_caret(&mut app, original_cell, true);
            let original_caret = app.editor.active().unwrap().selection;
            if word {
                super::backspace_marks::word_backspace(&mut app, true);
            } else {
                super::backspace_marks::backspace(&mut app);
                assert_eq!(doc_text(&app), source.replace("加粗", "加"));
                super::backspace_marks::backspace(&mut app);
            }
            assert_eq!(doc_text(&app), source.replace(original_cell, ""));
            for _ in 0..if word { 1 } else { 2 } {
                app.run(winc_editor::Command::Undo);
                settle(&mut app);
            }
            assert_eq!(doc_text(&app), source);
            assert_eq!(app.editor.active().unwrap().selection, original_caret);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn pinned_header(app: &App) -> Option<crate::app::preview::markdown::laid::StickyHeader> {
    let md = &app.preview.markdown;
    md.layout
        .as_ref()
        .unwrap()
        .sticky_header(md.area, md.scroll(), md.motion.as_ref())
}

fn table_scroll_to(app: &mut App, y: f32) {
    app.preview.markdown.motion = None;
    // 分栏测试手动滚右侧，左侧保持不动。
    if let (Some(doc), Some(laid)) = (app.editor.active(), app.preview.markdown.layout.as_ref()) {
        app.preview.markdown.synced = Some((
            doc.id,
            doc.scroll_line,
            laid.height() - app.preview.markdown.area.h,
        ));
    }
    app.preview.markdown.scroll_to(y);
    paint(app);
}

/// 表头覆盖到字形裁剪的最外层物理像素；125%/175% 下预览顶边落在半像素处。
#[test]
fn pinned_headers_cover_body_glyphs_at_fractional_pixel_edges() {
    const BODY: &str = "MMMMMMMMMMMMMMMMMM";
    let dir = sample_folder("sticky-table-pixel-edge");
    let path = dir.join("table.md");
    let body = format!("| {BODY} |\n").repeat(30);
    let text = format!("| MMMMMMMMMMMMMMMMMMMMMMMM |\n|---|\n| |\n| |\n{body}");
    std::fs::write(&path, text).unwrap();

    // 与正常 paint 一样走整个应用绘制入口；滚动只需绘制一帧，无需再次计算悬停。
    let draw_at = |app: &mut App, scroll: f32| {
        app.preview.markdown.motion = None;
        app.preview.markdown.scroll_to(scroll);
        let mut renderer = app.frame.renderer.take().unwrap();
        app.declare_base(&mut renderer);
        renderer.draw(|frame| view::draw(app, frame));
        app.frame.renderer = Some(renderer);
        assert!((app.preview.markdown.scroll() - scroll).abs() < 0.01);
    };
    // 取表头中部的顶端三行，避开圆角、边框和右侧滚动条；这个高度还未到表头文字。
    let top_pixels = |app: &App, scale: f32| {
        let head = pinned_header(app).expect("表头已经吸顶");
        assert!((head.rect.y - app.preview.markdown.area.y).abs() < 0.01);
        let x0 = ((head.rect.x + head.rect.w * 0.25) * scale).ceil() as usize;
        let x1 = ((head.rect.x + head.rect.w * 0.65) * scale).floor() as usize;
        let y0 = (head.rect.y * scale).floor() as usize;
        assert!(x1 > x0);
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        (y0..y0 + 3)
            .flat_map(|y| {
                let start = y * image.width as usize;
                image.pixels[start + x0..start + x1].iter().copied()
            })
            .collect::<Vec<_>>()
    };

    for dark in [false, true] {
        let mut app = app_with(&path, dark);
        app.editor.active_mut().unwrap().set_locked(true);
        paint(&mut app);
        app.set_preview_mode(PreviewMode::Preview);
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            app.frame.renderer = Some(offscreen(&app, (800.0, 480.0), scale));
            app.measure_fonts();
            settle(&mut app);
            // 使用真实标题栏高度；46 * 1.25 = 57.5，旧的底色 round 比字形 clip floor 少一行。
            assert_eq!(app.preview.markdown.area.y, crate::theme::TOP_BAR_END);
            let (block, item, table, header_h) = table_boxes(&app)[0];
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            let winc_typeset::Item::Table { rows, .. } = &laid.blocks[block].block.items[item]
            else {
                unreachable!()
            };
            let reference_scroll = table.y + header_h + rows[1] / 2.0;
            let body_baseline = laid.blocks[block]
                .block
                .items
                .iter()
                .find_map(|item| match item {
                    winc_typeset::Item::Text { baseline, text, .. } if &**text == BODY => {
                        Some(laid.pad + laid.tops[block] + baseline)
                    }
                    _ => None,
                })
                .expect("真实正文行已排版");
            // 同一张表的空单元格提供无字的底层参考，列宽和表头排版完全一致。
            draw_at(&mut app, reference_scroll);
            let reference = top_pixels(&app, scale);
            // 把密集字形的不同高度逐次滚过视口顶边，防止只测试到行间空白而漏检。
            for phase in [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0] {
                draw_at(&mut app, body_baseline - phase / scale);
                assert_eq!(
                    top_pixels(&app, scale),
                    reference,
                    "表头顶边不得透出正文：dark={dark}, scale={scale}, phase={phase}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn table_headers_pin_push_out_and_switch_between_nested_tables() {
    let rows = "| cell | value |\n".repeat(30);
    let first = format!("| First | Value |\n|---|---|\n{rows}");
    let second = format!("| Second | Value |\n|---|---|\n{rows}");
    let nested = first
        .lines()
        .map(|line| format!("> {line}\n"))
        .collect::<String>();
    let text = format!(
        "Before\n\n{nested}\nBetween\n\n{second}\n{}",
        "After\n\n".repeat(35)
    );
    for mode in [PreviewMode::Preview, PreviewMode::Split] {
        let (mut app, dir) = live_doc("sticky-table-lifetime", &text);
        app.set_preview_mode(mode);
        settle(&mut app);
        let tables = table_boxes(&app);
        assert_eq!(tables.len(), 2);
        assert!(pinned_header(&app).is_none());
        for (block, item, rect, height) in tables {
            table_scroll_to(&mut app, rect.y + height + 20.0);
            let head = pinned_header(&app).expect("正文滚过表头后吸顶");
            assert_eq!((head.block, head.item), (block, item));
            assert!((head.rect.y - app.preview.markdown.area.y).abs() < 0.1);
            assert!((head.rect.h - height).abs() < 0.1);
            table_scroll_to(&mut app, rect.bottom() - height / 2.0);
            let head = pinned_header(&app).expect("表格底部推出表头");
            assert!((head.rect.h - height / 2.0).abs() < 0.1);
            table_scroll_to(&mut app, rect.bottom() + 1.0);
            assert!(pinned_header(&app).is_none(), "表格离开后不留下表头");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn pinned_table_headers_map_clicks_and_edit_without_jumping() {
    use crate::app::preview::markdown::laid;
    let text = format!(
        "Before\n\n| Header | Other |\n|---|---|\n{}\nAfter\n",
        "| body | value |\n".repeat(40)
    );
    let (mut app, dir) = live_doc("sticky-table-edit", &text);
    let (_, _, rect, height) = table_boxes(&app)[0];
    table_scroll_to(&mut app, rect.y + height + 80.0);
    let head = pinned_header(&app).unwrap();
    let source = text.find("Header").unwrap() + 2;
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let (x, y, h) = laid.caret_point(source).unwrap();
    let point = (
        laid.left + x,
        app.preview.markdown.area.y - app.preview.markdown.scroll() + y + h / 2.0 + head.delta,
    );
    assert_eq!(laid::source_at(&app, point.0, point.1), Some(source));
    let scroll = app.preview.markdown.scroll();
    super::click(&mut app, point);
    settle(&mut app);
    assert_eq!(app.live_caret_source(), Some(source));
    assert!((app.preview.markdown.scroll() - scroll).abs() < 0.5);
    assert!(pinned_header(&app).is_some());
    app.run(winc_editor::Command::Insert("X".into()));
    settle(&mut app);
    assert!(doc_text(&app).contains("HeXader"));
    assert!((app.preview.markdown.scroll() - scroll).abs() < 0.5);
    let caret = app.ime.cursor.expect("吸顶表头中的编辑光标");
    let head = pinned_header(&app).unwrap();
    assert!(head.rect.contains(caret.x, caret.y + caret.h / 2.0));
    app.run(winc_editor::Command::Undo);
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pinned_headers_follow_horizontal_scroll_and_readonly_selection() {
    use crate::app::preview::markdown::laid;
    let labels: Vec<_> = (0..14).map(|i| format!("Header{i}")).collect();
    let row = format!("| {} |\n", labels.join(" | "));
    let delimiter = format!("| {} |\n", vec!["---"; labels.len()].join(" | "));
    let body = format!("| {} |\n", vec!["value"; labels.len()].join(" | "));
    let text = format!("Before\n\n{row}{delimiter}{}", body.repeat(35));
    let (mut app, dir) = live_doc("sticky-table-horizontal", &text);
    resize_table_view(&mut app, (640.0, 480.0));
    app.editor.active_mut().unwrap().set_locked(true);
    settle(&mut app);
    let (_, _, rect, height) = table_boxes(&app)[0];
    table_scroll_to(&mut app, rect.y + height + 30.0);
    let head = pinned_header(&app).unwrap();
    let point = (head.rect.x + 20.0, head.rect.y + head.rect.h / 2.0);
    let first = laid::source_at(&app, point.0, point.1).unwrap();
    assert!(laid::scroll_table(&mut app, point.0, point.1, -160.0));
    paint(&mut app);
    let second = laid::source_at(&app, point.0, point.1).unwrap();
    assert!(second > first, "表头和正文使用同一横向滚动量");
    assert!(second < text.find('\n').unwrap() + 2 + row.len());
    let before = laid::offset_at(&app, point.0, point.1).unwrap();
    super::click(&mut app, point);
    assert_eq!(app.preview.markdown.selection, Some((before, before)));
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn headerless_html_and_headers_taller_than_the_view_scroll_naturally() {
    let html = format!(
        "<table><tr><td>first</td><td>other</td></tr>{}</table>\n\nAfter\n",
        "<tr><td>body</td><td>value</td></tr>".repeat(30)
    );
    let (mut app, dir) = live_doc("sticky-table-no-header", &html);
    let (_, _, rect, height) = table_boxes(&app)[0];
    table_scroll_to(&mut app, rect.y + height + 20.0);
    assert!(pinned_header(&app).is_none());
    let _ = std::fs::remove_dir_all(&dir);

    let text = format!(
        "| {} | B |\n|---|---|\n{}",
        "多行表头".repeat(300),
        "| body | value |\n".repeat(20)
    );
    let (mut app, dir) = live_doc("sticky-table-tall-header", &text);
    resize_table_view(&mut app, (500.0, 300.0));
    settle(&mut app);
    let (_, _, rect, height) = table_boxes(&app)[0];
    assert!(height >= app.preview.markdown.area.h);
    table_scroll_to(&mut app, rect.y + height + 10.0);
    assert!(pinned_header(&app).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clicking_an_empty_table_cell_puts_the_caret_in_it() {
    let (mut app, dir) = live_doc(
        "md-table-empty",
        "前文\n\n| a | b |\n|---|---|\n| c |  |\n|  |  |\n\n后文\n",
    );
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let at = |c: char| shown.chars().position(|s| s == c).unwrap();
    let (a, b, c) = (
        point_of(&app, at('a')),
        point_of(&app, at('b')),
        point_of(&app, at('c')),
    );
    let row = c.1 - a.1;
    let click = |app: &mut App, (x, y): (f32, f32)| {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        app.on_mouse_up(MouseButton::Left);
        settle(app);
    };
    // 新增行、列中的空单元格：光标进入被点击的单元格，不进入相邻的非空单元格。
    click(&mut app, (b.0 + 8.0, c.1 + 4.0));
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | b |\n|---|---|\n| c | | |\n|  |  |\n\n后文\n"
    );
    click(&mut app, (c.0 + 8.0, c.1 + row + 4.0));
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | b |\n|---|---|\n| c |  |\n| | |  |\n\n后文\n"
    );
    click(&mut app, (b.0 + 8.0, c.1 + row + 4.0));
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | b |\n|---|---|\n| c |  |\n|  | | |\n\n后文\n"
    );
    // 点击非空单元格中的空白处：光标仍在该单元格。
    click(&mut app, (a.0 - 6.0, a.1 + 4.0));
    assert_eq!(
        with_caret(&app),
        "前文\n\n| |a | b |\n|---|---|\n| c |  |\n|  |  |\n\n后文\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clicking_the_lower_half_of_a_tall_empty_cell_keeps_the_caret_in_that_cell() {
    use crate::app::preview::markdown::laid;
    use winc_preview::markdown::cells;

    let source = "### 调料\n\n\
| 名称 | 评价<br>最高五🌟<br>🌶️：辣<br>🧂：咸<br>🍋：酸 | 参考价（元）/含量（g） | 配料表 | 营养成分表（项目 - 每100g含量 - NRV%） |\n\
| --- | --- | --- | --- | --- |\n\
| 翠宏 香辣蘸料    | 🌟🌟🌟🌟⭐<br>🌶️🌶️🌶️、🧂🧂🧂<br>拌✅、汤✅ |  | 辣椒、味精、鲜味固态复合调味料、菜籽油、豌豆、大豆、花生、花椒、食用盐、芝麻、香辛料调味品、鸡精调味料、白砂糖、孜然 |  |\n\
| 翠宏 麻辣蘸料 | 🌟🌟🌟🌟⭐<br>🌶️、🧂<br>拌✅、汤✅ |  |  |  |\n";
    let row_start = source.find("| 翠宏 香辣蘸料").unwrap();
    let row = source[row_start..].lines().next().unwrap();
    let expected = row_start + cells::cells(row)[4].content.start;
    let cell_box = |app: &App| {
        let (block, item, ..) = table_boxes(app)[0];
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let mut cell = crate::view::preview::markdown::tests::table_cells(app)[1][4];
        cell.x -= laid.shift(block, item).0;
        cell
    };

    for (width, zoom, horizontal) in [(980.0, 100, false), (320.0, 125, true)] {
        let (mut app, dir) = live_doc("md-table-tall-empty-cell", source);
        app.config.ui_animations = Some(false);
        // live_doc 会打开父目录；固定预览宽度，避免侧栏挤占窄视口。
        app.set_sidebar(false);
        resize_table_view(&mut app, (width, 1000.0));
        app.config.ui_zoom = Some(zoom);
        app.apply_zoom();
        settle(&mut app);
        if horizontal {
            let area = app.preview.markdown.area;
            let y = cell_box(&app).y + 10.0;
            assert!(laid::scroll_table(
                &mut app,
                area.x + area.w / 2.0,
                y,
                -10000.0
            ));
            settle(&mut app);
        }
        let cell = cell_box(&app);
        assert!(cell.h > app.fonts.line_height * 2.0, "{cell:?}");
        for vertical in [0.2, 0.65, 0.93] {
            for horizontal in [0.2, 0.8] {
                let cell = cell_box(&app);
                let md = &app.preview.markdown;
                let y = cell.y + cell.h * vertical;
                // 缩放后高行可能超出视口；滚动到同一格内比例处，再读取窗口坐标。
                let scroll = (md.scroll() + y - (md.area.y + md.area.h / 2.0))
                    .clamp(0.0, (md.height - md.area.h).max(0.0));
                table_scroll_to(&mut app, scroll);
                settle(&mut app);
                let cell = cell_box(&app);
                let at = (cell.x + cell.w * horizontal, cell.y + cell.h * vertical);
                let area = app.preview.markdown.area;
                assert!(
                    area.contains(at.0, at.1),
                    "zoom={zoom}, vertical={vertical}, horizontal={horizontal}, cell={cell:?}, area={area:?}, click={at:?}"
                );
                assert_eq!(laid::source_at(&app, at.0, at.1), Some(expected));
                super::click(&mut app, at);
                settle(&mut app);
                assert_eq!(app.live_caret_source(), Some(expected));
                // 源位置正确仍可能画错：必须检查真实编辑光标也留在被点击的格内。
                let caret = app.ime.cursor.expect("空单元格中的编辑光标");
                let cell = cell_box(&app);
                assert!(
                    cell.contains(caret.x, caret.y + caret.h / 2.0),
                    "zoom={zoom}, click={at:?}, cell={cell:?}, caret={caret:?}"
                );
            }
        }
        app.run(winc_editor::Command::Insert("盐".into()));
        settle(&mut app);
        let mut edited = source.to_owned();
        edited.insert(expected, '盐');
        assert_eq!(doc_text(&app), edited);
        app.run(winc_editor::Command::Undo);
        assert_eq!(doc_text(&app), source);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn every_table_cell_takes_one_click_from_anywhere() {
    use winc_preview::markdown::cells;
    let filler = "前文\n\n".repeat(40);
    let table = "| 名称 | `code` | **粗** |\n|:--|:-:|--:|\n| 中文内容比较长的一格 |  | x |\n\
                 |  |  |  |\n";
    let (mut app, dir) = live_doc(
        "md-table-every",
        &format!("{filler}上面 **粗** 段\n\n{table}\n下面 `码` 段\n\n{filler}"),
    );
    app.preview.markdown.frozen = Some(crate::app::animation::MARKDOWN_MOTION / 2);
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let a = shown
        .find("名称")
        .map(|b| shown[..b].chars().count())
        .unwrap();
    let top = crate::app::preview::markdown::laid::offset_top(&app, a).unwrap();
    app.preview
        .markdown
        .scroll_to(top - app.preview.markdown.area.h / 2.0);
    settle(&mut app);
    let start = doc_text(&app).find("| 名称").unwrap();
    // 光标所在的行号（不计 `|---|`）和列号。
    let cell_of = |app: &App| {
        let text = doc_text(app);
        let caret = app.live_caret_source()?;
        let mut at = start;
        let mut row = 0;
        for line in text[start..].split('\n').take(4) {
            if (at..=at + line.len()).contains(&caret) {
                let col = cells::cells(line)
                    .iter()
                    .position(|c| caret - at <= c.segment.end)?;
                return Some((row, col));
            }
            if !cells::is_delimiter(line) {
                row += 1;
            }
            at += line.len() + 1;
        }
        None
    };
    let click = |app: &mut App, (x, y): (f32, f32)| {
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        paint(app);
        app.on_mouse_move(x + 1.0, y + 1.0);
        paint(app);
        app.on_mouse_up(MouseButton::Left);
        settle(app);
    };
    let grid = crate::view::preview::markdown::tests::table_cells(&app);
    assert_eq!((grid.len(), grid[0].len()), (3, 3));
    let mut failures = Vec::new();
    for from in ["上面", "下面", "x"] {
        for r in 0..3 {
            for c in 0..3 {
                put_caret(&mut app, from, true);
                let scroll = app.preview.markdown.scroll();
                let grid = crate::view::preview::markdown::tests::table_cells(&app);
                let cell = grid[r][c];
                // 单元格中部和左侧（空单元格的光标位于左侧）。
                for (x, y) in [
                    (cell.x + cell.w / 2.0, cell.y + cell.h / 2.0),
                    (cell.x + 3.0, cell.y + cell.h / 2.0),
                ] {
                    click(&mut app, (x, y));
                    let got = cell_of(&app);
                    let moved = app.preview.markdown.scroll() - scroll;
                    // 点击单元格不显示标记，块不应滑动。
                    let motion = app
                        .preview
                        .markdown
                        .motion
                        .as_ref()
                        .is_some_and(|m| m.from.iter().any(|d| d.abs() >= 0.5));
                    if got != Some((r, c)) || moved != 0.0 || motion {
                        failures.push(format!(
                            "从 {from} 点 ({r},{c}) 于 ({x:.0},{y:.0})：进了 {got:?}，\
                             滚了 {moved}，滑动 {motion}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tables_are_edited_cell_by_cell() {
    use winit::keyboard::{Key, NamedKey};
    let tab = Key::Named(NamedKey::Tab);

    let (mut app, dir) = live_doc("md-cells", "| a | b |\n|---|---|\n| **粗** | d |\n\n后文\n");
    put_caret(&mut app, "粗", false);
    app.run(winc_editor::Command::Insert("很".into()));
    paint(&mut app);
    // 光标所在单元格实时更新文字，语法标记和表格分隔符仍然隐藏。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert!(shown.contains("很粗") && !shown.contains("**"), "{shown}");
    assert!(
        !shown.contains("|---|") && !shown.contains("| a |"),
        "{shown}"
    );
    let selected = |app: &App| {
        let doc = app.editor.active().unwrap();
        let rope = doc.text().rope().unwrap();
        rope.slice(doc.selection.from()..doc.selection.to())
            .to_string()
    };
    // Tab 选中下一格，在最后一格按 Tab 新增一行；⇧Tab 返回上一格。
    assert!(app.markdown_key(&tab, false));
    assert_eq!(selected(&app), "d");
    settle(&mut app);
    assert!(app.markdown_key(&tab, false));
    assert_eq!(
        with_caret(&app),
        "| a | b |\n|---|---|\n| **很粗** | d |\n| | |  |\n\n后文\n"
    );
    settle(&mut app);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    assert!(app.markdown_key(&tab, false));
    app.pointer.modifiers = winit::keyboard::ModifiersState::empty();
    assert_eq!(selected(&app), "d");
    settle(&mut app);
    // 回车到下一行的同一列。
    assert!(app.markdown_key(&Key::Named(NamedKey::Enter), false));
    assert_eq!(
        with_caret(&app),
        "| a | b |\n|---|---|\n| **很粗** | d |\n|  | | |\n\n后文\n"
    );
    // 位于表头下方的分隔行上：整张表显示原文，Tab 交给编辑区。
    put_caret(&mut app, "|---", true);
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("|---|")
    );
    assert!(!app.markdown_key(&tab, false));

    let _ = std::fs::remove_dir_all(&dir);
}

/// 末格扩行的内部插入点在尾部 | 之后；撤销/重做必须回到用户单元格，表格始终保持排版。
#[test]
fn table_row_keys_restore_cells_through_undo_and_redo() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::KeyCode;
    use winit::keyboard::NamedKey;

    use_vscode_keys();
    let rendered = |app: &App| {
        assert_eq!(
            app.editor.active().unwrap().preview_mode(),
            PreviewMode::Preview
        );
        assert_eq!(table_boxes(app).len(), 1, "撤销/重做之后仍应排版为表格");
        let shown = crate::app::preview::markdown::laid::full_text(app).unwrap();
        assert!(!shown.contains("|---|"), "表格不应退回原文：{shown}");
    };
    for ending in ["\n", "\r\n"] {
        for key in [NamedKey::Tab, NamedKey::Enter] {
            let original = "| A | B |\n|---|---|\n| 甲 | 末格 |\n\n后文\n".replace('\n', ending);
            let (mut app, dir) = live_doc("md-table-row-history", &original);
            put_caret(&mut app, "末格", false);
            // 原来选中了末格的内容，Undo 不能只还原为行尾光标。
            let from = original[..original.find("末格").unwrap()].chars().count();
            app.select(from, from + 2);
            settle(&mut app);
            let before = app.editor.active().unwrap().selection;
            app.press_editor_key(key);
            settle(&mut app);
            rendered(&app);
            let first_text = doc_text(&app);
            let first_after = app.editor.active().unwrap().selection;
            let column = if key == NamedKey::Tab { 2 } else { 5 };
            assert_eq!(
                app.editor
                    .active()
                    .unwrap()
                    .text()
                    .pos_to_line_col(first_after.head),
                (3, column),
                "Tab 到新行首格，Enter 到新行同一列"
            );
            assert_ne!(first_text, original);
            assert!(!first_text.contains("\r\r\n"));
            if key == NamedKey::Tab {
                // Tab 的目标是新增行首格；移到末格再扩一行。
                app.press_editor_key(NamedKey::Tab);
                settle(&mut app);
            }
            let second_before = app.editor.active().unwrap().selection;
            app.press_editor_key(key);
            settle(&mut app);
            rendered(&app);
            let second_text = doc_text(&app);
            let second_after = app.editor.active().unwrap().selection;
            assert_eq!(
                app.editor
                    .active()
                    .unwrap()
                    .text()
                    .pos_to_line_col(second_after.head),
                (4, column)
            );
            assert_ne!(second_text, first_text);
            for (expected, selection) in [(&first_text, second_before), (&original, before)] {
                assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
                settle(&mut app);
                assert_eq!(&doc_text(&app), expected);
                assert_eq!(app.editor.active().unwrap().selection, selection);
                rendered(&app);
            }
            for (expected, selection) in [(&first_text, first_after), (&second_text, second_after)]
            {
                assert!(press(&mut app, &["cmd", "shift"], KeyCode::Char('z')));
                settle(&mut app);
                assert_eq!(&doc_text(&app), expected);
                assert_eq!(app.editor.active().unwrap().selection, selection);
                rendered(&app);
            }
            // 同一撤销记录在源码模式执行，不得擅自切回预览。
            app.set_preview_mode(PreviewMode::Source);
            assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
            settle(&mut app);
            assert_eq!(
                app.editor.active().unwrap().preview_mode(),
                PreviewMode::Source
            );
            assert_eq!(doc_text(&app), first_text);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// 对齐工具实际修改分隔行；内部替换选区不能成为 Undo 的恢复位置。
#[test]
fn table_alignment_undo_keeps_the_original_cell_selection() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::KeyCode;

    use_vscode_keys();
    let original = "| A | B |\r\n|---|---|\r\n| 甲 | 末格 |\r\n";
    let (mut app, dir) = live_doc("md-table-align-history", original);
    put_caret(&mut app, "末格", false);
    let before = app.editor.active().unwrap().selection;
    assert!(app.live_table_tool("center"));
    settle(&mut app);
    let aligned = doc_text(&app);
    let after = app.editor.active().unwrap().selection;
    assert_ne!(aligned, original);
    assert!(aligned.contains(":---:"));
    assert!(!aligned.contains("\r\r\n"));
    assert_eq!(table_boxes(&app).len(), 1);
    for _ in 0..2 {
        assert!(press(&mut app, &["cmd"], KeyCode::Char('z')));
        settle(&mut app);
        assert_eq!(doc_text(&app), original);
        assert_eq!(app.editor.active().unwrap().selection, before);
        assert_eq!(table_boxes(&app).len(), 1);
        assert!(press(&mut app, &["cmd", "shift"], KeyCode::Char('z')));
        settle(&mut app);
        assert_eq!(doc_text(&app), aligned);
        assert_eq!(app.editor.active().unwrap().selection, after);
        assert_eq!(table_boxes(&app).len(), 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_table_toolbar_adds_aligns_and_deletes() {
    use crate::app::snapshot::editor::navigation::press;
    use crate::keymap::KeyCode;

    use_vscode_keys();
    let (mut app, dir) = live_doc(
        "md-table-tools",
        "前文\n\n| a | b |\n|---|---|\n| c | d |\n\n后文\n",
    );
    put_caret(&mut app, "c", true);
    // 从正文单元格点工具栏，插入列后光标移到该列的表头格。
    let click = |app: &mut App, op: &str| {
        let url = format!("{}{op}", crate::app::preview::markdown::laid::TABLE);
        let (rect, ..) = app
            .hits
            .markdown_links
            .iter()
            .find(|(_, u, _)| *u == url)
            .cloned()
            .unwrap_or_else(|| panic!("工具栏上有 {op}"));
        super::click(app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        settle(app);
    };
    click(&mut app, "column");
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | | | b |\n|---|---|---|\n| c |  | d |\n\n后文\n"
    );
    click(&mut app, "center");
    assert!(doc_text(&app).contains("|---|:---:|---|"));
    // 再次点击已选中的对齐方式：取消对齐。
    click(&mut app, "none");
    assert!(doc_text(&app).contains("|---|---|---|"));
    click(&mut app, "delete-column");
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | |b |\n|---|---|\n| c | d |\n\n后文\n"
    );
    // ⌘↩ 在下方插入一行，⌘⇧⌫ 删除当前行；一次撤销即可恢复。
    assert!(press(&mut app, &["cmd"], KeyCode::Enter));
    settle(&mut app);
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | b |\n|---|---|\n| | |  |\n| c | d |\n\n后文\n"
    );
    assert!(press(&mut app, &["cmd", "shift"], KeyCode::Backspace));
    settle(&mut app);
    assert_eq!(
        with_caret(&app),
        "前文\n\n| a | b |\n|---|---|\n| |c | d |\n\n后文\n"
    );
    click(&mut app, "delete");
    assert_eq!(doc_text(&app), "前文\n\n\n后文\n");
    app.run(winc_editor::Command::Undo);
    assert!(doc_text(&app).contains("| c | d |"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：展开的标题列表覆盖宽表格的水平滚动条时，鼠标在列表内经过该滚动条，列表收起。
#[test]
fn the_heading_list_stays_open_over_a_table_scrollbar() {
    use crate::app::preview::markdown::TocTarget;

    let head = format!("|{}", " 很长的列标题 |".repeat(24));
    let rule = format!("|{}", "---|".repeat(24));
    let row = format!("|{}", " 单元格 |".repeat(24));
    let headings: String = (1..=12)
        .map(|i| format!("## 第 {i} 节\n\n正文\n\n"))
        .collect();
    let (mut app, dir) = live_doc(
        "md-toc-table",
        &format!("# 标题\n\n{head}\n{rule}\n{row}\n\n{headings}"),
    );
    app.config.markdown_toc = Some(true);
    settle(&mut app);
    // 表格的滚动条在鼠标经过该表格后开始响应点击，鼠标经过另一个表格后不再响应。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let cell = point_of(&app, shown[..shown.find("单元格").unwrap()].chars().count());
    app.on_mouse_move(cell.0, cell.1);
    paint(&mut app);
    let bars = (app.hits.markdown_toc.iter())
        .find(|(_, t)| *t == TocTarget::Bars)
        .unwrap()
        .0;
    rest_on_toc(&mut app, bars.x + 4.0, bars.y + 10.0);
    settle(&mut app);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));

    let bar = app.hits.markdown_table_bar.expect("表格有滚动条");
    // 标题列表展开后有两个 `Bars` 区域：指示条和覆盖其上的卡片，卡片的宽度较大。
    let card = (app.hits.markdown_toc.iter())
        .filter(|(_, t)| *t == TocTarget::Bars)
        .map(|(rect, _)| *rect)
        .max_by(|a, b| a.w.total_cmp(&b.w))
        .unwrap();
    let edge = (bar.track.x + 4.0, bar.track.bottom() - 4.0);
    assert!(card.contains(edge.0, edge.1), "{card:?} {:?}", bar.track);
    app.on_mouse_move(edge.0, edge.1);
    paint(&mut app);
    assert!(
        matches!(app.pointer.hover, Hover::MarkdownToc(_)),
        "{:?}",
        app.pointer.hover
    );
    assert!(
        app.hits
            .markdown_toc
            .iter()
            .any(|(_, t)| *t != TocTarget::Bars)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：预览中鼠标在表格的水平滚动条和标题指示条上时显示箭头，在表格的文字上显示文本光标。
#[test]
fn the_text_cursor_leaves_the_table_scrollbar_and_heading_bars() {
    use crate::app::preview::markdown::TocTarget;
    use winit::window::CursorIcon;

    let head = format!("|{}", " 很长的列标题 |".repeat(24));
    let rule = format!("|{}", "---|".repeat(24));
    let row = format!("|{}", " 单元格 |".repeat(24));
    let (mut app, dir) = live_doc(
        "md-cursor-bars",
        &format!("# 标题\n\n{head}\n{rule}\n{row}\n\n## 第二节\n\n正文\n"),
    );
    app.config.markdown_toc = Some(true);
    settle(&mut app);
    let cursor = |app: &mut App, (x, y): (f32, f32)| {
        app.on_mouse_move(x, y);
        paint(app);
        app.pointer.cursor_icon
    };
    // 鼠标经过表格之后，表格的滚动条才响应。
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let cell = point_of(&app, shown[..shown.find("单元格").unwrap()].chars().count());
    assert_eq!(cursor(&mut app, cell), CursorIcon::Text);
    let bar = app.hits.markdown_table_bar.expect("表格有滚动条");
    let edge = (bar.track.x + 4.0, bar.track.bottom() - 4.0);
    assert_eq!(cursor(&mut app, edge), CursorIcon::Default);
    let bars = (app.hits.markdown_toc.iter())
        .find(|(_, t)| *t == TocTarget::Bars)
        .unwrap()
        .0;
    assert_eq!(
        cursor(&mut app, (bars.x + 4.0, bars.y + 10.0)),
        CursorIcon::Default
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 表格只随正文宽度重排：两侧留白变化不改变列宽，正文变窄则优先换行；换行后仍能点击编辑。
#[test]
fn tables_wrap_within_the_body_and_ignore_unused_margins() {
    use crate::view::preview::markdown::tests::table_cells;
    use winc_config::TextWidth;

    let chinese = format!(
        "{}这里点击{}",
        "自动换行的中文说明".repeat(4),
        "后续内容完整显示".repeat(12)
    );
    let english = "Detailed descriptions adapt to the available width. ".repeat(12);
    let markdown =
        format!("| ID | 中文说明 | English |\n|---|---|---|\n| 1 | {chinese} | {english} |\n");
    let (mut app, dir) = live_doc("md-table-responsive", &markdown);
    app.config.ui_animations = Some(false);
    app.config.markdown_line_numbers = Some(false);
    let grid = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        assert!(
            laid.blocks
                .iter()
                .all(|entry| entry.block.scrolls.is_empty())
        );
        let cells = table_cells(app);
        assert_eq!((cells.len(), cells[0].len()), (2, 3));
        assert!((cells[0][0].x - laid.left).abs() < 1.0);
        assert!(cells[0][2].right() <= laid.left + laid.key.width + 1.0);
        assert!(cells[1][1].h > cells[0][1].h, "长文本应在单元格内换行");
        (laid.key.width, cells)
    };
    for mode in TextWidth::ALL {
        app.config.markdown_text_width = Some(mode);
        app.config.markdown_minimap = Some(false);
        app.panels.sidebar.width = 220.0;
        app.set_sidebar(true);
        resize_table_view(&mut app, (1800.0, SIZE.1));
        settle(&mut app);
        let (wide_body, wide) = grid(&app);
        resize_table_view(&mut app, (1400.0, SIZE.1));
        settle(&mut app);
        let (middle_body, middle) = grid(&app);
        if mode == TextWidth::Standard {
            assert_eq!(wide_body, middle_body, "只缩小正文两侧的留白");
        }
        if wide_body == middle_body {
            // 居中位置可以移动；正文宽度未变时，列宽和行高应完全复用。
            for (before, after) in wide.iter().flatten().zip(middle.iter().flatten()) {
                assert_eq!((before.w, before.h), (after.w, after.h));
            }
        }
        app.panels.sidebar.width = 360.0;
        resize_table_view(&mut app, (1000.0, SIZE.1));
        settle(&mut app);
        let (narrow_body, narrow) = grid(&app);
        assert!(narrow_body < wide_body, "{mode:?}");
        assert!(narrow[0][1].w < wide[0][1].w, "{mode:?}");
        assert!(narrow[1][1].h > wide[1][1].h, "{mode:?}");
        app.settings_toggle(Setting::MarkdownMinimap);
        settle(&mut app);
        grid(&app);
        app.set_sidebar(false);
        settle(&mut app);
        assert!(app.layout.markdown_minimap.w > 0.0);
        grid(&app);
    }

    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let at = shown[..shown.find("这里点击").unwrap()].chars().count();
    let point = point_of(&app, at);
    click(&mut app, point);
    settle(&mut app);
    assert!(
        with_caret(&app).contains("|这里点击"),
        "{}",
        with_caret(&app)
    );
    assert_eq!(doc_text(&app), markdown);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：列很多的表格保留可读的最小列宽、超出预览区域的部分横向滚动；横向
/// 滚动后点击仍落在对应的字上；编辑表格时光标移到看不见的列，表格横向滚动使光标可见。
#[test]
fn wide_tables_keep_their_columns_and_scroll_sideways() {
    use winit::dpi::PhysicalPosition;
    use winit::event::MouseScrollDelta;

    let head = "| 编号 | 品名 | 类别 | 颜色 | 尺寸 | 重量 | 口感 | 货号 | 条码 | 上架日期 | 批次 \
                | 规格 | 状态 | 单价 | 库存 | 好评率 | 等级 | 备注 |";
    let rule = format!("|{}", "---|".repeat(18));
    let row = "| 1 | 苹果 | 水果 | 红色 | 中号 | 200 克 | 脆甜 | SKU-FRUIT-APPLE-0001 \
               | 6901234567890 | 2024-03-15 | B001 | 每箱十二个 | 在售 | 6.5 | 120 | 98% | 一级 \
               | 需冷藏保存运输 |";
    let (mut app, dir) = live_doc(
        "md-wide-table",
        &format!("前文\n\n{head}\n{rule}\n{row}\n\n后文\n"),
    );
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let at = |c: &str| shown[..shown.find(c).unwrap()].chars().count();
    let offset_at = crate::app::preview::markdown::laid::offset_at;

    // 表头「编号」排在同一行，没有被压成逐字换行。
    let (first, second) = (point_of(&app, at("编")), point_of(&app, at("号")));
    assert!((first.1 - second.1).abs() < 1.0, "{first:?} {second:?}");

    // 在表格上横向滚动：表格左移，同一位置下的字随之改变，点击仍对应移过来的字。
    let probe = (first.0, point_of(&app, at("苹")).1);
    let before = offset_at(&app, probe.0, probe.1);
    app.on_mouse_move(probe.0, probe.1);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        -400.0, 0.0,
    )));
    paint(&mut app);
    let after = offset_at(&app, probe.0, probe.1);
    assert_ne!(before, after);
    // 表格外（「前文」一行）的横向滚动不移动表格。
    let outside = point_of(&app, at("前"));
    app.on_mouse_move(outside.0, outside.1);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        -400.0, 0.0,
    )));
    paint(&mut app);
    assert_eq!(offset_at(&app, probe.0, probe.1), after);

    // 滚动条与其他区域一致：鼠标移到表格底边时可以按住滑块拖动，拖到最右后滚动到尽头。
    let bar = app.hits.markdown_table_bar.expect("表格有滚动条");
    let edge = (bar.track.x + 4.0, bar.track.bottom() - 4.0);
    app.on_mouse_move(edge.0, edge.1);
    paint(&mut app);
    assert_eq!(
        app.pointer.hover,
        Hover::Scrollbar(crate::layout::Scrollbar::MarkdownTable)
    );
    let thumb_x =
        crate::layout::hscrollbar_thumb(bar.track, app.markdown_table_scroll(bar.key), bar.content)
            .unwrap()
            .x;
    app.on_mouse_move(thumb_x + 2.0, edge.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(bar.track.right() + 200.0, edge.1);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    assert_eq!(
        app.markdown_table_scroll(bar.key),
        bar.content - bar.track.w
    );

    // 滚回最左，光标移到最后一列：表格横向滚动，最后一列的字出现在预览区域内。
    app.on_mouse_move(probe.0, probe.1);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        4000.0, 0.0,
    )));
    paint(&mut app);
    assert_eq!(offset_at(&app, probe.0, probe.1), before);
    let cell = point_of(&app, at("苹"));
    app.on_mouse_move(cell.0, cell.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    put_caret(&mut app, "需冷藏", false);
    let last = point_of(&app, at("需冷藏"));
    assert!(
        app.preview.markdown.area.contains(last.0, last.1),
        "{last:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：光标所在的表格横向滚开后，窗口大小改变引起的重排不把表格滚回光标处。
#[test]
fn relayouts_leave_a_wide_table_where_it_was_scrolled() {
    use winit::dpi::PhysicalPosition;
    use winit::event::MouseScrollDelta;

    let columns = 24;
    let line = |cell: &str| {
        let cells: Vec<String> = (1..=columns).map(|n| format!("{cell}{n}")).collect();
        format!("| {} |", cells.join(" | "))
    };
    let (head, rule, row) = (
        line("第几列"),
        format!("|{}", "---|".repeat(columns)),
        line("数值"),
    );
    let (mut app, dir) = live_doc(
        "md-wide-table-relayout",
        &format!("前文\n\n{head}\n{rule}\n{row}\n\n后文\n"),
    );
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    let cell = point_of(&app, shown[..shown.find("数值1").unwrap()].chars().count());

    // 光标放进第一列，再把表格横向滚开：光标所在的一列滚出显示区域。
    click(&mut app, cell);
    settle(&mut app);
    app.on_mouse_move(cell.0, cell.1);
    app.on_wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
        -400.0, 0.0,
    )));
    paint(&mut app);
    let key = app.hits.markdown_table_bar.expect("表格有滚动条").key;
    let scrolled = app.markdown_table_scroll(key);
    assert!(scrolled > 0.0);

    let narrow = offscreen(&app, (1000.0, SIZE.1), SCALE);
    app.frame.renderer = Some(narrow);
    app.measure_fonts();
    settle(&mut app);
    assert_eq!(app.markdown_table_scroll(key), scrolled);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 多列表格的横向滚动视口始终限制在正文内；正文宽度、侧栏和缩略图切换不改变此边界。
/// 工具栏对齐可见表格右边缘并随正文滚出视口，表头仍独立吸顶。
#[test]
fn wide_tables_scroll_within_the_body_and_anchor_the_toolbar_to_the_right() {
    use crate::app::preview::markdown::{TocTarget, laid};
    use winc_config::TextWidth;
    use winc_typeset::Item;

    // 即使是全宽正文也放不下这些列，应保留可读列宽并使用表格自己的横向滚动条。
    let columns = 32;
    let line = |cell: &str| {
        let cells: Vec<String> = (1..=columns).map(|n| format!("{cell}{n}")).collect();
        format!("| {} |", cells.join(" | "))
    };
    let (head, rule, row) = (
        line("第几列"),
        format!("|{}", "---|".repeat(columns)),
        line("数值"),
    );
    let headings: String = (1..=3)
        .map(|i| format!("## 第 {i} 节\n\n正文\n\n"))
        .collect();
    let rows = format!("{row}\n").repeat(20);
    let (mut app, dir) = live_doc(
        "md-wide-table-body",
        &format!("# 标题\n\n{head}\n{rule}\n{rows}\n{headings}"),
    );
    app.config.ui_animations = Some(false);
    app.config.markdown_toc = Some(true);
    let table = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let block = &laid
            .blocks
            .iter()
            .find(|entry| !entry.block.tables.is_empty())
            .unwrap()
            .block;
        let rect = block
            .items
            .iter()
            .find_map(|item| match item {
                Item::Table { rect, .. } => Some(*rect),
                _ => None,
            })
            .unwrap();
        assert_eq!(block.scrolls.len(), 1);
        let scroll = &block.scrolls[0];
        assert!(scroll.max() > 0.0);
        assert!(rect.w > laid.key.width);
        assert!(scroll.rect.x.abs() < 1.0);
        assert!(laid.left + scroll.rect.right() <= laid.left + laid.key.width + 1.0);
        (rect, scroll.rect, laid.left, laid.key.width)
    };
    for mode in TextWidth::ALL {
        app.config.markdown_text_width = Some(mode);
        for (window, sidebar, visible, minimap) in [
            (1800.0, 220.0, true, false),
            (1400.0, 360.0, true, true),
            (1000.0, 360.0, false, true),
        ] {
            app.config.markdown_minimap = Some(minimap);
            app.panels.sidebar.width = sidebar;
            app.set_sidebar(visible);
            resize_table_view(&mut app, (window, SIZE.1));
            settle(&mut app);
            assert_eq!(app.layout.markdown_minimap.w > 0.0, minimap);
            table(&app);
        }
    }
    app.config.markdown_text_width = Some(TextWidth::Standard);
    app.config.markdown_minimap = Some(false);
    resize_table_view(&mut app, (1400.0, SIZE.1));
    settle(&mut app);
    let before = table(&app);
    let (_, viewport, left, _) = before;

    app.config.markdown_line_numbers = Some(false);
    settle(&mut app);
    assert_eq!(table(&app), before, "代码块行号不改变表格的位置和宽度");

    // 正文内的单元格仍可直接点击编辑。
    let shown = laid::full_text(&app).unwrap();
    let cell = point_of(&app, shown[..shown.find("数值1").unwrap()].chars().count());
    assert!(cell.0 >= left && cell.0 < left + viewport.right());
    click(&mut app, (cell.0 + 4.0, cell.1));
    settle(&mut app);
    assert!(
        with_caret(&app).contains("| 数|值1"),
        "{}",
        with_caret(&app)
    );

    let delete_button = |app: &App| {
        let url = format!("{}delete", laid::TABLE);
        app.hits
            .markdown_links
            .iter()
            .find(|(_, u, _)| *u == url)
            .unwrap()
            .0
    };
    let button = delete_button(&app);
    assert!((button.right() + 3.0 - (left + viewport.right())).abs() < 1.0);
    assert!(laid::scroll_table(&mut app, cell.0, cell.1, -300.0));
    paint(&mut app);
    assert_eq!(delete_button(&app), button, "横向滚动不移动工具栏");

    let scroll = app.preview.markdown.scroll();
    table_scroll_to(&mut app, scroll + 4.0);
    let moved = delete_button(&app);
    assert_eq!(moved.x, button.x);
    assert!(
        (moved.y - button.y + 4.0).abs() < 0.1,
        "纵向滚动时工具栏跟随表格"
    );

    let (_, _, rect, height) = table_boxes(&app)[0];
    table_scroll_to(&mut app, rect.y + height + 30.0);
    let head = pinned_header(&app).expect("表头已吸顶");
    assert!((head.rect.x - left).abs() < 1.0);
    assert!(head.rect.right() <= left + viewport.right() + 1.0);
    assert!(
        app.hits
            .markdown_links
            .iter()
            .all(|(_, url, _)| !url.starts_with(laid::TABLE)),
        "表头吸顶时，已滚出视口的操作工具栏不能留下按钮命中区"
    );

    // 显式开启的标题指示条仍可悬停展开。
    let bars = (app.hits.markdown_toc.iter())
        .find(|(_, t)| *t == TocTarget::Bars)
        .unwrap()
        .0;
    rest_on_toc(&mut app, bars.x + 4.0, bars.y + 10.0);
    settle(&mut app);
    assert!(matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 截图：正文宽度内横向滚动的宽表格，以及悬停展开的标题列表，浅色、深色各一组。
#[test]
#[ignore = "截图，手动运行"]
fn shoot_wide_tables_within_the_body() {
    use crate::app::preview::markdown::TocTarget;

    let line = |cell: &str, columns: usize| {
        let cells: Vec<String> = (1..=columns).map(|n| format!("{cell}{n}")).collect();
        format!("| {} |", cells.join(" | "))
    };
    let table = |columns: usize| {
        let rule = format!("|{}", "---|".repeat(columns));
        let (head, row) = (line("第几列", columns), line("数值", columns));
        format!("{head}\n{rule}\n{row}\n{row}\n")
    };
    let headings: String = (1..=6)
        .map(|i| format!("## 第 {i} 节\n\n正文\n\n"))
        .collect();
    let text = format!(
        "# 标题\n\n一段正文，表格在下方。\n\n{}\n更宽的表格：\n\n{}\n{headings}",
        table(15),
        table(24)
    );
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        let (mut app, dir) = live_doc(&format!("md-table-body-{theme}"), &text);
        app.palette = Arc::clone(&app.themes.list(dark)[0].palette);
        app.config.markdown_toc = Some(true);
        app.config.markdown_line_numbers = Some(false);
        app.toggle_sidebar();
        settle(&mut app);
        shoot(&mut app, &format!("md-table-body-{theme}"));
        let bars = (app.hits.markdown_toc.iter())
            .find(|(_, t)| *t == TocTarget::Bars)
            .unwrap()
            .0;
        rest_on_toc(&mut app, bars.x + 4.0, bars.y + 10.0);
        settle(&mut app);
        shoot(&mut app, &format!("md-table-body-toc-{theme}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 分栏时编辑区光标所在行的竖条始终位于正文和表格左侧的留白，不压在表格上。
#[test]
fn the_split_caret_bar_stays_beside_the_table() {
    use crate::view::preview::markdown::tests::{mirrored_caret_bar, table_cells};

    let columns = 15;
    let line = |cell: &str| {
        let cells: Vec<String> = (1..=columns).map(|n| format!("{cell}{n}")).collect();
        format!("| {} |", cells.join(" | "))
    };
    let (head, rule, row) = (
        line("第几列"),
        format!("|{}", "---|".repeat(columns)),
        line("数值"),
    );
    let (mut app, dir) = live_doc(
        "md-split-caret-bar",
        &format!("前文\n\n{head}\n{rule}\n{row}\n\n后文\n"),
    );
    let wide = offscreen(&app, (2600.0, SIZE.1), SCALE);
    app.frame.renderer = Some(wide);
    app.measure_fonts();
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);

    put_caret(&mut app, "前文", false);
    let left = app.preview.markdown.layout.as_ref().unwrap().left;
    let bar = mirrored_caret_bar(&app).unwrap();
    assert!(bar.right() < left, "{bar:?} {left}");

    put_caret(&mut app, "数值1", false);
    let table = table_cells(&app)[0][0];
    assert!(
        (table.x - left).abs() < 1.0,
        "表格对齐正文：{table:?} {left}"
    );
    let bar = mirrored_caret_bar(&app).unwrap();
    assert!(bar.right() < table.x, "{bar:?} {table:?}");
    assert!(bar.x > app.preview.markdown.area.x, "{bar:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
