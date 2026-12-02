//! 正文与缩略图共用的坐标映射：固定行高或全文适应，绘制与拖动使用同一比例。

use cpui_render::Rect;
use winc_config::MinimapMode;

use crate::theme::MINIMAP_ROW;

/// 绘制、视口指示和鼠标拖动共用的几何；所有坐标都以逻辑像素计。
pub(crate) struct Mapping {
    pub scale: f32,
    /// 横向保持普通行高对应的缩放，全文适应只压缩纵向。
    pub width_scale: f32,
    pub fit: bool,
    /// 缩略图窗口顶部对应的正文坐标，包含正文上边距。
    pub first: f32,
    /// 缩略图窗口可容纳的正文高度。
    pub visible: f32,
    pub slider: Rect,
    top: f64,
    track: f64,
    max_scroll: f64,
}

impl Mapping {
    pub fn new(
        area: Rect,
        content: f32,
        viewport: f32,
        scroll: f32,
        base: f32,
        mode: MinimapMode,
    ) -> Self {
        // Markdown 正文行高为字号的 1.5 倍；与源码概览一样，每行约占 2 个逻辑像素。
        let width_scale = (MINIMAP_ROW / (base * 1.5).max(1.0)).min(1.0);
        let viewport = f64::from(viewport.max(0.0));
        let content = f64::from(content.max(0.0)).max(viewport);
        let height = f64::from(area.h.max(0.0));
        let fit = mode == MinimapMode::Fit;
        let factor = if fit {
            f64::from(width_scale).min(height / content.max(1.0))
        } else {
            f64::from(width_scale)
        };
        let mapped = (content * factor).min(height);
        let natural = (viewport * factor).min(mapped);
        // 很长的文档也留出可拖动的滑块；极小轨道至多占一半，仍可到达首尾。
        let slider_h = if fit {
            natural.max(12.0_f64.min(mapped / 2.0)).min(mapped)
        } else {
            natural
        };
        let track = (mapped - slider_h).max(0.0);
        let max_scroll = (content - viewport).max(0.0);
        let scroll = f64::from(scroll).clamp(0.0, max_scroll);
        let offset = if max_scroll > 0.0 {
            scroll / max_scroll * track
        } else {
            0.0
        };
        Self {
            scale: factor as f32,
            width_scale,
            fit,
            first: if fit {
                0.0
            } else {
                ((scroll * factor - offset) / factor).max(0.0) as f32
            },
            visible: if factor > 0.0 {
                (height / factor) as f32
            } else {
                0.0
            },
            slider: Rect::new(area.x, area.y + offset as f32, area.w, slider_h as f32),
            top: f64::from(area.y),
            track,
            max_scroll,
        }
    }

    /// `grab` 是指针到滑块顶部的距离；点击轨道空白时传入滑块高度的一半。
    pub fn scroll_at(&self, y: f32, grab: f32) -> f32 {
        if self.track <= 0.0 {
            return 0.0;
        }
        let position = (f64::from(y) - self.top - f64::from(grab)) / self.track;
        (position.clamp(0.0, 1.0) * self.max_scroll) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
    }

    #[test]
    fn line_scale_stays_fixed_and_short_documents_keep_their_empty_space() {
        let area = Rect::new(900.0, 30.0, 72.0, 600.0);
        let short = Mapping::new(area, 1200.0, 600.0, 300.0, 15.0, MinimapMode::Fixed);
        let long = Mapping::new(area, 24000.0, 600.0, 11700.0, 15.0, MinimapMode::Fixed);
        near(short.scale * 22.5, 2.0);
        assert_eq!(short.scale, long.scale);
        near(short.first, 0.0);
        assert!(short.slider.bottom() < area.bottom());
        near(short.slider.y, area.y + 300.0 * short.scale);
        // 短文概览之外的空白点击应到文末，不按整根概览高度再压缩一次。
        near(short.scroll_at(area.bottom(), short.slider.h / 2.0), 600.0);
        assert!(long.first > 0.0);
    }

    #[test]
    fn viewport_and_drag_mapping_agree_for_short_and_long_documents() {
        for base in [10.0, 15.0, 30.0] {
            for height in [300.0, 700.0] {
                let area = Rect::new(100.0, 41.0, 72.0, height);
                for content in [height, height * 2.0, height * 50.0] {
                    let max = content - height;
                    for share in [0.0, 0.25, 0.5, 0.9, 1.0] {
                        let scroll = max * share;
                        let map =
                            Mapping::new(area, content, height, scroll, base, MinimapMode::Fixed);
                        let grab = map.slider.h / 3.0;
                        near(map.scroll_at(map.slider.y + grab, grab), scroll);
                        near(map.scroll_at(area.y - 100.0, grab), 0.0);
                        near(map.scroll_at(area.bottom() + 100.0, grab), max);
                        near(area.y + (scroll - map.first) * map.scale, map.slider.y);
                        near(map.visible * map.scale, area.h);
                        assert!(map.slider.y >= area.y);
                        assert!(map.slider.bottom() <= area.bottom() + 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn empty_or_fully_visible_documents_have_no_scroll_target() {
        for height in [0.0, 600.0] {
            let area = Rect::new(10.0, 20.0, 72.0, height);
            for content in [0.0, height / 2.0, height] {
                let map = Mapping::new(area, content, height, 0.0, 15.0, MinimapMode::Fixed);
                near(map.first, 0.0);
                near(map.scroll_at(-1000.0, 0.0), 0.0);
                near(map.scroll_at(1000.0, 0.0), 0.0);
                assert!(map.slider.h.is_finite());
            }
        }
    }

    #[test]
    fn fitting_long_documents_keeps_the_whole_document_in_view_and_the_thumb_grabbable() {
        let area = Rect::new(100.0, 20.0, 72.0, 600.0);
        let content = 10_000_000.0;
        let max = content - area.h;
        for share in [0.0, 0.25, 0.5, 1.0] {
            let map = Mapping::new(area, content, area.h, max * share, 15.0, MinimapMode::Fit);
            near(map.first, 0.0);
            near(content * map.scale, area.h);
            near(map.slider.h, 12.0);
            assert!(map.scale < map.width_scale);
            let grab = map.slider.h / 3.0;
            assert!((map.scroll_at(map.slider.y + grab, grab) - max * share).abs() < 2.0);
            near(map.scroll_at(area.y - 10.0, grab), 0.0);
            near(map.scroll_at(area.bottom() + 10.0, grab), max);
        }
    }

    #[test]
    fn fit_does_not_enlarge_short_documents_or_produce_invalid_zero_height_geometry() {
        for height in [0.0, 1.0, 600.0] {
            let area = Rect::new(0.0, 0.0, 72.0, height);
            let fit = Mapping::new(area, 1200.0, height, 300.0, 15.0, MinimapMode::Fit);
            let fixed = Mapping::new(area, 1200.0, height, 300.0, 15.0, MinimapMode::Fixed);
            assert!(fit.scale <= fixed.scale);
            assert!(fit.visible.is_finite());
            assert!(fit.slider.h <= height);
            if height == 600.0 {
                near(fit.scale, fixed.scale);
                near(fit.first, 0.0);
                assert!(fit.slider.bottom() < area.bottom());
            }
        }
    }
}
