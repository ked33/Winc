//! 仅在显式请求时测量一帧的准备、绘制和呈现，不改变绘制次数或呈现路径。

use std::time::{Duration, Instant};

/// [`crate::Renderer::draw_profiled`] 返回的一帧分段耗时；各段互不重叠。
///
/// 记录的是经过时间，包含线程被抢占和同步等待，不是 CPU 使用时间。
#[derive(Debug, Clone, Copy, Default)]
pub struct DrawTimings {
    /// 从渲染入口到画布回调开始，包含准备字形缓存、取得或重建呈现缓冲。
    /// 未调用画布回调的失败帧，整次调用都计入此项。
    pub setup_wall: Duration,
    /// 清背景及调用方绘制回调的耗时；调用方在回调中排版时也包含排版。
    pub paint_wall: Duration,
    /// 绘制结束至平台呈现和渲染器收尾完成，包含提交或同步等待。
    /// 未调用画布回调时为零；离屏绘制时只包含收尾。
    pub present_wall: Duration,
    /// 本帧是否执行完画布绘制回调。
    pub painted: bool,
    /// 平台提交是否成功；离屏绘制时表示图像写入成功，不表示已显示到屏幕。
    pub presented: bool,
}

pub(crate) struct DrawProfile {
    started: Instant,
    paint_started: Option<Instant>,
    paint_finished: Option<Instant>,
}

impl DrawProfile {
    pub(crate) fn new() -> Self {
        Self {
            started: Instant::now(),
            paint_started: None,
            paint_finished: None,
        }
    }

    pub(crate) fn begin_paint(&mut self) {
        self.paint_started = Some(Instant::now());
    }

    pub(crate) fn end_paint(&mut self) {
        self.paint_finished = Some(Instant::now());
    }

    pub(crate) fn finish(self, presented: bool) -> DrawTimings {
        self.finish_at(Instant::now(), presented)
    }

    fn finish_at(self, finished: Instant, presented: bool) -> DrawTimings {
        let (Some(paint_started), Some(paint_finished)) = (self.paint_started, self.paint_finished)
        else {
            return DrawTimings {
                setup_wall: finished.saturating_duration_since(self.started),
                ..DrawTimings::default()
            };
        };
        DrawTimings {
            setup_wall: paint_started.saturating_duration_since(self.started),
            paint_wall: paint_finished.saturating_duration_since(paint_started),
            present_wall: finished.saturating_duration_since(paint_finished),
            painted: true,
            presented,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Frame, Rect, Renderer};

    #[test]
    fn unavailable_buffer_counts_as_setup_without_paint_or_present() {
        let profile = DrawProfile::new();
        let finished = profile.started + Duration::from_millis(12);
        let sample = profile.finish_at(finished, false);
        assert_eq!(sample.setup_wall, Duration::from_millis(12));
        assert_eq!(sample.paint_wall, Duration::ZERO);
        assert_eq!(sample.present_wall, Duration::ZERO);
        assert!(!sample.painted);
        assert!(!sample.presented);
    }

    #[test]
    fn failed_present_preserves_all_three_non_overlapping_stages() {
        let started = Instant::now();
        let profile = DrawProfile {
            started,
            paint_started: Some(started + Duration::from_millis(2)),
            paint_finished: Some(started + Duration::from_millis(7)),
        };
        let sample = profile.finish_at(started + Duration::from_millis(10), false);
        assert_eq!(sample.setup_wall, Duration::from_millis(2));
        assert_eq!(sample.paint_wall, Duration::from_millis(5));
        assert_eq!(sample.present_wall, Duration::from_millis(3));
        assert!(sample.painted);
        assert!(!sample.presented);
    }

    #[test]
    fn profiled_draw_preserves_pixels_and_calls_the_painter_once() {
        fn paint(frame: &mut Frame<'_>) {
            frame.rect(Rect::new(3.0, 2.0, 7.0, 4.0), Color::hex(0xf0b020));
        }

        let mut renderer =
            Renderer::offscreen(20.0, 12.0, 1.0, Color::hex(0x102030), None, None).unwrap();
        let base = [(Rect::new(0.0, 0.0, 12.0, 6.0), Color::hex(0x304050))];
        renderer.base_next_frame(&base);
        assert!(renderer.draw(paint));
        let expected = renderer.image().unwrap().pixels.clone();
        renderer.base_next_frame(&base);
        let mut calls = 0;
        let (drawn, sample) = renderer.draw_profiled(|frame| {
            calls += 1;
            paint(frame);
        });
        assert!(drawn);
        assert!(sample.painted);
        assert!(sample.presented);
        assert_eq!(calls, 1);
        assert_eq!(renderer.image().unwrap().pixels, expected);
    }
}
