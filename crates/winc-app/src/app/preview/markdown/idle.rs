//! 离屏预排的低频许可：操作后冷却，定时只安排一帧，不加入持续重绘待办。

use std::time::{Duration, Instant};

use winc_editor::DocumentId;

use crate::app::{App, Drag};

use super::laid::{Key, Laid};

const QUIET: Duration = Duration::from_secs(1);
const INTERVAL: Duration = Duration::from_millis(100);
const MAX_INTERVAL: Duration = Duration::from_secs(2);
const BUDGET: Duration = Duration::from_millis(2);

#[derive(Clone, Copy, PartialEq)]
struct Context {
    document: DocumentId,
    source: usize,
    key: Key,
}

/// 至多保留一次待消费的许可；不持有文档、排版块或后台任务。
pub(crate) struct IdleLayout {
    context: Option<Context>,
    due: Option<Instant>,
    granted: Option<Context>,
    in_frame: bool,
    interval: Duration,
    scroll: Option<f32>,
    backwards: bool,
    track_direction: bool,
}

impl Default for IdleLayout {
    fn default() -> Self {
        Self {
            context: None,
            due: None,
            granted: None,
            in_frame: false,
            interval: INTERVAL,
            scroll: None,
            backwards: false,
            track_direction: false,
        }
    }
}

impl IdleLayout {
    pub(crate) fn ready(&self) -> bool {
        self.granted.is_some()
    }

    /// 输入优先；已经请求但还没绘制的空闲帧同样失去许可。
    pub(crate) fn interrupt(&mut self, now: Instant) {
        self.suspend(now);
        self.track_direction = true;
    }

    fn suspend(&mut self, now: Instant) {
        self.due = Some(now + QUIET);
        self.granted = None;
    }

    fn observe(&mut self, context: Context, scroll: f32, moving: bool, now: Instant) {
        if self.context != Some(context) {
            self.context = Some(context);
            self.suspend(now);
            self.scroll = Some(scroll);
            self.backwards = false;
            self.track_direction = false;
            return;
        }
        // 只把用户事件和滚动动画引起的位移用于方向；闲时高度校正不改变阅读方向。
        if (self.track_direction || moving)
            && let Some(before) = self.scroll
            && (scroll - before).abs() >= 1.0
        {
            self.backwards = scroll < before;
        }
        self.scroll = Some(scroll);
        self.track_direction = false;
    }

    fn poll(&mut self, now: Instant) -> (bool, Option<Instant>) {
        let Some(context) = self.context else {
            return (false, None);
        };
        if self.granted.is_some() || self.in_frame {
            return (false, None);
        }
        let due = *self.due.get_or_insert(now + QUIET);
        if now < due {
            return (false, Some(due));
        }
        self.granted = Some(context);
        self.due = None;
        (true, None)
    }

    fn take(&mut self, context: Context, now: Instant) -> Option<(Duration, bool)> {
        let granted = self.granted.take()?;
        if granted != context {
            self.suspend(now);
            return None;
        }
        self.in_frame = true;
        Some((BUDGET, self.backwards))
    }

    /// 按包含准备、绘制和提交的整帧壁钟耗时退避，冷却取整帧耗时的十二倍。
    /// 正常工作约占唤醒周期的 1/13；这不是 CPU 百分比或单帧耗时的硬上限。
    /// 间隔限制在 100 毫秒至两秒，慢帧立即降频，恢复时逐次缩短间隔。
    pub(crate) fn finish_frame(&mut self, now: Instant, elapsed: Duration) {
        let used = std::mem::take(&mut self.in_frame);
        let granted = self.granted.take().is_some();
        if !used && !granted {
            return;
        }
        if used {
            let desired = elapsed.saturating_mul(12).clamp(INTERVAL, MAX_INTERVAL);
            self.interval = if desired > self.interval {
                desired
            } else {
                // 恢复速度渐进，单次便宜的帧不会立刻回到高频。
                (self.interval + desired) / 2
            };
        }
        self.due = Some(now + self.interval);
    }
}

impl App {
    pub(crate) fn pause_markdown_idle(&mut self) {
        self.preview.markdown.idle.interrupt(Instant::now());
    }

    fn markdown_idle_moving(&self) -> bool {
        self.scroll.glide.is_some()
            || !self.scroll.pane_glides.is_empty()
            || self.scroll.fling.is_some()
            || self.scroll.middle.is_some()
    }

    fn markdown_idle_available(&self) -> bool {
        self.config.markdown_stop_offscreen_layout == Some(true)
            && self.window.focused
            && !self.unseen()
            && !self.settings.open
            && !self.markdown_image_viewer_open()
            && self.overlays.context_menu.is_none()
            && !self.panes.drawing_background
            && matches!(self.pointer.drag, Drag::None)
            && self.ime.preedit.is_empty()
            && !self.markdown_idle_moving()
            && super::shown_area(self).is_some()
    }

    fn markdown_idle_context(&self, laid: &Laid) -> Option<Context> {
        let md = &self.preview.markdown;
        let doc = self.editor.active()?;
        (md.doc == Some(doc.id)
            && md.checked == Some(doc.revision)
            && laid.source == md.parse_serial)
            .then_some(Context {
                document: doc.id,
                source: laid.source,
                key: laid.key,
            })
    }

