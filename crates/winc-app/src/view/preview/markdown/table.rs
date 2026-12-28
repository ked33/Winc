//! 预览中比正文宽的表格：两侧的渐隐、横向滚动条，以及可编辑的预览中表格上方的工具栏。

use super::*;

/// 与文字使用相同的向外取整裁剪边界，铺满吸顶表头遮住的物理像素。
pub(super) fn draw_header_background(frame: &mut Frame<'_>, rect: Rect, color: Color) {
    // 矩形边缘四舍五入，文字裁剪边缘向外取整；小数缩放时直接画 rect 会漏出一行正文。
    // 实底向外多画一个物理像素，再裁剪回原范围，保持布局与命中区域不变。
    let pixel = 1.0 / frame.scale();
    frame.rect_clipped(rect.inset(-pixel, -pixel), 0.0, color, rect);
}

/// 正文光标不能透到吸顶表头上；表头自己的光标裁剪在吸顶区域内。
pub(super) fn caret_clip(area: Rect, head: Option<&StickyHeader>, x: f32, pinned: bool) -> Rect {
    let Some(head) = head else {
        return area;
    };
    if pinned {
        return area.intersect(head.rect);
    }
    if (head.rect.x..=head.rect.right()).contains(&x) {
        return Rect::new(
            area.x,
            head.rect.bottom(),
            area.w,
            (area.bottom() - head.rect.bottom()).max(0.0),
        );
    }
    area
}

/// 返回未被覆盖的可见矩形，绘制裁剪与鼠标命中共用。
pub(super) fn uncovered(rect: Rect, cover: Rect) -> Vec<Rect> {
    let cut = rect.intersect(cover);
    if cut.w <= 0.0 || cut.h <= 0.0 {
        return vec![rect];
    }
    [
        Rect::new(rect.x, rect.y, rect.w, cut.y - rect.y),
        Rect::new(rect.x, cut.bottom(), rect.w, rect.bottom() - cut.bottom()),
        Rect::new(rect.x, cut.y, cut.x - rect.x, cut.h),
        Rect::new(cut.right(), cut.y, rect.right() - cut.right(), cut.h),
    ]
    .into_iter()
    .filter(|r| r.w > 0.0 && r.h > 0.0)
    .collect()
}

/// 吸顶表头遮住的正文控件不再响应鼠标；跨越遮挡边缘的链接保留其余可见区域。
pub(super) fn cover_header_hits(hits: &mut crate::app::hits::Hits, cover: Rect) {
    fn clip<T: Clone>(items: &mut Vec<(Rect, T)>, cover: Rect) {
        *items = items
            .drain(..)
            .flat_map(|(rect, value)| {
                uncovered(rect, cover)
                    .into_iter()
                    .map(move |r| (r, value.clone()))
            })
            .collect();
    }
    hits.markdown_code_blocks = hits
        .markdown_code_blocks
        .drain(..)
        .flat_map(|rect| uncovered(rect, cover))
        .collect();
    hits.markdown_links = hits
        .markdown_links
        .drain(..)
        .flat_map(|(rect, url, text, title)| {
            uncovered(rect, cover)
                .into_iter()
                .map(move |r| (r, url.clone(), text.clone(), title.clone()))
        })
        .collect();
    clip(&mut hits.markdown_pictures, cover);
    clip(&mut hits.markdown_picture_sources, cover);
    // 缩放把手依赖图片的完整范围；被盖住的图片本帧不提供把手。
    hits.markdown_images.retain(|image| {
        let cut = image.rect.intersect(cover);
        cut.w <= 0.0 || cut.h <= 0.0
    });
}

/// 画可横向滚动的表格被裁掉一侧的渐隐，提示可以横向滚动：`strip` 是显示区域（窗口坐标），
/// `off` 是滚动位置。渐隐的强度随离该侧尽头的距离在 [`TABLE_FADE`] 内线性变化，裁剪到 `area` 内。
pub(in crate::view) fn draw_table_fades(
    wallpaper: bool,
    frame: &mut Frame<'_>,
    p: &Palette,
    scroller: &winc_typeset::Scroller,
    strip: Rect,
    off: f32,
    area: Rect,
) {
    let max = scroller.max();
    if max <= 0.0 {
        return;
    }
    let table = Rect::new(
        strip.x,
        strip.y,
        strip.w,
        strip.h - winc_typeset::SCROLL_BAR_ROOM,
    );
    let left = (off / TABLE_FADE).min(1.0);
    let right = ((max - off) / TABLE_FADE).min(1.0);
    let bg = match scroller.bg {
        Some(over) => Color {
            r: p.editor_bg.r + (over.r - p.editor_bg.r) * over.a,
            g: p.editor_bg.g + (over.g - p.editor_bg.g) * over.a,
            b: p.editor_bg.b + (over.b - p.editor_bg.b) * over.a,
            a: 1.0,
        },
        None => p.editor_bg,
    };
    frame.within(table.intersect(area), |frame| {
        if left > 0.0 {
            let edge = Rect::new(table.x, table.y, TABLE_FADE, table.h);
            frame.with_opacity(left, |f| {
                crate::view::fade_along(wallpaper, f, edge, bg, 90.0)
            });
        }
        if right > 0.0 {
            let edge = Rect::new(table.right() - TABLE_FADE, table.y, TABLE_FADE, table.h);
            frame.with_opacity(right, |f| {
                crate::view::fade_along(wallpaper, f, edge, bg, 270.0)
            });
        }
    });
}

