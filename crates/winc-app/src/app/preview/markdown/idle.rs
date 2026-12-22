//! 离屏预排的双档许可：交互时低速推进，空闲时恢复正常预算。

use std::time::{Duration, Instant};

use winc_editor::DocumentId;

use crate::app::{App, Drag, ScrollTarget};

use super::laid::{Key, LAYOUT_BUDGET, Laid};

const QUIET: Duration = Duration::from_secs(1);
const INTERACTIVE_INTERVAL: Duration = Duration::from_millis(100);
const IDLE_INTERVAL: Duration = Duration::from_millis(32);
const MAX_INTERVAL: Duration = Duration::from_secs(2);

/// 同时约束排版工作片与批后索引、缩略图更新涉及的块数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) budget: Duration,
    pub(crate) limit: usize,
}

pub(crate) const INTERACTIVE: Batch = Batch {
    budget: Duration::from_micros(500),
    limit: 8,
};
pub(crate) const IDLE: Batch = Batch {
    budget: LAYOUT_BUDGET,
    limit: 64,
};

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
    granted: Option<(Context, Batch)>,
    in_frame: Option<Batch>,
    interval: Duration,
    scroll: Option<f32>,
    backwards: bool,
    track_direction: bool,
    interactive_until: Option<Instant>,
}

impl Default for IdleLayout {
    fn default() -> Self {
        Self {
            context: None,
            due: None,
            granted: None,
            in_frame: None,
            interval: IDLE_INTERVAL,
            scroll: None,
            backwards: false,
            track_direction: false,
            interactive_until: None,
        }
    }
}

impl IdleLayout {
    pub(crate) fn ready(&self) -> bool {
        self.granted.is_some()
    }

    /// 新交互撤销空闲许可。连续事件只延长低速状态，不推迟唤醒或撤销低速许可。
    pub(crate) fn interrupt(&mut self, now: Instant) {
        if !self.interactive(now) {
            self.granted = None;
            self.due = Some(now + INTERACTIVE_INTERVAL);
        }
        self.interactive_until = Some(now + QUIET);
        self.track_direction = true;
    }

    fn suspend(&mut self, now: Instant) {
        self.granted = None;
        // 打字会短暂失去解析结果，也会反复更换排版版本。只保留到期时间，不沿用旧许可。
        if !self.interactive(now) {
            self.due = Some(now + QUIET);
        }
    }

    fn interactive(&self, now: Instant) -> bool {
        self.interactive_until.is_some_and(|until| now < until)
    }

    fn observe(&mut self, context: Context, scroll: f32, moving: bool, now: Instant) {
        if moving {
            self.interrupt(now);
        }
        if self.context != Some(context) {
            self.context = Some(context);
            self.suspend(now);
            self.scroll = Some(scroll);
            self.backwards = false;
            self.track_direction = false;
            return;
        }
        // 只把用户事件和滚动动画引起的位移用于方向；闲时高度校正不改变阅读方向。
        if self.track_direction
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
        if self.granted.is_some() || self.in_frame.is_some() {
            return (false, None);
        }
        let due = *self.due.get_or_insert(now + QUIET);
        if now < due {
            return (false, Some(due));
        }
        let batch = if self.interactive(now) {
            INTERACTIVE
        } else {
            IDLE
        };
        self.granted = Some((context, batch));
        (true, None)
    }

    fn take(&mut self, context: Context, now: Instant) -> Option<(Batch, bool)> {
        let (granted, batch) = self.granted.take()?;
        if granted != context {
            self.suspend(now);
            return None;
        }
        self.in_frame = Some(batch);
        Some((batch, self.backwards))
    }

    /// 两档都按准备、绘制和提交的整帧耗时退避。交互期间至少间隔 100 毫秒。
    pub(crate) fn finish_frame(&mut self, now: Instant, elapsed: Duration) {
        let Some(batch) = self.in_frame.take() else {
            // 到期帧让给了前台排版或未能绘制，稍后重试，不能持续请求重绘。
            if self.granted.take().is_some() {
                self.due = Some(now + IDLE_INTERVAL);
            }
            return;
        };
        let desired = elapsed
            .saturating_mul(12)
            .clamp(IDLE_INTERVAL, MAX_INTERVAL);
        // 慢帧立即降频，恢复时逐次缩短间隔。
        self.interval = if desired > self.interval {
            desired
        } else {
            (self.interval + desired) / 2
        };
        let interval = if batch == INTERACTIVE {
            self.interval.max(INTERACTIVE_INTERVAL)
        } else {
            self.interval
        };
        self.due = Some(now + interval);
    }
}