    /// 返回下一次低频唤醒时刻；许可到期仅请求一次绘制，不设置排版续帧标记。
    pub(crate) fn markdown_idle_tick(&mut self, now: Instant) -> Option<Instant> {
        let context = self.preview.markdown.layout.as_ref().and_then(|laid| {
            laid.has_idle_work()
                .then(|| self.markdown_idle_context(laid))
                .flatten()
        });
        let moving = self.markdown_idle_moving();
        let scroll = self.preview.markdown.scroll();
        if let Some(context) = context {
            self.preview
                .markdown
                .idle
                .observe(context, scroll, moving, now);
        }
        if context.is_none() || !self.markdown_idle_available() {
            self.preview.markdown.idle.suspend(now);
            return None;
        }
        let (redraw, next) = self.preview.markdown.idle.poll(now);
        if redraw {
            self.request_redraw();
        }
        next
    }

    /// 绘制时再次校验许可的文档和排版条件；定时到期后的输入、重排或切标签不能沿用旧许可。
    pub(crate) fn take_markdown_idle(&mut self, laid: &Laid) -> Option<(Duration, bool)> {
        if !self.preview.markdown.idle.ready() {
            return None;
        }
        let now = Instant::now();
        if !self.markdown_idle_available() || !laid.has_idle_work() {
            self.preview.markdown.idle.suspend(now);
            return None;
        }
        let Some(context) = self.markdown_idle_context(laid) else {
            self.preview.markdown.idle.suspend(now);
            return None;
        };
        self.preview.markdown.idle.take(context, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            document: DocumentId(1),
            source: 1,
            key: Key {
                width: 400.0,
                base: 16.0,
                text: cpui_render::Color::hex(0),
                background: cpui_render::Color::hex(0xffffff),
                images: 0,
                numbers: true,
                tall: 500.0,
                bleed: (0.0, 0.0),
                headings: false,
            },
        }
    }

    #[test]
    fn one_idle_permit_waits_for_quiet_and_cannot_be_reused() {
        let now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 0.0, false, now);
        assert_eq!(idle.poll(now), (false, Some(now + QUIET)));
        assert_eq!(idle.poll(now + QUIET), (true, None));
        assert_eq!(idle.poll(now + QUIET), (false, None));
        let taken = idle.take(context, now + QUIET).unwrap();
        assert_eq!(taken.0, BUDGET);
        assert!(idle.take(context, now + QUIET).is_none());
        idle.finish_frame(now + QUIET, Duration::from_millis(2));
        assert_eq!(
            idle.poll(now + QUIET),
            (false, Some(now + QUIET + INTERVAL))
        );
    }

    #[test]
    fn input_revokes_a_queued_permit_and_geometry_changes_do_not_change_direction() {
        let now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 1000.0, false, now);
        idle.poll(now + QUIET);
        idle.interrupt(now + QUIET);
        assert!(idle.take(context, now + QUIET).is_none());
        idle.observe(context, 500.0, false, now + QUIET);
        assert!(idle.backwards);
        idle.observe(context, 1500.0, false, now + QUIET);
        assert!(idle.backwards, "纯高度校正不覆盖用户的阅读方向");
        assert_eq!(idle.poll(now + QUIET), (false, Some(now + QUIET * 2)));
    }

    #[test]
    fn a_stale_context_cannot_consume_a_permit_and_slow_frames_back_off() {
        let now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 0.0, false, now);
        idle.poll(now + QUIET);
        let other = Context {
            source: 2,
            ..context
        };
        assert!(idle.take(other, now + QUIET).is_none());
        idle.observe(other, 0.0, false, now + QUIET);
        idle.poll(now + QUIET * 2);
        idle.take(other, now + QUIET * 2).unwrap();
        idle.finish_frame(now + QUIET * 2, Duration::from_millis(30));
        assert_eq!(idle.interval, Duration::from_millis(360));
        assert_eq!(
            idle.poll(now + QUIET * 2),
            (false, Some(now + QUIET * 2 + Duration::from_millis(360)))
        );
    }

    #[test]
    fn expensive_frames_back_off_immediately_and_cheap_frames_recover_gradually() {
        let mut now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 0.0, false, now);
        for (elapsed, expected) in [
            (Duration::from_millis(250), Duration::from_secs(2)),
            (Duration::from_millis(2), Duration::from_millis(1050)),
            (Duration::from_millis(2), Duration::from_millis(575)),
            (Duration::from_millis(100), Duration::from_millis(1200)),
        ] {
            now = idle.poll(now).1.unwrap();
            assert_eq!(idle.poll(now), (true, None));
            assert_eq!(idle.take(context, now).unwrap().0, BUDGET);
            idle.finish_frame(now, elapsed);
            assert_eq!(idle.interval, expected);
            assert_eq!(idle.poll(now), (false, Some(now + expected)));
        }
        // 交互冷却从最新事件起算，不受空闲调度先前的下一次唤醒时间影响。
        idle.interrupt(now);
        assert_eq!(idle.poll(now), (false, Some(now + QUIET)));
        assert!(!idle.ready());
    }
}
