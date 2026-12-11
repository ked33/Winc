//! 图片与 SVG 预览的测试：缩放、拖动和分栏预览。

use super::*;

#[test]
fn split_sides_scroll_together() {
    // 文档足够长，两侧都能滚动。
    let dir = sample_folder("md-sync");
    let path = dir.join("LONG.md");
    let text: String = (0..60)
        .map(|i| format!("## 第 {i} 节\n\n第 {i} 节的正文。\n\n"))
        .collect();
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    let heading_y = |app: &App, i: usize| {
        crate::app::preview::markdown::laid::anchor_top(app, &format!("第-{i}-节")).unwrap()
    };

    // 左侧滚到第 20 节的标题（第 80 行）：右侧的第 20 节也到达顶部。
    app.editor.active_mut().unwrap().scroll_line = 80.0;
    paint(&mut app);
    // 差值来自预览顶部的留白。
    let pad = app.preview.markdown.scroll() - heading_y(&app, 20);
    assert!((19.0..=33.0).contains(&pad), "{pad}");

    // 右侧滚到第 22 节：左侧同步到第 88 行。
    let target = heading_y(&app, 22) + pad;
    app.scroll_markdown(app.preview.markdown.scroll() - target);
    paint(&mut app);
    let line = app.editor.active().unwrap().scroll_line;
    assert!((line - 88.0).abs() < 0.5, "{line}");
    // 左侧没有再次滚动，右侧也不会被恢复到对齐位置。
    assert!((app.preview.markdown.scroll() - target).abs() < 1.0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn placing_the_caret_on_an_image_keeps_its_layout_and_maps_to_its_source() {
    let dir = sample_folder("md-image-click");
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    let path = dir.join("LIVE.md");
    let source = "前\n\n![标志](logo.svg)\n\n后\n";
    std::fs::write(&path, source).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let image = |app: &App| {
        let laid = app.preview.markdown.layout.as_ref().unwrap();
        let top = app.preview.markdown.area.y - app.preview.markdown.scroll() + laid.pad;
        laid.blocks
            .iter()
            .enumerate()
            .find_map(|(i, entry)| {
                let block = &entry.block;
                block.items.iter().find_map(|item| match item {
                    winc_typeset::Item::Image {
                        rect,
                        at: Some((_, at)),
                        ..
                    } => Some((
                        cpui_render::Rect::new(
                            laid.left + rect.x,
                            top + laid.tops[i] + rect.y,
                            rect.w,
                            rect.h,
                        ),
                        laid.ranges[i].start + *at as usize,
                    )),
                    _ => None,
                })
            })
            .expect("图片保留排版与原文映射")
    };
    let shown = crate::app::preview::markdown::laid::full_text(&app).unwrap();
    assert_eq!(shown, "前\n后\n");
    let (rect, at) = image(&app);
    assert_eq!(at, source.find("![").unwrap());
    // 从图片开始拖选时按图片原文放置光标。
    app.click_markdown(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    assert_eq!(app.live_caret_source(), Some(at));
    assert_eq!(doc_text(&app), source);
    assert_eq!(image(&app), (rect, at));
    assert_eq!(
        crate::app::preview::markdown::laid::full_text(&app).unwrap(),
        shown
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 图片的屏幕矩形与完整原文范围；不把图片当作排版文字里的字符。
fn image_bounds(app: &App) -> Vec<(cpui_render::Rect, std::ops::Range<usize>)> {
    let md = &app.preview.markdown;
    let laid = md.layout.as_ref().unwrap();
    let origin = md.area.y - md.scroll() + laid.pad;
    laid.blocks
        .iter()
        .enumerate()
        .flat_map(|(block, entry)| {
            entry.block.image_items.iter().filter_map(move |&index| {
                let winc_typeset::Item::Image {
                    rect,
                    at: Some((_, start)),
                    source_end: Some(end),
                    ..
                } = &entry.block.items[index as usize]
                else {
                    return None;
                };
                let base = laid.ranges[block].start;
                Some((
                    cpui_render::Rect::new(
                        laid.left + rect.x,
                        origin + laid.tops[block] + rect.y,
                        rect.w,
                        rect.h,
                    ),
                    base + *start as usize..base + *end as usize,
                ))
            })
        })
        .collect()
}

fn image_document(name: &str, source: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, source).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    (app, dir)
}

fn image_key(app: &mut App, key: winit::keyboard::NamedKey) {
    assert!(app.markdown_key(&winit::keyboard::Key::Named(key), false));
    settle(app);
}

#[test]
fn image_side_whitespace_maps_to_both_edges_across_the_whole_height() {
    use crate::app::preview::markdown::laid::source_at;

    let source = "前\n\n![标志](logo.svg)\n\n后\n";
    let (mut app, dir) = image_document("md-image-side-hits", source);
    let (rect, range) = image_bounds(&app).remove(0);
    assert!(rect.h > app.fonts.line_height * 2.0);
    for fraction in [0.2, 0.8] {
        let y = rect.y + rect.h * fraction;
        for x in [rect.x - 6.0, rect.x + rect.w * 0.25, rect.x + rect.w / 2.0] {
            assert_eq!(source_at(&app, x, y), Some(range.start), "{x}, {y}");
        }
        for x in [rect.x + rect.w * 0.75, rect.right() + 6.0] {
            assert_eq!(source_at(&app, x, y), Some(range.end), "{x}, {y}");
        }
        // 经过真实鼠标入口：两侧空白不打开图片，也不误触位于垂直中间的缩放把手。
        for (x, expected) in [(rect.x - 6.0, range.start), (rect.right() + 6.0, range.end)] {
            click(&mut app, (x, y));
            settle(&mut app);
            assert_eq!(app.live_caret_source(), Some(expected));
            assert!(app.editor.active().unwrap().selection.is_empty());
        }
    }
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn arrow_keys_cross_images_atomically_and_leave_tall_image_rows() {
    use winit::keyboard::{ModifiersState, NamedKey};

    let before = "上方这行足够长，可以分别从图片左侧和右侧上下移动";
    let source = format!("{before}\n\n![标志](logo.svg)\n\n下方文字\n");
    let (mut app, dir) = image_document("md-image-arrow-edges", &source);
    let (_, range) = image_bounds(&app).remove(0);
    put_caret(&mut app, "![", false);
    image_key(&mut app, NamedKey::ArrowRight);
    assert_eq!(app.live_caret_source(), Some(range.end));
    image_key(&mut app, NamedKey::ArrowLeft);
    assert_eq!(app.live_caret_source(), Some(range.start));
    app.pointer.modifiers = ModifiersState::SHIFT;
    image_key(&mut app, NamedKey::ArrowRight);
    app.pointer.modifiers = ModifiersState::empty();
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    assert_eq!(
        (
            rope.char_to_byte(doc.selection.from()),
            rope.char_to_byte(doc.selection.to())
        ),
        (range.start, range.end)
    );

    let below = source.find("下方文字").unwrap();
    for (after, expected) in [(false, range.start), (true, range.end)] {
        put_caret(&mut app, before, after);
        image_key(&mut app, NamedKey::ArrowDown);
        assert_eq!(app.live_caret_source(), Some(expected));
        image_key(&mut app, NamedKey::ArrowDown);
        let at = app.live_caret_source().unwrap();
        assert!((below..=below + "下方文字".len()).contains(&at), "{at}");
    }
    put_caret(&mut app, "下方文字", false);
    image_key(&mut app, NamedKey::ArrowUp);
    assert_eq!(app.live_caret_source(), Some(range.start));
    image_key(&mut app, NamedKey::ArrowUp);
    assert_eq!(app.live_caret_source(), Some(0));
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dragging_across_an_image_selects_its_source_and_visibly_marks_the_picture() {
    let source = "前\n\n![标志](logo.svg)\n\n后\n";
    let (mut app, dir) = image_document("md-image-drag-selection", source);
    let (rect, range) = image_bounds(&app).remove(0);
    let pixel = |app: &App| {
        let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
        let scale = image.width as f32 / app.layout.window.w;
        let x = ((rect.x + rect.w / 2.0) * scale) as usize;
        let y = ((rect.y + rect.h / 4.0) * scale) as usize;
        image.pixels[y * image.width as usize + x]
    };
    let before = pixel(&app);
    let y = rect.y + rect.h / 2.0;
    app.on_mouse_move(rect.x + rect.w / 4.0, y);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(rect.x + rect.w * 0.75, y);
    app.on_mouse_up(MouseButton::Left);
    settle(&mut app);
    let doc = app.editor.active().unwrap();
    let rope = doc.text().rope().unwrap();
    assert_eq!(
        (
            rope.char_to_byte(doc.selection.from()),
            rope.char_to_byte(doc.selection.to())
        ),
        (range.start, range.end)
    );
    assert_ne!(pixel(&app), before, "图片源选区必须显示可见的选中效果");
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_hits_keep_inline_text_and_adjacent_image_boundaries_distinct() {
    use crate::app::preview::markdown::laid::source_at;

    let source = "前文 ![甲](logo.svg) 后文\n\n![乙](logo.svg)![丙](logo.svg)\n";
    let (app, dir) = image_document("md-image-inline-hits", source);
    let images = image_bounds(&app);
    assert_eq!(images.len(), 3);
    for (rect, range) in &images {
        let y = rect.y + rect.h / 2.0;
        assert_eq!(source_at(&app, rect.x + rect.w / 4.0, y), Some(range.start));
        assert_eq!(source_at(&app, rect.x + rect.w * 0.75, y), Some(range.end));
    }
    assert_eq!(images[1].1.end, images[2].1.start);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    for needle in ["前文", "后文"] {
        let at = source.find(needle).unwrap();
        let (x, y, h) = laid.caret_point(at).unwrap();
        let screen_y = app.preview.markdown.area.y - app.preview.markdown.scroll() + y + h / 2.0;
        assert_eq!(source_at(&app, laid.left + x, screen_y), Some(at));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn adjacent_images_on_wrapped_rows_keep_the_clicked_edge_and_move_down() {
    use winit::keyboard::NamedKey;

    // 两图原文紧邻而显示时折行：共享字节位置须区分前图末尾和后图开头。
    let source = "前

![甲|600x100](logo.svg)![乙|600x100](logo.svg)

后
";
    let (mut app, dir) = image_document("md-image-wrapped-affinity", source);
    let images = image_bounds(&app);
    assert_eq!(images.len(), 2);
    let (first, first_range) = &images[0];
    let (second, second_range) = &images[1];
    assert_eq!(first_range.end, second_range.start);
    assert!(second.y >= first.bottom(), "图片必须换到下一显示行");
    assert!(first.right() + 6.0 < app.preview.markdown.area.right());
    let screen_caret = |app: &App| {
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let (x, y, _) = laid.caret_point(app.live_caret_source().unwrap()).unwrap();
        (laid.left + x, md.area.y - md.scroll() + y)
    };

    click(&mut app, (first.right() + 6.0, first.y + first.h * 0.8));
    settle(&mut app);
    assert_eq!(app.live_caret_source(), Some(first_range.end));
    let (x, y) = screen_caret(&app);
    assert!((x - first.right()).abs() < 0.5, "{x}, {first:?}");
    assert!((first.y..first.bottom()).contains(&y), "{y}, {first:?}");

    image_key(&mut app, NamedKey::ArrowDown);
    assert_eq!(app.live_caret_source(), Some(second_range.end));
    let (x, y) = screen_caret(&app);
    assert!((x - second.right()).abs() < 0.5, "{x}, {second:?}");
    assert!((second.y..second.bottom()).contains(&y), "{y}, {second:?}");
    image_key(&mut app, NamedKey::ArrowDown);
    let below = source.find('后').unwrap();
    assert!((below..=below + '后'.len_utf8()).contains(&app.live_caret_source().unwrap()));
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_and_following_text_on_wrapped_rows_keep_each_caret_edge() {
    use crate::app::preview::markdown::laid::line_box;
    use winit::keyboard::NamedKey;

    // 图片缩至整行宽度，紧邻的正文必然折行；二者仍共用同一个原文字节边界。
    let source = "前

![甲|2000x250](logo.svg)后文紧邻图片

末尾
";
    let (mut app, dir) = image_document("md-image-text-wrapped-affinity", source);
    let (rect, range) = image_bounds(&app).remove(0);
    let text_start = source.find("后文紧邻图片").unwrap();
    let text_end = text_start + "后文紧邻图片".len();
    assert_eq!(range.end, text_start);
    assert!(rect.right() + 6.0 < app.preview.markdown.area.right());
    // 从实际文字项取点击坐标，不依赖待测的图片/文字光标边界映射。
    let (text_x, text_y, text_h) = {
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let (top, _, x, baseline, size, _, _, _) = laid
            .spans(0..laid.blocks.len())
            .find(|(.., span, block, _)| {
                span.source
                    .is_some_and(|at| laid.ranges[*block].start + at as usize == text_start)
            })
            .expect("图片之后必须有可定位的正文");
        let (y, h) = line_box(top + baseline, size);
        (laid.left + x, md.area.y - md.scroll() + laid.pad + y, h)
    };
    assert!(text_y >= rect.bottom(), "正文必须换到下一显示行");
    let screen_caret = |app: &App| {
        let md = &app.preview.markdown;
        let laid = md.layout.as_ref().unwrap();
        let (x, y, _) = laid.caret_point(app.live_caret_source().unwrap()).unwrap();
        (laid.left + x, md.area.y - md.scroll() + y)
    };
    let at_image_end = |app: &App| {
        assert_eq!(app.live_caret_source(), Some(range.end));
        let (x, y) = screen_caret(app);
        assert!((x - rect.right()).abs() < 0.5, "{x}, {rect:?}");
        assert!((rect.y..rect.bottom()).contains(&y), "{y}, {rect:?}");
    };

    click(&mut app, (rect.right() + 6.0, rect.y + rect.h * 0.8));
    settle(&mut app);
    at_image_end(&app);
    image_key(&mut app, NamedKey::ArrowDown);
    assert!((text_start..=text_end).contains(&app.live_caret_source().unwrap()));
    assert!((screen_caret(&app).1 - text_y).abs() < 0.5);
    image_key(&mut app, NamedKey::ArrowUp);
    at_image_end(&app);

    // 同一 source 的另一侧：直接点正文行首应留在正文，再从左侧上下往返。
    click(&mut app, (text_x + 1.0, text_y + text_h / 2.0));
    settle(&mut app);
    assert_eq!(app.live_caret_source(), Some(text_start));
    let (x, y) = screen_caret(&app);
    assert!((x - text_x).abs() < 0.5, "{x}, {text_x}");
    assert!((y - text_y).abs() < 0.5, "{y}, {text_y}");
    image_key(&mut app, NamedKey::ArrowUp);
    assert_eq!(app.live_caret_source(), Some(range.start));
    let (x, y) = screen_caret(&app);
    assert!((x - rect.x).abs() < 0.5, "{x}, {rect:?}");
    assert!((rect.y..rect.bottom()).contains(&y), "{y}, {rect:?}");
    image_key(&mut app, NamedKey::ArrowDown);
    assert_eq!(app.live_caret_source(), Some(text_start));
    let (x, y) = screen_caret(&app);
    assert!((x - text_x).abs() < 0.5, "{x}, {text_x}");
    assert!((y - text_y).abs() < 0.5, "{y}, {text_y}");
    assert!(app.editor.active().unwrap().selection.is_empty());
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(doc_text(&app), source);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn image_in_a_table_does_not_steal_the_neighboring_cells_whitespace() {
    use crate::app::preview::markdown::laid::source_at;

    let source = "| 图片 | 文字 |\n|---|---|\n| ![标志](logo.svg) | 右侧文字 |\n";
    let (app, dir) = image_document("md-image-table-hits", source);
    let (rect, range) = image_bounds(&app).remove(0);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let text_start = source.find("右侧文字").unwrap();
    let (text_x, _, _) = laid.caret_point(text_start).unwrap();
    let y = rect.y + rect.h / 2.0;
    let found = source_at(&app, laid.left + text_x + 1.0, y).unwrap();
    assert!((text_start..=text_start + "右侧文字".len()).contains(&found));
    assert_eq!(source_at(&app, rect.x + rect.w / 4.0, y), Some(range.start));
    assert_eq!(source_at(&app, rect.x + rect.w * 0.75, y), Some(range.end));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn switching_views_keeps_the_image_line_and_selection_through_loading() {
    use crate::app::preview::markdown::ImageSlot;
    use winc_core::Selection;

    let body = "普通段落，用于留出滚动距离。\n\n".repeat(48);
    let image = "![image](./assets/image1.png)";
    let text = format!("{body}- #ccc\n  {image}\n\n{body}");
    let start = text.find(image).unwrap();
    let end = start + image.len();
    let head = text[..end].chars().count();
    let anchor = text[..text.find("#ccc").unwrap()].chars().count();
    let selection = Selection::new(anchor, head);
    for manual_scroll in [false, true] {
        let name = if manual_scroll {
            "md-switch-image-scroll"
        } else {
            "md-switch-image-caret"
        };
        let dir = sample_folder(name);
        let path = dir.join("LIVE.md");
        let image_path = dir.join("assets").join("image1.png");
        std::fs::write(&path, &text).unwrap();
        let mut app = app_with(&path, false);
        paint(&mut app);
        app.editor.active_mut().unwrap().selection = selection;
        app.choose_preview_mode(PreviewMode::Preview);
        app.wait_for_markdown();
        // 先画尺寸为零的占位，下一帧再提交真实尺寸，避免由后台线程的时序决定是否覆盖该路径。
        app.preview
            .markdown
            .images
            .insert(image_path.clone(), ImageSlot::Loading);
        paint(&mut app);
        let caret = |app: &App| {
            let md = &app.preview.markdown;
            let laid = md.layout.as_ref().unwrap();
            let (x, y, h) = laid.caret_point(end).unwrap();
            let (before_x, before_y, _) = laid.caret_point(start).unwrap();
            assert!(before_x <= x && before_y <= y + 1.0);
            (x, y, y + h / 2.0 - md.scroll() - md.area.h / 2.0)
        };
        let (placeholder_x, placeholder_y, center) = caret(&app);
        assert!(center.abs() <= 1.0, "{center}");
        assert_eq!(app.live_caret_source(), Some(end));
        assert_eq!(app.editor.active().unwrap().selection, selection);
        if manual_scroll {
            app.scroll_markdown_to(100.0);
            paint(&mut app);
        }

        let md = &mut app.preview.markdown;
        md.images.insert(
            image_path.clone(),
            ImageSlot::Ready {
                width: 160,
                height: 640,
                density: 1,
                picture: None,
                pixels: Vec::new(),
                drawing: Vec::new(),
            },
        );
        md.loaded.push(image_path);
        paint(&mut app);
        if manual_scroll {
            assert!((app.preview.markdown.scroll() - 100.0).abs() <= 1.0);
        } else {
            let (x, y, center) = caret(&app);
            assert!(x > placeholder_x + 100.0);
            assert!(y > placeholder_y + 500.0);
            assert!(center.abs() <= 1.0, "{center}");
        }
        assert_eq!(app.live_caret_source(), Some(end));
        assert_eq!(app.editor.active().unwrap().selection, selection);
        app.choose_preview_mode(PreviewMode::Source);
        paint(&mut app);
        let doc = app.editor.active().unwrap();
        assert_eq!(doc.selection, selection);
        let rows = doc.row_at(head) as f64 + 0.5 - doc.scroll_line;
        let y = rows * f64::from(app.fonts.line_height);
        assert!((y - f64::from(app.layout.text.h) / 2.0).abs() <= 1.0);
        assert!(app.ime.cursor.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn plain_image_click_shows_the_viewer_but_dragging_keeps_the_document() {
    use winit::window::CursorIcon;

    let dir = sample_folder("md-picture-click");
    std::fs::write(dir.join("logo.svg"), LOGO).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, "[![标志](logo.svg)](short.rs)\n\n正文\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    let image = |app: &App| {
        let r = app.hits.markdown_pictures[0].0;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let doc = app.editor.active().unwrap().id;
    let (x, y) = image(&app);
    app.on_mouse_move(x, y);
    assert_eq!(app.pointer.cursor_icon, CursorIcon::Pointer);
    app.on_mouse_down(MouseButton::Left);
    assert_eq!(app.editor.active().unwrap().id, doc);
    app.on_mouse_move(x + 16.0, y);
    app.on_mouse_move(x, y);
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.editor.active().unwrap().id, doc);
    assert_eq!(app.editor.tab_count(), 1);

    app.on_mouse_down(MouseButton::Left);
    app.drop_drags();
    app.on_mouse_up(MouseButton::Left);
    assert_eq!(app.editor.tab_count(), 1);

    assert!(!app.markdown_image_viewer_open());
    app.new_file();
    let other = app.editor.active.unwrap();
    app.activate_tab(app.editor.index_of(doc).unwrap());
    settle(&mut app);
    let at = image(&app);
    click(&mut app, at);
    assert!(app.markdown_image_viewer_open());
    assert_eq!(app.editor.active().unwrap().id, doc);
    assert_eq!(app.editor.tab_count(), 2);
    app.wait_for_markdown_image_viewer();
    let viewer = app.preview.markdown_image_viewer.view.as_ref().unwrap();
    assert!(viewer.sharp.is_some());
    assert_eq!(viewer.picture.as_ref().unwrap().format, "SVG");

    // 点击遮罩上的另一个标签，先关闭图片，当前标签不变。
    let tab = app.hits.tabs.iter().find(|t| t.index == other).unwrap().tab;
    click(&mut app, (tab.x + 10.0, tab.y + tab.h / 2.0));
    assert!(!app.markdown_image_viewer_open());
    assert_eq!(app.editor.active().unwrap().id, doc);
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Preview
    );
    settle(&mut app);
    let (x, y) = image(&app);
    command_click(&mut app, (x, y));
    app.wait_for_images();
    assert_eq!(
        app.editor.active().unwrap().path,
        Some(dir.join("short.rs"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn back_side_button_exits_image_viewing_before_navigating() {
    use_vscode_keys();
    let (mut app, dir) = readme("md-picture-back-button", false, PreviewMode::Preview);
    let markdown = app.editor.active().unwrap().id;
    app.new_file();
    let previous = app.editor.active().unwrap().id;
    app.track_navigation();
    app.activate_tab(app.editor.index_of(markdown).unwrap());
    app.track_navigation();
    settle(&mut app);

    let scroll = app.preview.markdown.scroll();
    let selection = app.editor.active().unwrap().selection;
    let image = app.hits.markdown_pictures[0].0;
    click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    assert!(app.markdown_image_viewer_open());
    app.on_mouse_down(MouseButton::Forward);
    app.on_mouse_up(MouseButton::Forward);
    assert!(app.markdown_image_viewer_open());

    app.on_mouse_down(MouseButton::Back);
    assert!(!app.markdown_image_viewer_open());
    app.on_mouse_up(MouseButton::Back);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.id, markdown);
    assert_eq!(doc.preview_mode(), PreviewMode::Preview);
    assert_eq!(doc.selection, selection);
    assert_eq!(app.preview.markdown.scroll(), scroll);

    // 关闭查看后，下一次按下返回侧键按位置历史后退。
    app.on_mouse_down(MouseButton::Back);
    app.on_mouse_up(MouseButton::Back);
    assert_eq!(app.editor.active().unwrap().id, previous);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn close_tab_shortcuts_dismiss_image_viewing_before_closing_the_tab() {
    use crate::keymap::{self, Action, Custom, KeyCode, Mods, Preset, Stroke};
    use winit::event::ElementState::{Pressed, Released};
    use winit::keyboard::{Key, KeyCode as PhysicalCode, NamedKey, PhysicalKey};

    let (mut app, dir) = readme("md-picture-close-shortcut", false, PreviewMode::Preview);
    let markdown = app.editor.active().unwrap().id;
    let click_picture = |app: &mut App| {
        settle(app);
        let image = app.hits.markdown_pictures[0].0;
        click(app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
        assert!(app.markdown_image_viewer_open());
    };
    let button = |key, code, n| {
        (
            Key::Named(key),
            PhysicalKey::Code(code),
            Stroke {
                key: KeyCode::F(n),
                mods: Mods::NONE,
            },
        )
    };
    let close = button(NamedKey::F8, PhysicalCode::F8, 8);
    let first = button(NamedKey::F9, PhysicalCode::F9, 9);
    let second = button(NamedKey::F10, PhysicalCode::F10, 10);
    let unrelated = button(NamedKey::F11, PhysicalCode::F11, 11);
    let mut custom = Custom::default();
    custom.set(
        Action::CloseTab,
        vec![(close.2, None), (first.2, Some(second.2))],
    );
    custom.set(Action::NewFile, vec![(unrelated.2, None)]);
    keymap::install(Preset::VsCode, &custom);

    let send =
        |app: &mut App, (key, physical, stroke): &(Key, PhysicalKey, Stroke), state, repeat| {
            if !app.markdown_image_viewer_key(key, *physical, state, repeat, |app| {
                if state == Pressed && !repeat {
                    app.on_shortcut(*stroke);
                }
            }) && state == Pressed
            {
                app.on_shortcut(*stroke);
            }
        };
    click_picture(&mut app);
    send(&mut app, &unrelated, Pressed, false);
    assert!(app.markdown_image_viewer_open());
    assert_eq!(app.editor.tab_count(), 1);
    send(&mut app, &first, Pressed, false);
    assert!(app.pending_chord.is_some());
    send(&mut app, &second, Pressed, false);
    assert!(!app.markdown_image_viewer_open());
    send(&mut app, &second, Released, false);
    assert!(app.pending_chord.is_none());

    click_picture(&mut app);
    send(&mut app, &close, Pressed, false);
    assert!(!app.markdown_image_viewer_open());
    send(&mut app, &close, Pressed, true);
    send(&mut app, &close, Released, false);
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.id, markdown);
    assert_eq!(doc.preview_mode(), PreviewMode::Preview);
    send(&mut app, &close, Pressed, false);
    assert_eq!(app.editor.tab_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bitmap_viewer_at_4k_keeps_the_anchor_and_clears_old_pixels() {
    use winit::event::{MouseScrollDelta, TouchPhase};

    let dir = sample_folder("md-picture-window");
    let rgba = [186, 90, 53, 255].repeat(600 * 160);
    let png = winc_editor::paste::encode_png(600, 160, &rgba).unwrap();
    std::fs::write(dir.join("photo.png"), png).unwrap();
    let path = dir.join("LONG.md");
    let body = "正文的一段文字，便于验证查看前后的阅读位置。\n\n".repeat(300);
    std::fs::write(&path, format!("# 图片\n\n![图](photo.png)\n\n{body}")).unwrap();
    let mut app = app_with(&path, false);
    app.frame.renderer = Some(offscreen(&app, (1920.0, 1080.0), 2.0));
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Split);
    settle(&mut app);
    app.preview.markdown.scroll_to(24.0);
    settle(&mut app);

    let doc = app.editor.active().unwrap().id;
    let selection = app.editor.active().unwrap().selection;
    let scroll = app.preview.markdown.scroll();
    let corner = (4.0, 4.0);
    let original = pixel(&app, corner);
    let hit = app.hits.markdown_pictures[0].0;
    click(&mut app, (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0));
    app.wait_for_markdown_image_viewer();
    assert_eq!(app.editor.tab_count(), 1);
    assert_eq!(app.editor.active().unwrap().id, doc);
    let dark = pixel(&app, corner);
    for shift in [0, 8, 16] {
        let expected = (((original >> shift) & 255) as f32 * 0.35).round() as u32;
        assert!(((dark >> shift) & 255).abs_diff(expected) <= 2);
    }

    let rect = |app: &App| {
        app.preview
            .markdown_image_viewer
            .view
            .as_ref()
            .unwrap()
            .rect(app.layout.window)
            .unwrap()
    };
    let draw = |app: &mut App| {
        let mut renderer = app.frame.renderer.take().unwrap();
        app.declare_base(&mut renderer);
        assert!(app.draw_scrolled(&mut renderer));
        app.frame.renderer = Some(renderer);
    };
    let initial = rect(&app);
    let anchor = (initial.x + initial.w * 0.6, initial.y + initial.h * 0.5);
    app.on_mouse_move(anchor.0, anchor.1);
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, 6.0), TouchPhase::Moved);
    let zoomed = rect(&app);
    assert!(zoomed.w > app.layout.window.w);
    assert!(((anchor.0 - zoomed.x) / zoomed.w - 0.6).abs() < 0.01);

    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(anchor.0 + 54.0, 4.0);
    app.on_mouse_up(MouseButton::Left);
    assert!(app.markdown_image_viewer_open());
    assert!(rect(&app).x > zoomed.x);
    draw(&mut app);

    // 缩小留下的区域须恢复成同一份遮罩。与强制整帧得到的画面逐像素比较。
    app.on_wheel_event(MouseScrollDelta::LineDelta(0.0, -8.0), TouchPhase::Moved);
    draw(&mut app);
    let mut renderer = app.frame.renderer.take().unwrap();
    let partial = renderer.snapshot().unwrap().pixels.clone();
    renderer.invalidate();
    app.declare_base(&mut renderer);
    assert!(app.draw_scrolled(&mut renderer));
    assert!(partial == renderer.snapshot().unwrap().pixels);
    app.frame.renderer = Some(renderer);

    click(&mut app, corner);
    assert!(!app.markdown_image_viewer_open());
    assert_eq!(app.editor.active().unwrap().selection, selection);
    assert_eq!(app.preview.markdown.scroll(), scroll);
    assert_eq!(
        app.editor.active().unwrap().preview_mode(),
        PreviewMode::Split
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_images_come_from_the_cache_and_can_be_turned_off() {
    use crate::app::preview::markdown::{ImageSlot, image_path};
    use crate::layout::Setting;

    // 一个不会联网的地址：先将已下载的文件放入缓存，预览直接读取缓存。
    let url = format!("https://example.invalid/{}/badge", std::process::id());
    let cached = image_path(None, &url, true).unwrap();
    assert_eq!(image_path(None, &url, false), None);
    std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
    std::fs::write(&cached, LOGO).unwrap();

    let dir = sample_folder("md-remote");
    let path = dir.join("README.md");
    std::fs::write(&path, format!("![徽章]({url})\n")).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert!(matches!(
        app.preview.markdown.images.get(&cached),
        Some(ImageSlot::Ready { pixels, .. }) if !pixels.is_empty()
    ));
    assert_eq!(app.preview.markdown.layout.as_ref().unwrap().chars(), 0);

    let source = app.editor.active().unwrap().id;
    let image = app.hits.markdown_pictures[0].0;
    click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    app.wait_for_markdown_image_viewer();
    assert_eq!(app.editor.active().unwrap().id, source);
    assert_eq!(app.editor.tab_count(), 1);
    let viewer = app.preview.markdown_image_viewer.view.as_ref().unwrap();
    assert_eq!(viewer.picture.as_ref().unwrap().format, "SVG");

    // 关闭联网：退出查看并显示替代文字。
    app.settings_toggle(Setting::RemoteImages);
    assert_eq!(app.config.markdown_remote_images, Some(false));
    settle(&mut app);
    assert!(!app.markdown_image_viewer_open());
    assert!(app.preview.markdown.images.is_empty());
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    assert_eq!(laid.text(0, laid.chars()), "徽章\n");

    let _ = std::fs::remove_file(&cached);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_image_cache_drops_old_and_partial_files() {
    use crate::app::preview::markdown::{CACHE_AGE, clean_cache};
    use std::time::{Duration, SystemTime};

    let dir = sample_folder("md-cache");
    std::fs::write(dir.join("used.png"), b"x").unwrap();
    std::fs::write(dir.join("old.png"), b"x").unwrap();
    std::fs::write(dir.join("half.part123"), b"x").unwrap();
    // 将时间推后 2 小时：未下载完的临时文件视为过期，图片仍保留。
    let later = SystemTime::now() + Duration::from_secs(2 * 3600);
    clean_cache(&dir, later);
    assert!(!dir.join("half.part123").exists());
    assert!(dir.join("old.png").exists());
    // 刚用过的文件更新过修改时间，保留；超过 30 天未用的删除。
    let file = std::fs::File::options()
        .write(true)
        .open(dir.join("used.png"))
        .unwrap();
    file.set_modified(later + CACHE_AGE).unwrap();
    clean_cache(&dir, later + CACHE_AGE + Duration::from_secs(60));
    assert!(dir.join("used.png").exists());
    assert!(!dir.join("old.png").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn markdown_keeps_only_the_images_on_screen() {
    use crate::app::preview::markdown::ImageSlot;

    // 24 张 800 × 600 的图，每张解码后 1.9 MB；图与图之间有文字，一屏放不下几张。
    const COUNT: usize = 24;
    let dir = sample_folder("md-many-images");
    let rgba = vec![200u8; 800 * 600 * 4];
    let png = winc_editor::paste::encode_png(800, 600, &rgba).unwrap();
    let mut text = String::new();
    for i in 0..COUNT {
        std::fs::write(dir.join(format!("p{i}.png")), &png).unwrap();
        text.push_str(&format!(
            "第 {i} 张图之前的一段文字。\n\n![图 {i}](p{i}.png)\n\n"
        ));
    }
    let path = dir.join("IMAGES.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);

    // 返回（已知宽高的图片数，留有像素的图片，留有解码后图片的张数）。
    let held = |app: &App| {
        let (mut ready, mut drawn, mut decoded) = (0, Vec::new(), 0);
        for (path, slot) in &app.preview.markdown.images {
            if let ImageSlot::Ready {
                picture, pixels, ..
            } = slot
            {
                ready += 1;
                if !pixels.is_empty() {
                    drawn.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
                decoded += usize::from(picture.is_some());
            }
        }
        drawn.sort();
        (ready, drawn, decoded)
    };

    // 每张图的宽高都已知（排版需要），只有屏幕上的几张留有像素，解码后的图片全部释放。
    let (ready, top, decoded) = held(&app);
    assert_eq!(ready, COUNT);
    assert!(!top.is_empty() && top.len() < COUNT / 2, "{top:?}");
    assert!(top.contains(&"p0.png".to_owned()), "{top:?}");
    assert_eq!(decoded, 0);

    // 滚动到末尾：换成末尾的几张，开头的像素已经释放。
    let end = app.preview.markdown.height;
    app.preview.markdown.scroll_to(end);
    settle(&mut app);
    let (_, bottom, decoded) = held(&app);
    assert!(!bottom.is_empty() && bottom.len() < COUNT / 2, "{bottom:?}");
    assert!(
        bottom.contains(&format!("p{}.png", COUNT - 1)),
        "{bottom:?}"
    );
    assert!(!bottom.contains(&"p0.png".to_owned()), "{bottom:?}");
    assert_eq!(decoded, 0);

    // 滚回开头：已经释放的图片重新读取并绘制。
    app.preview.markdown.scroll_to(0.0);
    settle(&mut app);
    assert_eq!(held(&app).1, top);
}

#[test]
fn failed_images_offer_a_targeted_retry_without_reparsing_the_document() {
    use crate::app::preview::markdown::ImageSlot;
    use std::sync::Arc;

    let source = "![missing picture](retry.svg)

Unrelated text

![other picture](other.svg)
";
    let (mut app, dir) = image_document("md-image-targeted-retry", source);
    let path = app
        .editor
        .active()
        .unwrap()
        .path
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .join("retry.svg");
    let other = path.with_file_name("other.svg");
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Failed)
    ));
    assert!(
        crate::app::preview::markdown::laid::full_text(&app)
            .unwrap()
            .contains("missing picture")
    );
    put_caret(&mut app, "Unrelated text", false);
    let rect = app
        .hits
        .markdown_pictures
        .iter()
        .find(|(_, p)| p == &path)
        .unwrap()
        .0;
    let at = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let source_at = crate::app::preview::markdown::laid::source_at(&app, at.0, at.1).unwrap();
    assert_ne!(app.live_caret_source(), Some(source_at));
    // 左键仍按替代文字放置光标，右键提供失败图片的操作。
    click(&mut app, at);
    assert_eq!(app.live_caret_source(), Some(source_at));
    assert_eq!(app.editor.tab_count(), 1);
    right_click(&mut app, at);
    assert!(menu_commands(&app).contains(&(MenuCommand::RetryImage, true)));
    assert!(menu_commands(&app).contains(&(MenuCommand::ImageFailure, true)));
    assert!(
        !menu_commands(&app)
            .iter()
            .any(|(command, _)| *command == MenuCommand::CopyImage)
    );
    app.run_menu_command(MenuCommand::ImageFailure);
    assert_eq!(
        app.status.message.as_deref(),
        Some(winc_i18n::t!("preview-markdown-image-read-failed"))
    );
    // Restore just this file; the second missing image must remain failed.
    std::fs::write(&path, LOGO).unwrap();
    right_click(&mut app, (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    // 光标移动本身会改变编辑态排版；仅比较重试前后是否复用无关块。
    settle(&mut app);
    let parsed = Arc::clone(app.preview.markdown.parsed.as_ref().unwrap());
    let text_block = Arc::clone(&app.preview.markdown.layout.as_ref().unwrap().blocks[1].block);
    app.run_menu_command(MenuCommand::RetryImage);
    settle(&mut app);
    assert!(matches!(
        app.preview.markdown.images.get(&path),
        Some(ImageSlot::Ready { .. })
    ));
    assert!(matches!(
        app.preview.markdown.images.get(&other),
        Some(ImageSlot::Failed)
    ));
    assert!(Arc::ptr_eq(
        &parsed,
        app.preview.markdown.parsed.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &text_block,
        &app.preview.markdown.layout.as_ref().unwrap().blocks[1].block
    ));
    assert_eq!(doc_text(&app), source);
    std::fs::remove_dir_all(dir).unwrap();
}
