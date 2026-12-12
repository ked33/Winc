//! 预览代码块顶部的语言下拉控件：工具行、点击目标、滚动及只读预览。

use super::*;
use crate::app::input::context_menu::{MenuCommand, MenuTarget};
use crate::app::preview::markdown::laid::CODE_LANGUAGE;
use winc_typeset::Item;

/// 将普通代码框的排版位置换算到屏幕坐标，保留完整范围以检查顶部控件位置。
fn code_rects(app: &App) -> Vec<Rect> {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let top = md.area.y + laid.pad - md.scroll();
    laid.blocks
        .iter()
        .zip(&laid.tops)
        .flat_map(|(entry, &block_top)| {
            entry.block.items.iter().filter_map(move |item| match item {
                Item::Code {
                    rect,
                    diagram: false,
                    ..
                } => Some(Rect::new(
                    laid.left + rect.x,
                    top + block_top + rect.y,
                    rect.w,
                    rect.h,
                )),
                _ => None,
            })
        })
        .collect()
}

fn language_hit(app: &App) -> Option<(Rect, usize)> {
    app.hits.markdown_links.iter().find_map(|(rect, url, _)| {
        url.strip_prefix(CODE_LANGUAGE)
            .and_then(|at| at.parse().ok())
            .map(|at| (*rect, at))
    })
}

fn hover_code(app: &mut App, code: Rect) {
    let visible = code.intersect(app.preview.markdown.area);
    assert!(visible.w > 0.0 && visible.h > 0.0);
    app.on_mouse_move(visible.x + visible.w / 2.0, visible.y + visible.h / 2.0);
    paint(app);
}

fn first_code_glyph_top(app: &App, code: Rect, first_line: &str) -> f32 {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let origin = md.area.y + laid.pad - md.scroll();
    let fonts = app.frame.renderer.as_ref().unwrap().font_system();
    let source = doc_text(app);
    let from = source.find(first_line).unwrap();
    let to = from + first_line.len();
    laid.blocks
        .iter()
        .zip(&laid.tops)
        .enumerate()
        .flat_map(|(i, (entry, &top))| {
            entry.block.items.iter().filter_map(move |item| {
                let Item::Text {
                    x,
                    baseline,
                    font,
                    span: Some(span),
                    ..
                } = item
                else {
                    return None;
                };
                let source = laid.ranges.get(i)?.start + span.source? as usize;
                let baseline = origin + top + baseline;
                (from <= source && source < to && code.contains(laid.left + x, baseline))
                    .then(|| baseline - fonts.metrics(*font).ascent)
            })
        })
        .reduce(f32::min)
        .expect("代码框应有映射到原文的代码文字")
}

#[test]
fn the_language_and_copy_buttons_share_a_top_toolbar_above_the_first_code_line() {
    let (mut app, dir) = live_doc(
        "md-language-top-toolbar",
        "前文\n\n> ```rust\n> fn main() {}\n> let value = 1;\n> ```\n\n后文\n",
    );
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    let (chip, at) = language_hit(&app).expect("可编辑代码块应有语言下拉控件");
    assert_eq!(app.code_language_at(at).as_deref(), Some("rust"));
    let copy = crate::view::preview::markdown::copy_button(code);
    assert!((chip.y - copy.y).abs() < 0.5);
    assert!((chip.bottom() - copy.bottom()).abs() < 0.5);
    assert!((chip.right() - (copy.x - 4.0)).abs() < 0.5);
    assert!(chip.x >= code.x);
    assert!(
        first_code_glyph_top(&app, code, "fn main() {}")
            >= copy.bottom().max(chip.bottom()) + 6.0 - 0.5,
        "顶部工具行不能遮住第一行代码"
    );
    assert!(
        app.hits.markdown_links.iter().any(|(rect, url, _)| url
            == crate::app::preview::markdown::laid::COPY
            && *rect == copy)
    );
    // 点击代码进入编辑状态后，原文绘制也须遵循同一顶部工具行。
    put_caret(&mut app, "value", true);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    let (chip, _) = language_hit(&app).unwrap();
    assert!(first_code_glyph_top(&app, code, "fn main() {}") >= chip.bottom() + 6.0 - 0.5);
    app.on_mouse_move(0.0, 0.0);
    paint(&mut app);
    assert!(language_hit(&app).is_none());
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    assert!(!app.markdown_live());
    assert!(language_hit(&app).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_top_dropdown_changes_its_own_fence_and_can_be_undone() {
    let source =
        "前文\n\n```js\nconst first = 1;\n```\n\n```rust,ignore\nlet second = 2;\n```\n\n后文\n";
    let (mut app, dir) = live_doc("md-language-top-menu", source);
    put_caret(&mut app, "前文", true);
    let code = code_rects(&app)[1];
    hover_code(&mut app, code);
    let (chip, at) = language_hit(&app).unwrap();
    super::click(&mut app, (chip.x + chip.w / 2.0, chip.y + chip.h / 2.0));
    settle(&mut app);
    assert!(matches!(
        app.overlays.context_menu.as_ref().map(|menu| &menu.target),
        Some(MenuTarget::CodeLanguage(target)) if *target == at
    ));
    let python = winc_syntax::languages()
        .iter()
        .position(|language| language.id == "python")
        .unwrap();
    let command = MenuCommand::UseLanguage(python);
    assert!(menu_commands(&app).contains(&(command, true)));
    app.run_menu_command(command);
    settle(&mut app);
    assert_eq!(
        doc_text(&app),
        source.replacen("rust,ignore", "python,ignore", 1)
    );
    assert!(
        !crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("Python")
    );
    app.run(winc_editor::Command::Undo);
    settle(&mut app);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_top_dropdown_tracks_scrolling_and_only_hits_its_visible_header() {
    let source = format!(
        "{}\n```rust\nlet target = 1;\n```\n\n{}",
        "前文段落。\n\n".repeat(35),
        "后文段落。\n\n".repeat(25)
    );
    let (mut app, dir) = live_doc("md-language-top-scroll", &source);
    put_caret(&mut app, "target", true);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    let (before, _) = language_hit(&app).unwrap();
    let scroll = app.preview.markdown.scroll();
    assert!(scroll > 20.0);
    app.preview.markdown.motion = None;
    app.preview.markdown.scroll_to(scroll - 20.0);
    paint(&mut app);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    let (after, _) = language_hit(&app).unwrap();
    assert!((after.y - before.y - 20.0).abs() < 0.5);
    assert_eq!(after.x, before.x);
    assert_eq!(after.intersect(app.preview.markdown.area), after);

    // 工具行部分离开视口时只登记可见区域，完全离开时正文悬停不产生工具行命中。
    let area = app.preview.markdown.area;
    let scroll = app.preview.markdown.scroll() + code.y - area.y + 18.0;
    app.preview.markdown.scroll_to(scroll);
    paint(&mut app);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    let (clipped, _) = language_hit(&app).unwrap();
    assert!(clipped.h > 0.0 && clipped.h < 28.0);
    assert_eq!(clipped.intersect(area), clipped);
    let scroll = app.preview.markdown.scroll() + code.y - area.y + 60.0;
    app.preview.markdown.scroll_to(scroll);
    paint(&mut app);
    let code = code_rects(&app)[0];
    hover_code(&mut app, code);
    assert!(language_hit(&app).is_none());
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(&dir);
}