/// 画表格 `chosen`（表格、滚动位置、是否因鼠标所在而选中）的水平滚动条，与其他区域的滚动条
/// 一致：内容超出区域时常驻显示，悬停或拖动时加深（见 `App::scrollbar_look`）。
pub(super) fn draw_table_scrollbar(
    app: &mut App,
    frame: &mut Frame<'_>,
    chosen: Option<(TableBar, f32, bool)>,
    area: Rect,
) {
    app.hits.markdown_table_bar = chosen.map(|(bar, ..)| bar);
    let Some((bar, off, hovered)) = chosen else {
        return;
    };
    if hovered {
        app.preview.markdown.last_table = Some(bar.key);
    }
    let thumb = crate::layout::hscrollbar_thumb(bar.track, off, bar.content);
    // 滚动条状态按表格区分：换到另一个表格时不沿用上一个表格的高亮过渡。
    let owner = ((bar.key.0 as u64) << 32) | bar.key.1 as u64;
    let look = app.scrollbar_look(
        ScrollArea::MarkdownTable,
        owner,
        off,
        thumb.map(|_| bar.track),
    );
    if let Some(thumb) = thumb {
        let p = &app.palette;
        frame.within(area, |frame| crate::view::draw_thumb(frame, p, thumb, look));
    }
}

/// 表格工具栏的按钮：链接中 [`TABLE`] 之后的操作名和按钮文字（三个对齐按钮绘制为图标）。
fn table_tools() -> [(&'static str, &'static str); 8] {
    [
        ("left", ""),
        ("center", ""),
        ("right", ""),
        ("row", t!("preview-table-insert-row")),
        ("column", t!("preview-table-insert-column")),
        ("delete-row", t!("preview-table-delete-row")),
        ("delete-column", t!("preview-table-delete-column")),
        ("delete", t!("preview-table-delete")),
    ]
}

/// 在光标所在的表格 `table`（窗口坐标）上方绘制工具栏。
///
/// 按钮包括光标所在列的对齐方式（`align` 对应的按钮显示为按下）、插入行和列、删除当前行和列、
/// 删除整张表，并作为链接加入 `links`。右边缘对齐表格可见区域，超出时限制在预览内；上方
/// 工具栏始终跟随表格原始位置滚动，不随吸顶表头固定；超出预览的部分不绘制、不命中。
#[allow(clippy::too_many_arguments)]
pub(super) fn table_toolbar(
    frame: &mut Frame<'_>,
    p: &Palette,
    table: Rect,
    align: winc_preview::markdown::Align,
    area: Rect,
    mouse: (f32, f32),
    optical: f32,
    links: &mut Vec<crate::app::hits::MarkdownLinkHit>,
) {
    use winc_preview::markdown::Align;
    // 工具栏高 26、内边距 3、按钮字号 12（逻辑像素，取自调参）。
    let (h, pad, size) = (26.0, 3.0, 12.0);
    let tools = table_tools();
    let widths: Vec<f32> = tools
        .iter()
        .map(|(_, label)| {
            if label.is_empty() {
                h - pad * 2.0
            } else {
                frame.measure(Font::ui(size), label) + 16.0
            }
        })
        .collect();
    // 对齐与插入之间、插入与删除之间、删除整张表之前各绘制一条竖线分隔。
    let gaps = [3, 5, 7];
    let w = widths.iter().sum::<f32>() + pad * 2.0 + gaps.len() as f32 * 9.0;
    let y = table.y - h - 6.0;
    let x = (table.right().min(area.right()) - w).max(area.x);
    let bar = Rect::new(x, y, w, h);
    let visible = bar.intersect(area);
    if visible.w <= 0.0 || visible.h <= 0.0 {
        return;
    }
    frame.within(area, |frame| {
        frame.shadow(bar, 6.0, 8.0, 2.0, p.shadow, None);
    });
    frame.rect_clipped(bar, 6.0, p.popup_bg, area);
    let mut x = bar.x + pad;
    for (i, ((op, label), bw)) in tools.iter().zip(&widths).enumerate() {
        if gaps.contains(&i) {
            let line = Rect::new(x + 4.0, y + 7.0, 1.0, h - 14.0);
            frame.rect_clipped(line, 0.0, p.border, area);
            x += 9.0;
        }
        let button = Rect::new(x, y + pad, *bw, h - pad * 2.0);
        let on = match *op {
            "left" => align == Align::Left,
            "center" => align == Align::Center,
            "right" => align == Align::Right,
            _ => false,
        };
        if on {
            frame.rect_clipped(button, 4.0, p.accent.alpha(0.18), area);
        } else if button.contains(mouse.0, mouse.1) {
            frame.rect_clipped(button, 4.0, p.text.alpha(0.08), area);
        }
        let color = if on { p.accent } else { p.text_muted };
        if label.is_empty() {
            // 对齐图标：四条长短交错的横线，按对齐方式靠左、居中或靠右排列。
            let (cx, cy) = (button.x + button.w / 2.0, button.y + button.h / 2.0);
            for (k, len) in [12.0, 8.0, 12.0, 8.0].into_iter().enumerate() {
                let lx = match *op {
                    "left" => cx - 6.0,
                    "center" => cx - len / 2.0,
                    _ => cx + 6.0 - len,
                };
                let ly = cy - 5.5 + k as f32 * 3.5;
                frame.rect_clipped(Rect::new(lx, ly, len, 1.5), 0.0, color, area);
            }
        } else {
            let baseline = (button.y + button.h / 2.0 + optical).round();
            frame.text(Font::ui(size), (x + 8.0, baseline), label, color, area);
        }
        // 再次点击已选中的对齐方式时取消对齐，使对齐按钮可以切换开关。
        let op = if on { "none" } else { op };
        let hit = button.intersect(area);
        if hit.w > 0.0 && hit.h > 0.0 {
            links.push((hit, format!("{TABLE}{op}"), None, None));
        }
        x += bw;
    }
}
