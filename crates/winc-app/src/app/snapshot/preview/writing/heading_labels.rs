//! 标题级别标记与折叠箭头共用正文左侧留白，不改变标题排版。

use super::*;
use winc_config::TextWidth;

fn pixels_in(app: &App, rect: Rect) -> Vec<u32> {
    let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
    let x0 = (rect.x * SCALE).ceil() as usize;
    let x1 = (rect.right() * SCALE).floor() as usize;
    let y0 = (rect.y * SCALE).ceil() as usize;
    let y1 = (rect.bottom() * SCALE).floor() as usize;
    (y0..y1)
        .flat_map(|y| {
            let start = y * image.width as usize;
            image.pixels[start + x0..start + x1].iter().copied()
        })
        .collect()
}

#[test]
fn heading_level_labels_share_the_fold_gutter_without_moving_titles() {
    let text: String = (1..=6)
        .map(|level| format!("{} Title {level}\n\nBody {level}\n\n", "#".repeat(level)))
        .collect();
    let (mut app, dir) = live_doc("md-heading-labels", &text);
    app.config.ui_animations = Some(false);
    // 检查级别标记隐藏后的底色；独立的原文行号不能在同一区域补画数字。
    app.config.markdown_source_line_numbers = Some(false);
    app.set_sidebar(false);
    for (window, width, toc, pinned, minimap) in [
        (1280.0, TextWidth::Standard, false, false, false),
        (500.0, TextWidth::Full, false, false, false),
        (500.0, TextWidth::Full, true, true, false),
        (1280.0, TextWidth::Full, true, true, false),
        (1000.0, TextWidth::Full, false, false, true),
    ] {
        app.config.markdown_text_width = Some(width);
        app.config.markdown_toc = Some(toc);
        app.config.markdown_minimap = Some(minimap);
        app.state.markdown_toc_pinned = pinned;
        app.frame.renderer = Some(offscreen(&app, (window, SIZE.1), SCALE));
        settle(&mut app);
        assert_eq!(app.layout.markdown_minimap.w > 0.0, minimap);
        for level in 1..=6 {
            let name = format!("Title {level}");
            let source = text.find(&name).unwrap();
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            let body = (laid.left, laid.key.width);
            let point = laid.caret_point(source).unwrap();
            let area = app.preview.markdown.area;
            let title = (
                laid.left + point.0 + 20.0,
                area.y - app.preview.markdown.scroll() + point.1 + point.2 / 2.0,
            );
            app.on_mouse_move(title.0, title.1);
            paint(&mut app);
            let url = format!("{}title-{level}", crate::app::preview::markdown::laid::FOLD);
            let hit = app
                .hits
                .markdown_links
                .iter()
                .find(|(_, target, ..)| *target == url)
                .unwrap()
                .0;
            assert!((hit.right() - body.0).abs() < 0.1);
            assert!(hit.x >= area.x && hit.w >= 12.0);
            for (toc, _) in &app.hits.markdown_toc {
                let overlap = hit.intersect(*toc);
                assert!(overlap.w == 0.0 || overlap.h == 0.0, "{hit:?} {toc:?}");
            }
            let laid = app.preview.markdown.layout.as_ref().unwrap();
            assert_eq!((laid.left, laid.key.width), body);
            assert_eq!(laid.caret_point(source), Some(point));

            // 右半边实际绘制级别文字，离开标题时与箭头一起隐藏；不把标记写入文档。
            let label = Rect::new(hit.x + hit.w / 2.0, hit.y, hit.w / 2.0 - 1.0, hit.h);
            let visible = pixels_in(&app, label);
            assert!(
                visible.iter().any(|&px| !near(px, app.palette.editor_bg)),
                "h{level}"
            );
            app.on_mouse_move(area.right() - 2.0, area.bottom() - 2.0);
            paint(&mut app);
            assert!(
                !app.hits
                    .markdown_links
                    .iter()
                    .any(|(_, target, ..)| *target == url)
            );
            let hidden = pixels_in(&app, label);
            assert!(
                hidden.iter().all(|&px| near(px, app.palette.editor_bg)),
                "h{level}"
            );
            assert_ne!(visible, hidden);
        }
    }

    // 标记所在的右半区和箭头共享折叠操作，单击不会把 h6 当成可编辑正文。
    // 字符命中会把行间留白映射到最近文本；悬停控件须使用标题行中点，不能用扫描到的首个字缝。
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let point = laid.caret_point(text.find("Title 6").unwrap()).unwrap();
    let title = (
        laid.left + point.0 + 20.0,
        app.preview.markdown.area.y - app.preview.markdown.scroll() + point.1 + point.2 / 2.0,
    );
    app.on_mouse_move(title.0, title.1);
    paint(&mut app);
    let url = format!("{}title-6", crate::app::preview::markdown::laid::FOLD);
    let hit = app
        .hits
        .markdown_links
        .iter()
        .find(|(_, target, ..)| *target == url)
        .unwrap()
        .0;
    super::super::click(&mut app, (hit.right() - 3.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert!(
        !crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("Body 6")
    );
    super::super::click(&mut app, (hit.right() - 3.0, hit.y + hit.h / 2.0));
    settle(&mut app);
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("Body 6")
    );
    assert_eq!(doc_text(&app), text);
    let _ = std::fs::remove_dir_all(&dir);
}
