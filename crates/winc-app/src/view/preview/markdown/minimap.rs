//! 预览缩略图只绘制缓存的结构色块与视口滑块，不读取文档或加载图片。

use winc_render::{Frame, Rect};

use crate::app::preview::markdown::minimap::Kind;
use crate::app::{App, Hover};

pub(super) fn draw(app: &App, frame: &mut Frame<'_>) {
    let area = app.layout.markdown_minimap;
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let Some(laid) = &app.preview.markdown.layout else {
        return;
    };
    let p = &app.palette;
    frame.rect(area, p.editor_bg);
    frame.rect(Rect::new(area.x, area.y, 1.0, area.h), p.separator);
    let width = (area.w - 10.0).max(1.0);
    let total = app.preview.markdown.height.max(area.h).max(1.0);
    let origin = area.y + laid.pad / total * area.h;
    let height = laid.height / total * area.h;
    for mark in app.preview.markdown.minimap.scene() {
        let color = match mark.kind {
            Kind::Text => p.text_muted.alpha(0.45),
            Kind::Code => p.syntax_keyword.alpha(0.4),
            Kind::Table => p.accent.alpha(0.4),
            Kind::Image => p.syntax_string.alpha(0.5),
        };
        let rect = Rect::new(
            area.x + 5.0 + mark.rect.x * width,
            origin + mark.rect.y * height,
            mark.rect.w * width,
            (mark.rect.h * height).max(0.5),
        );
        frame.rect_clipped(rect, color, 0.0, area);
    }
    if let Some(slider) = app.markdown_minimap_view() {
        let active = app.pointer.hover == Hover::MarkdownMinimap;
        let color = if active { p.selected_inactive } else { p.hover };
        frame.rect_clipped(slider, color.alpha(0.6), 2.0, area);
        frame.rect_clipped(
            Rect::new(slider.x, slider.y, 2.0, slider.h),
            p.accent.alpha(0.65),
            0.0,
            area,
        );
    }
}
