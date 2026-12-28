//! 预览缩略图绘制缓存的窗口轮廓或全文聚合图片，不读取文档或加载图片。

use cpui_render::{Frame, Rect};

use crate::app::App;
use crate::app::preview::markdown::diagnostics::phases::{Counter, Phase, Trace};
use crate::app::preview::markdown::minimap::{Kind, UpdatePolicy};

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>) {
    let mut trace = app
        .preview
        .markdown
        .diagnostics
        .as_ref()
        .map(|_| Trace::new());
    let Some(map) = app.markdown_minimap_mapping() else {
        return;
    };
    let Some(laid) = &app.preview.markdown.layout else {
        return;
    };
    let area = app.layout.markdown_minimap;
    let p = &app.palette;
    frame.rect(area, p.markdown_bg());
    // 滑块先画，保留文字实际颜色及空隙；拖动离开地图时仍保持活动状态。
    let active = app.markdown_minimap_active();
    let color = if active { p.selected_inactive } else { p.hover };
    frame.rect_clipped(map.slider, 2.0, color.alpha(color.a * 0.6), area);

    if map.fit {
        let work = trace
            .as_ref()
            .map(|_| app.preview.markdown.minimap.fit_work());
        let image = app.preview.markdown.minimap.fit_image_with_policy(
            area,
            &map,
            laid.pad,
            frame.scale(),
            UpdatePolicy {
                // 图片等按需块可能长期保留占位。没有后续排版帧时，立即提交最后一批轮廓。
                initial_incomplete: laid.incomplete()
                    && (app.preview.markdown.catch_up.pending || laid.has_idle_work()),
                force: active,
            },
        );
        if let (Some(trace), Some(before)) = (&mut trace, work) {
            let after = app.preview.markdown.minimap.fit_work();
            let full = after.full_builds != before.full_builds;
            let partial = after.partial_builds != before.partial_builds;
            let counter = if after.deferred {
                Counter::FitDeferred
            } else if full || partial {
                Counter::FitRebuilds
            } else {
                Counter::FitReuses
            };
            trace.add_count(counter, 1);
            trace.add_count(Counter::FitFullBuilds, usize::from(full));
            trace.add_count(Counter::FitPartialBuilds, usize::from(partial));
            trace.add_count(Counter::FitRows, after.rows);
            trace.mark(Phase::MinimapFitPrepare);
        }
        frame.pixels_scaled(area, image.width, image.height, &image.rgba, area);
        if let Some(trace) = &mut trace {
            trace.mark(Phase::MinimapFitBlit);
        }
    } else {
        let scale_x = map
            .width_scale
            .min((area.w - 8.0).max(1.0) / laid.key.width.max(1.0));
        let first = map.first - laid.pad;
        for mark in app
            .preview
            .markdown
            .minimap
            .visible(first, first + map.visible)
        {
            let rect = Rect::new(
                area.x + 4.0 + mark.rect.x * scale_x,
                area.y + (mark.rect.y - first) * map.scale,
                mark.rect.w * scale_x,
                (mark.rect.h * map.scale).max(0.5),
            );
            let opacity = if mark.kind == Kind::Image { 0.55 } else { 0.75 };
            let color = mark.color.alpha(mark.color.a * opacity);
            if mark.outline {
                // 图片、公式和图形仅保留边界，不解码也不生成离屏纹理。
                let edge = 0.75f32.min(rect.w / 2.0).min(rect.h / 2.0);
                for line in [
                    Rect::new(rect.x, rect.y, rect.w, edge),
                    Rect::new(rect.x, rect.bottom() - edge, rect.w, edge),
                    Rect::new(rect.x, rect.y, edge, rect.h),
                    Rect::new(rect.right() - edge, rect.y, edge, rect.h),
                ] {
                    frame.rect_clipped(line, 0.0, color, area);
                }
            } else {
                frame.rect_clipped(rect, 0.0, color, area);
            }
        }
        if let Some(trace) = &mut trace {
            trace.add_count(Counter::FixedDraws, 1);
            trace.mark(Phase::MinimapFixedDraw);
        }
    }
    if let Some(trace) = trace
        && let Some(diagnostics) = app.preview.markdown.diagnostics.as_mut()
    {
        diagnostics.record_phases(trace);
    }
}
