//! `markdown` 的测试辅助：读取排版结果中图形超出内容的宽度和表格单元格的位置，供预览的
//! 界面测试检查和点击。

use super::*;

pub(crate) use winc_preview::markdown::slug;

/// 快照中的拖动把手与实际折叠箭头之间的距离使用界面相同的列宽和箭头大小。
pub(crate) fn fold_arrow_center(left: f32, area: Rect) -> f32 {
    overlay::fold_arrow(heading_fold_column(left, area)).0
}

/// 绘制的框和线超出内容宽度的量（逻辑像素，未超出时不大于 0），供测试检查图是否完整显示。
pub(crate) fn overflow(app: &App) -> f32 {
    let Some(laid) = app.preview.markdown.layout.as_ref() else {
        return 0.0;
    };
    let right = laid
        .blocks
        .iter()
        .flat_map(|block| block.block.items.iter())
        .filter_map(|item| match item {
            Item::Fill { rect, .. } | Item::Path { rect, .. } | Item::Polygon { rect, .. } => {
                Some(rect.right())
            }
            _ => None,
        })
        .fold(0.0, f32::max);
    right - laid.key.width
}

/// 第一张表格各单元格在窗口中的范围，按行排列，供测试点击单元格。
pub(crate) fn table_cells(app: &App) -> Vec<Vec<Rect>> {
    let Some(laid) = app.preview.markdown.layout.as_ref() else {
        return Vec::new();
    };
    let origin = app.preview.markdown.area.y + laid.pad - app.preview.markdown.scroll();
    for (block, top) in laid.blocks.iter().zip(&laid.tops) {
        for item in block.block.items.iter() {
            if let Item::Table {
                rect, cols, rows, ..
            } = item
            {
                let mut y = origin + top + rect.y;
                return rows
                    .iter()
                    .map(|h| {
                        let mut x = laid.left + rect.x;
                        let row = cols
                            .iter()
                            .map(|w| {
                                let cell = Rect::new(x, y, *w, *h);
                                x += w;
                                cell
                            })
                            .collect();
                        y += h;
                        row
                    })
                    .collect();
            }
        }
    }
    Vec::new()
}

/// 分栏时编辑区光标所在行的竖条（窗口坐标），与绘制时相同；没有该光标时返回 `None`。
pub(crate) fn mirrored_caret_bar(app: &App) -> Option<Rect> {
    let laid = app.preview.markdown.layout.as_ref()?;
    let (_, y, h) = laid.caret_point(app.markdown_caret_source()?)?;
    let max = (app.preview.markdown.height - app.preview.markdown.area.h).max(0.0);
    let scroll = app.preview.markdown.scroll().min(max);
    Some(caret_bar(
        laid,
        (y, h),
        app.preview.markdown.area.y - scroll,
    ))
}

#[test]
fn heading_labels_keep_unicode_spacing_and_image_marker_semantics() {
    for (text, expected) in [
        ("", ""),
        ("普通标题 Title", "普通标题 Title"),
        ("  Title  ", "Title"),
        ("甲\t\n\r乙", "甲 乙"),
        ("甲\u{0000}\u{0007}\u{007f}乙", "甲 乙"),
        ("\u{00a0}甲\u{2003}\u{3000}乙\u{202f}", "甲 乙"),
        ("甲\u{fffc}乙", "甲乙"),
        ("甲 \u{fffc} 乙", "甲 乙"),
        ("\u{fffc}\t\u{0000}\u{00a0}", ""),
        ("\u{200b}", "\u{200b}"),
        ("👩‍💻 编程", "👩‍💻 编程"),
    ] {
        assert_eq!(heading_title(text), expected, "{text:?}");
        assert_eq!(heading_has_text(text), !expected.is_empty(), "{text:?}");
    }
}

#[test]
fn outline_needs_two_titles_with_displayable_text() {
    let mut parsed = winc_preview::markdown::parse("# First\n\n# Second\n");
    assert!(has_outline(&parsed));
    let winc_preview::markdown::Block::Heading(_, inline) = &mut parsed.blocks[1] else {
        panic!("测试文档应有两个标题");
    };
    inline.text = "\u{fffc}\u{0000}\u{3000}".into();
    assert!(!has_outline(&parsed));
    let winc_preview::markdown::Block::Heading(_, inline) = &mut parsed.blocks[1] else {
        unreachable!();
    };
    inline.text = "\u{fffc}标题\n".into();
    assert!(has_outline(&parsed));
}

#[test]
fn outline_width_keeps_its_bounds_and_stops_measuring_when_saturated() {
    let inner = TOC_PAD + 8.0;
    assert_eq!(toc_natural_width([], inner), 180.0);
    assert_eq!(toc_natural_width([80.0, 90.0], inner), 180.0);
    assert_eq!(toc_natural_width([150.0, 170.0, 100.0], inner), 214.0);
    assert_eq!(toc_natural_width([275.75], inner), 319.75);
    assert_eq!(toc_natural_width([276.0], inner), 320.0);
    assert_eq!(toc_natural_width([500.0], inner), 320.0);

    let mut measured = 0;
    let widths = (0..1724).map(|i| {
        measured += 1;
        if i == 2 { 276.0 } else { 100.0 }
    });
    assert_eq!(toc_natural_width(widths, inner), 320.0);
    assert_eq!(measured, 3, "达到宽度上限后不应测量屏外的其余标题");
}

#[test]
fn a_skipped_dragged_block_still_registers_its_images() {
    use std::collections::HashMap;
    use std::path::PathBuf;

    let path = PathBuf::from("assets/example.png");
    let items = vec![Item::Image {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        path: path.clone(),
        at: None,
        source_end: None,
        caret: (0.0, 0.0),
    }];
    let slots: HashMap<PathBuf, ImageSlot> = HashMap::new();
    let (mut shown, mut wanted) = (Vec::new(), Vec::new());
    note_images(&items, 2.0, &slots, &mut shown, &mut wanted);
    assert_eq!(shown, std::slice::from_ref(&path));
    assert_eq!(wanted, [(path.clone(), (20, 20))]);
}
