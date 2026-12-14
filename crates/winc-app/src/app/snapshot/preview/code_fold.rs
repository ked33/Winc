//! 预览代码块首行工具栏按钮：常显折叠/展开、复制与多代码块独立状态。

use super::*;
use crate::app::preview::markdown::laid::{CODE_FOLD, CODE_LANGUAGE, COPY, full_text};
use winc_typeset::Item;

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

fn code_rects(app: &App) -> Vec<(Rect, Option<(u64, bool)>)> {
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
                    fold,
                    ..
                } => {
                    let screen =
                        Rect::new(laid.left + rect.x, top + block_top + rect.y, rect.w, rect.h);
                    Some((screen, *fold))
                }
                _ => None,
            })
        })
        .collect()
}

fn fold_hits(app: &App) -> Vec<Rect> {
    app.hits
        .markdown_links
        .iter()
        .filter_map(|(rect, url, _)| url.starts_with(CODE_FOLD).then_some(*rect))
        .collect()
}

fn copy_hits(app: &App) -> Vec<Rect> {
    app.hits
        .markdown_links
        .iter()
        .filter_map(|(rect, url, _)| url.starts_with(COPY).then_some(*rect))
        .collect()
}

#[test]
fn code_fold_button_shares_the_top_toolbar_and_collapses_to_header_only() {
    let source = concat!(
        "前文\n\n",
        "```rust\nfn main() {\n    let value = 1;\n    println!(\"{value}\");\n}\n```\n\n",
        "后文\n",
    );
    for (mode, name) in [
        (PreviewMode::Preview, "md-code-fold-preview"),
        (PreviewMode::Split, "md-code-fold-split"),
    ] {
        let (mut app, dir) = live_doc(name, source);
        app.config.ui_animations = Some(false);
        app.set_preview_mode(mode);
        settle(&mut app);

        // 鼠标不在代码块上时，首行工具栏按钮仍常显。
        app.on_mouse_move(0.0, 0.0);
        paint(&mut app);

        let (expanded, fold_state) = code_rects(&app)[0];
        assert!(matches!(fold_state, Some((_, false))));
        let hits = fold_hits(&app);
        assert_eq!(hits.len(), 1);
        let fold = hits[0];
        let expected_fold = crate::view::preview::markdown::fold_button(expanded);
        let copy = crate::view::preview::markdown::copy_button(expanded);
        assert_eq!(fold, expected_fold);
        assert_eq!(copy_hits(&app), [copy]);
        assert!((fold.y - copy.y).abs() < 0.5);
        assert!((fold.bottom() - copy.bottom()).abs() < 0.5);
        assert!(fold.right() < copy.x);
        if mode == PreviewMode::Preview {
            let chip = app
                .hits
                .markdown_links
                .iter()
                .find_map(|(rect, url, _)| url.starts_with(CODE_LANGUAGE).then_some(*rect))
                .expect("可编辑预览代码块应常显语言按钮");
            assert!(chip.x >= fold.right() + 4.0 - 0.5);
        }

        super::click(&mut app, center(fold));
        settle(&mut app);

        let (collapsed, fold_state) = code_rects(&app)[0];
        assert!(matches!(fold_state, Some((_, true))));
        assert!((collapsed.h - (expected_fold.h + 12.0)).abs() < 0.5);
        assert!(collapsed.h < expanded.h);
        assert!(!full_text(&app).unwrap().contains("println!"));
        assert_eq!(doc_text(&app), source);

        // 折叠态移开鼠标后，首行左侧展开按钮与右侧复制按钮均常显，且可直接复制完整代码。
        app.on_mouse_move(0.0, 0.0);
        paint(&mut app);
        assert_eq!(fold_hits(&app).len(), 1);
        let copies = copy_hits(&app);
        assert_eq!(copies.len(), 1);
        super::click(&mut app, center(copies[0]));
        assert_eq!(
            app.clipboard.copied.as_deref(),
            Some("fn main() {\n    let value = 1;\n    println!(\"{value}\");\n}")
        );

        // 再次点击首行左侧按钮展开，恢复完整代码高度和可见正文。
        let unfold = fold_hits(&app)[0];
        super::click(&mut app, center(unfold));
        settle(&mut app);
        let (reopened, fold_state) = code_rects(&app)[0];
        assert!(matches!(fold_state, Some((_, false))));
        assert!((reopened.h - expanded.h).abs() < 0.5);
        assert!(full_text(&app).unwrap().contains("println!"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn identical_and_edited_code_blocks_fold_and_copy_independently() {
    let source = concat!(
        "前文\n\n",
        "```rust\nlet x = 1;\nlet y = 2;\n```\n\n",
        "```rust\nlet x = 1;\nlet y = 2;\n```\n\n",
        "```rust\nlet z = 3;\n```\n\n",
        "后文\n",
    );
    let (mut app, dir) = live_doc("md-code-fold-identical", source);
    app.config.ui_animations = Some(false);
    put_caret(&mut app, "let x = 1;", true);
    let before = code_rects(&app);
    assert_eq!(before.len(), 3);
    assert!((before[0].0.h - before[1].0.h).abs() < 0.5);

    // 同屏多个代码块同时常显按钮，点击各自复制按钮互不串台。
    let copies = copy_hits(&app);
    assert_eq!(copies.len(), 3);
    super::click(&mut app, center(copies[0]));
    assert_eq!(
        app.clipboard.copied.as_deref(),
        Some("let x = 1;\nlet y = 2;")
    );
    super::click(&mut app, center(copies[2]));
    assert_eq!(app.clipboard.copied.as_deref(), Some("let z = 3;"));

    let folds = fold_hits(&app);
    assert_eq!(folds.len(), 3);
    super::click(&mut app, center(folds[0]));
    settle(&mut app);

    let after = code_rects(&app);
    assert!(matches!(after[0].1, Some((_, true))));
    assert!(matches!(after[1].1, Some((_, false))));
    assert!(matches!(after[2].1, Some((_, false))));
    assert!(after[0].0.h < before[0].0.h);
    assert!((after[1].0.h - before[1].0.h).abs() < 0.5);
    assert!(full_text(&app).unwrap().contains("let x = 1;"));

    app.on_mouse_move(0.0, 0.0);
    paint(&mut app);
    let hits = fold_hits(&app);
    assert_eq!(hits.len(), 3);
    let expected = crate::view::preview::markdown::fold_button(after[0].0);
    assert_eq!(hits[0], expected);
    let _ = std::fs::remove_dir_all(&dir);
}
