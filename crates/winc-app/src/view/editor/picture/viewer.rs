//! 整窗查看的图片浮层。复用按物理像素对齐、裁剪和缩放的图片绘制逻辑。

use super::*;

/// 有快照时恢复暗下来的窗口。首帧或尺寸变化时，在正常画面上铺遮罩并重新保存。
pub(in crate::view) fn draw(app: &mut App, frame: &mut Frame<'_>, capture: bool) -> bool {
    let Some(view) = app.preview.markdown_image_viewer.view.as_mut() else {
        return false;
    };
    let area = frame.bounds();
    let black = Color::hex(0);
    if view.backdrop.covers(area, frame.scale()) {
        frame.restore(&view.backdrop, black.alpha(0.0));
    } else if capture {
        frame.rect(area, black.alpha(0.65));
        frame.capture_into(area, &mut view.backdrop);
    } else {
        return false;
    }
    draw_image(app, frame, area);
    true
}

fn draw_image(app: &mut App, frame: &mut Frame<'_>, area: Rect) {
    let Some(view) = app.preview.markdown_image_viewer.view.as_ref() else {
        return;
    };
    let Some(rect) = view.rect(area) else {
        return;
    };
    let scale = frame.scale();
    let shown = Placed::new(rect, scale, area);
    let Some(seen) = shown.seen() else {
        return;
    };
    let native = view.picture.as_ref().and_then(|p| match &p.source {
        Source::Raster(pixels) => Some(pixels),
        Source::Vector(_) => None,
    });
    let direct = native.is_some_and(|p| {
        let zoom = PIXEL_ZOOM * scale;
        shown.size == (p.width, p.height)
            || (shown.size.0 as f32 >= p.width as f32 * zoom
                && shown.size.1 as f32 >= p.height as f32 * zoom)
    });
    let sharp = view.sharp.as_ref().filter(|_| !direct);
    let bitmap = native.or(view.thumbnail.as_deref());
    let sharp = sharp.map(|raster| (raster, shown.part(raster)));
    if let Some(pixels) = bitmap {
        let visible = shown.whole().intersect(area);
        for strip in outside(visible, sharp.map(|(_, part)| part)) {
            blit(frame, shown.whole(), shown.size, pixels, strip);
        }
    }
    if let Some((raster, at)) = sharp {
        draw_part(frame, &shown, raster, at);
    }
    if direct || view.picture.is_none() {
        return;
    }

    // 位图和 SVG 都只生成可见部分及四周少量像素。拖动小段距离可复用同一份结果。
    let size = if native.is_some() {
        shown.size
    } else {
        bounded(shown.size, svg::MAX_EDGE)
    };
    let [x0, y0, x1, y1] = seen;
    let seen = [
        convert(x0, shown.size.0, size.0, false),
        convert(y0, shown.size.1, size.1, false),
        convert(x1, shown.size.0, size.0, true),
        convert(y1, shown.size.1, size.1, true),
    ];
    if !view.sharp.as_ref().is_some_and(|r| r.covers(size, seen)) {
        let over = (OVERSCAN * scale).round() as u32;
        app.render_markdown_image_viewer(size, padded_region(seen, size, over));
    }
}
