//! 分栏光标标记与可折叠标题的绘制和命中。

use super::*;

/// 分栏时标出编辑区光标所在行的竖条（窗口坐标）：宽 2 逻辑像素，位于内容左侧。
///
/// `(y, h)` 是光标的上边缘（内容坐标，含上边距）和高度，`top` 是内容坐标原点的窗口纵坐标。所在
/// 行是向左展开的表格时，竖条随表格的左边缘左移，不压在表格上。
pub(crate) fn caret_bar(laid: &Laid, (y, h): (f32, f32), top: f32) -> Rect {
    let spread = (laid.table_span(y + h / 2.0 - laid.pad)).map_or(0.0, |(x, _)| x.min(0.0));
    Rect::new(laid.left + spread - FOLD_ROOM / 2.0 - 1.0, top + y, 2.0, h)
}

/// 在标题左边画收起、展开下面一节的箭头：鼠标在标题上时显示，收起的标题一直显示，朝右；
/// 点击的范围记成链接（[`FOLD`]）。
///
/// 箭头和右侧的 h1–h6 标记只使用正文左侧已有的留白，不改变标题的排版位置。竖条 `bar`
/// 落在画了箭头的标题上时控件改用强调色、不再画竖条。返回竖条是否被控件代替。
pub(super) fn draw_heading_folds(
    app: &mut App,
    frame: &mut Frame<'_>,
    area: Rect,
    bar: Option<Rect>,
) -> bool {
    let mut covered = false;
    let Some(laid) = app.preview.markdown.layout.as_ref() else {
        return covered;
    };
    let folds = (app.editor.active()).and_then(|d| app.preview.markdown.folds.get(&d.id));
    let scroll = drawn_scroll(app.preview.markdown.scroll());
    let (mx, my) = app.mouse();
    let p = &app.palette;
    let column = heading_fold_column(laid.left, area);
    let (arrow_x, arrow_size) = fold_arrow(column);
    let view = scroll - laid.pad;
    for i in laid.blocks_in(view, view + area.h) {
        let Some(section) = laid.sections.get(i).and_then(Option::as_ref) else {
            continue;
        };
        let top = area.y - scroll + laid.pad + laid.tops[i];
        let height = laid.blocks[i].block.height;
        let folded = folds.is_some_and(|f| f.contains(&section.key));
        let over = area.contains(mx, my) && (top..top + height).contains(&my);
        if !(folded || over) {
            continue;
        }
        let start = laid.ranges[i].start;
        let cy = laid
            .caret_point(start)
            .map_or(top + height / 2.0, |(_, y, h)| {
                area.y - scroll + y + h / 2.0
            });
        let hovered = app.pointer.hover == Hover::MarkdownLink(app.hits.markdown_links.len());
        let marked = bar.is_some_and(|b| (b.y..b.bottom()).contains(&cy));
        covered |= marked;
        let color = match (marked, hovered) {
            (true, _) => p.accent,
            (false, true) => p.text,
            (false, false) => p.text_dim,
        };
        let turned = if folded {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        };
        icons::chevron_turned(frame, (arrow_x, cy), arrow_size, turned, color, column);
        let label = Rect::new(
            column.x + arrow_size + 3.0,
            cy - 10.0,
            (column.w - arrow_size - 4.0).max(0.0),
            20.0,
        );
        let level = match section.level {
            1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            _ => "h6",
        };
        // 窄视口只有 20 像素留白：按实际字宽缩小标记，标题文字仍保持原位。
        let measured = frame.measure(Font::ui(HEADING_LEVEL_SIZE), level);
        let size = HEADING_LEVEL_SIZE * (label.w / measured.max(1.0)).min(1.0);
        let baseline = crate::view::ui_baseline(app, label, size);
        frame.text(
            Font::ui(size),
            (label.x, baseline),
            level,
            color,
            label.intersect(area),
        );
        let hit = Rect::new(column.x, cy - 10.0, column.w, 20.0).intersect(area);
        let url = format!("{FOLD}{}", section.key);
        app.hits.markdown_links.push((hit, url));
    }
    covered
}

/// 标题折叠控件的绘制与命中列，严格限制在正文左侧已有的留白内。
pub(super) fn heading_fold_column(left: f32, area: Rect) -> Rect {
    let width = (left - area.x).clamp(0.0, HEADING_FOLD_ROOM);
    Rect::new(left - width, area.y, width, area.h)
}

/// 留白变窄时按列宽缩小箭头，返回其中心横坐标和大小。
pub(super) fn fold_arrow(column: Rect) -> (f32, f32) {
    let size = ARROW * (column.w / HEADING_FOLD_ROOM);
    (column.x + 1.0 + size / 2.0, size)
}

/// 返回第 `i` 块的上沿到下一块上沿的距离（逻辑像素）。
pub(super) fn room_below(laid: &Laid, i: usize) -> f32 {
    let top = laid.tops[i];
    laid.tops
        .get(i + 1)
        .map_or(laid.blocks[i].block.height, |next| next - top)
}