impl App {
    pub(crate) fn note_markdown_interaction(&mut self) {
        if self.config.markdown_stop_offscreen_layout == Some(true) {
            self.preview.markdown.idle.interrupt(Instant::now());
        }
    }

    fn markdown_idle_moving(&self) -> bool {
        self.scroll.glide.is_some()
            || self.scroll.wheel.glide.is_some()
            || !self.scroll.pane_glides.is_empty()
            || self.scroll.fling.is_some()
            || self.middle_scroll_running()
            || self.scroll_input_live()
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
            && self.ime.field_preedit.is_empty()
            // 跳转动画绘制时临时换入插值位置。此时校正高度会使 end_scroll_frame 丢弃目标。
            && !self.scroll.pane_glides.iter().any(|glide| glide.target == ScrollTarget::Markdown)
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

    /// 返回下一次唤醒时刻。预排复用滚动帧，不设置排版续帧标记。
    pub(crate) fn markdown_idle_tick(&mut self, now: Instant) -> Option<Instant> {
        let Some(laid) = self
            .preview
            .markdown
            .layout
            .as_ref()
            .filter(|laid| laid.has_idle_work())
        else {
            self.preview.markdown.idle.suspend(now);
            return None;
        };
        let Some(context) = self.markdown_idle_context(laid) else {
            self.preview.markdown.idle.suspend(now);
            return None;
        };
        let moving = self.markdown_idle_moving();
        let scroll = self.preview.markdown.scroll();
        self.preview
            .markdown
            .idle
            .observe(context, scroll, moving, now);
        if !self.markdown_idle_available() {
            self.preview.markdown.idle.suspend(now);
            return None;
        }
        // 只剩代码或公式时，等到空闲再唤醒，避免交互中反复绘制空批次。
        if !laid.has_interactive_work()
            && let Some(until) = self.preview.markdown.idle.interactive_until
            && now < until
        {
            return Some(
                self.preview
                    .markdown
                    .idle
                    .due
                    .map_or(until, |due| due.max(until)),
            );
        }
        let (redraw, next) = self.preview.markdown.idle.poll(now);
        if redraw && !self.frame.dirty {
            if !moving {
                self.request_redraw();
            } else if self.frame.next_frame.is_none() {
                self.retry_frame(now);
            }
        }
        next
    }

    /// 绘制时再次校验文档和排版条件，重排或切标签不能沿用旧许可。
    pub(crate) fn take_markdown_idle(&mut self, laid: &Laid) -> Option<(Batch, bool)> {
        let (_, batch) = self.preview.markdown.idle.granted?;
        let now = Instant::now();
        // 许可到期与绘制之间也可能开始滚动，此时不能再消费空闲批次。
        if batch == IDLE && self.markdown_idle_moving() {
            self.preview.markdown.idle.interrupt(now);
            return None;
        }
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
                code_wrap: true,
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
        assert_eq!(taken.0, IDLE);
        assert!(idle.take(context, now + QUIET).is_none());
        idle.finish_frame(now + QUIET, Duration::from_millis(2));
        assert_eq!(
            idle.poll(now + QUIET),
            (false, Some(now + QUIET + IDLE_INTERVAL))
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
        assert_eq!(
            idle.poll(now + QUIET),
            (false, Some(now + QUIET + INTERACTIVE_INTERVAL))
        );
        let due = now + QUIET + INTERACTIVE_INTERVAL;
        assert_eq!(idle.poll(due), (true, None));
        assert_eq!(idle.take(context, due), Some((INTERACTIVE, true)));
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
            (Duration::from_millis(2), Duration::from_millis(1016)),
            (Duration::from_millis(2), Duration::from_millis(524)),
            (Duration::from_millis(100), Duration::from_millis(1200)),
        ] {
            now = idle.poll(now).1.unwrap();
            assert_eq!(idle.poll(now), (true, None));
            assert_eq!(idle.take(context, now).unwrap().0, IDLE);
            idle.finish_frame(now, elapsed);
            assert_eq!(idle.interval, expected);
            assert_eq!(idle.poll(now), (false, Some(now + expected)));
        }
        // 首次交互从当前事件起算，使用较小的工作片。
        idle.interrupt(now);
        assert_eq!(idle.poll(now), (false, Some(now + INTERACTIVE_INTERVAL)));
        assert!(!idle.ready());
    }

    #[test]
    fn continuous_input_keeps_the_deadline_and_the_queued_small_batch() {
        let now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 0.0, false, now);
        idle.interrupt(now);
        let due = now + INTERACTIVE_INTERVAL;
        for offset in [10, 30, 70, 99] {
            let at = now + Duration::from_millis(offset);
            idle.interrupt(at);
            assert_eq!(idle.poll(at), (false, Some(due)));
        }
        assert_eq!(idle.poll(due), (true, None));
        idle.interrupt(due);
        assert_eq!(idle.poll(due), (false, None));
        assert_eq!(idle.take(context, due), Some((INTERACTIVE, false)));
        idle.finish_frame(due, Duration::from_millis(8));
        let next = due + INTERACTIVE_INTERVAL;
        let input = due + Duration::from_millis(10);
        idle.interrupt(input);
        assert_eq!(idle.poll(input), (false, Some(next)));
        assert_eq!(idle.poll(next), (true, None));
        assert_eq!(idle.take(context, next).unwrap().0, INTERACTIVE);
        idle.finish_frame(next, Duration::from_millis(30));
        idle.interrupt(next + INTERACTIVE_INTERVAL);
        assert_eq!(
            idle.poll(next + INTERACTIVE_INTERVAL),
            (false, Some(next + Duration::from_millis(360)))
        );
    }

    #[test]
    fn reparsing_keeps_the_deadline_but_requires_a_fresh_permit() {
        let now = Instant::now();
        let old = context();
        let new = Context { source: 2, ..old };
        let mut idle = IdleLayout::default();
        idle.interrupt(now);
        idle.observe(old, 0.0, false, now);
        let due = now + INTERACTIVE_INTERVAL;
        idle.suspend(now + INTERACTIVE_INTERVAL / 2);
        assert_eq!(idle.poll(due), (true, None));
        idle.observe(new, 0.0, false, due);
        assert!(idle.take(new, due).is_none());
        assert_eq!(idle.poll(due), (true, None));
        idle.finish_frame(due, Duration::from_millis(5));
        assert!(!idle.ready());
        let retry = due + IDLE_INTERVAL;
        assert_eq!(idle.poll(due), (false, Some(retry)));
        assert_eq!(idle.poll(retry), (true, None));
        assert_eq!(idle.take(new, retry).unwrap().0, INTERACTIVE);
    }

    #[test]
    fn long_glide_stays_interactive_until_one_quiet_second_after_motion() {
        let mut now = Instant::now();
        let context = context();
        let mut idle = IdleLayout::default();
        idle.observe(context, 0.0, true, now);
        for step in 1..=20 {
            now += INTERACTIVE_INTERVAL;
            idle.observe(context, step as f32, true, now);
            assert_eq!(idle.poll(now), (true, None));
            assert_eq!(idle.take(context, now).unwrap().0, INTERACTIVE);
            idle.finish_frame(now, Duration::from_millis(1));
        }
        idle.observe(context, 20.0, false, now);
        let before = now + QUIET - INTERACTIVE_INTERVAL;
        assert_eq!(idle.poll(before), (true, None));
        assert_eq!(idle.take(context, before).unwrap().0, INTERACTIVE);
        idle.finish_frame(before, Duration::from_millis(1));
        assert_eq!(idle.poll(now + QUIET), (true, None));
        assert_eq!(idle.take(context, now + QUIET).unwrap().0, IDLE);
    }
}
