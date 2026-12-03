//! 按住中键的纵向自动滚动：输入只改变速度，现有显示链接逐帧推进位置。

use super::*;
use winc_editor::{PreviewMode, panes::PaneId};

pub(in crate::app) mod cursor;

/// 起点附近的静止范围（逻辑像素），过滤按下时的轻微抖动。
const DEAD_ZONE: f64 = 10.0;
/// 主线程停顿后最多推进 50 ms，避免恢复时跳过大段内容。
const MAX_STEP: Duration = Duration::from_millis(50);

/// 一次中键按住会话；目标始终绑定按下时的窗格、文档和显示方式。
pub(in crate::app) struct Session {
    target: ScrollTarget,
    pane: PaneId,
    document: DocumentId,
    mode: PreviewMode,
    origin_y: f32,
    /// 当前纵向速度，逻辑像素/秒，向下为正。
    pub(in crate::app) velocity: f64,
    /// 最近一次推进的时刻；死区和边界处清空，恢复时重新计时。
    pub(in crate::app) at: Option<Instant>,
    /// 预览 f32 坐标尚未表示出来的位移，避免很长文档低速滚动时停滞。
    remainder: f64,
}

/// 连续的速度曲线：近处精细移动，远处加速；100% 灵敏度时最多每秒 2400 逻辑像素。
fn speed(distance: f32) -> f64 {
    if !distance.is_finite() {
        return 0.0;
    }
    let d = (f64::from(distance).abs() - DEAD_ZONE).max(0.0);
    (d * 4.0 + d * d * 0.04)
        .min(2400.0)
        .copysign(f64::from(distance))
}

impl App {
    /// 中键自动滚动默认开启，与滚轮过渡和界面动画开关相互独立。
    pub(in crate::app) fn middle_button_autoscroll(&self) -> bool {
        self.config.middle_button_autoscroll != Some(false)
    }

    /// 中键滚动速度的百分比；旧配置和恢复默认均沿用原来的 100% 速度。
    pub(in crate::app) fn middle_scroll_sensitivity(&self) -> u32 {
        let range = Config::MIDDLE_BUTTON_SCROLL_SENSITIVITY_RANGE;
        self.config
            .middle_button_scroll_sensitivity
            .unwrap_or(Config::MIDDLE_BUTTON_SCROLL_SENSITIVITY)
            .clamp(*range.start() as u32, *range.end() as u32)
    }

    /// 在正文按下中键；返回是否消费该按下，短文档也不退回列选择。
    pub(in crate::app) fn start_middle_scroll(&mut self) -> bool {
        if !self.middle_button_autoscroll() || self.pointer.drag != Drag::None {
            return false;
        }
        let Some(target) = self.middle_scroll_target() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let session = Session {
            target,
            pane: self.editor.panes.focused,
            document: doc.id,
            mode: doc.preview_mode(),
            origin_y: self.pointer.mouse.1,
            velocity: 0.0,
            at: None,
            remainder: 0.0,
        };
        if self
            .middle_scroll_position(target)
            .is_none_or(|(_, max)| max <= 0.0)
        {
            return true;
        }
        self.settle_glides();
        self.scroll.wheel.input_at = None;
        self.pointer.close_pressed = None;
        self.pointer.last_click = None;
        self.pointer.link = None;
        self.preview.markdown.code_hover = None;
        self.preview.markdown.image_hover = None;
        self.set_hover(Hover::None);
        self.scroll.middle = Some(session);
        self.update_middle_scroll_cursor();
        // 只清除一次此前的悬停反馈；死区内没有持续帧。
        self.request_redraw();
        true
    }

    /// 当前目标位置和上限；正文滚动不经过补全、浮动目录或表格横向滚动分发。
    fn middle_scroll_position(&self, target: ScrollTarget) -> Option<(f64, f64)> {
        match target {
            ScrollTarget::Editor(id) => self
                .editor
                .active()
                .filter(|d| d.id == id)
                .map(|doc| (doc.scroll_line, self.max_scroll_line())),
            ScrollTarget::Markdown => Some((
                f64::from(self.preview.markdown.scroll()),
                f64::from(self.preview.markdown.max_scroll()),
            )),
            _ => None,
        }
    }

    /// 会话身份及覆盖层校验；不根据鼠标当前所在的部件重新选目标。
    fn middle_scroll_valid(&self, session: &Session) -> bool {
        self.middle_button_autoscroll()
            && !self.unseen()
            && !self.modal_open()
            && !self.settings.open
            && self.overlays.form_dialog.is_none()
            && !self.overlays.picker.open
            && self.preview.markdown.diagram.is_none()
            && self.pointer.drag == Drag::None
            && self.editor.panes.focused == session.pane
            && self
                .editor
                .active()
                .is_some_and(|doc| doc.id == session.document && doc.preview_mode() == session.mode)
            && match session.target {
                ScrollTarget::Editor(_) => self.active_shows_text(),
                ScrollTarget::Markdown => {
                    self.preview.markdown.doc == Some(session.document)
                        && self.preview.markdown.area.h > 0.0
                }
                _ => false,
            }
    }

    /// 中键的方向仍有可滚动内容时才需要下一帧。
    pub(in crate::app) fn middle_scroll_running(&self) -> bool {
        self.scroll.middle.as_ref().is_some_and(|s| {
            self.middle_scroll_valid(s)
                && self
                    .middle_scroll_position(s.target)
                    .is_some_and(|(y, max)| {
                        (s.velocity < 0.0 && y > 0.0) || (s.velocity > 0.0 && y < max)
                    })
        })
    }

    /// 鼠标移动只更新速度和系统指针；已有帧时不再请求绘制。
    pub(in crate::app) fn move_middle_scroll(&mut self) -> bool {
        let Some(session) = &self.scroll.middle else {
            return false;
        };
        if !self.middle_scroll_valid(session) {
            self.stop_middle_scroll();
            return false;
        }
        let velocity = speed(self.pointer.mouse.1 - session.origin_y)
            * f64::from(self.middle_scroll_sensitivity())
            / 100.0;
        let session = self.scroll.middle.as_mut().unwrap();
        if session.velocity.signum() != velocity.signum() {
            session.remainder = 0.0;
        }
        session.velocity = velocity;
        let running = self.middle_scroll_running();
        let session = self.scroll.middle.as_mut().unwrap();
        if running && session.at.is_none() {
            session.at = Some(Instant::now());
            self.request_redraw();
            self.pace_wheel_frame();
        } else if !running {
            let was_running = session.at.take().is_some();
            session.remainder = 0.0;
            if was_running {
                self.schedule_frame(Instant::now());
            }
        }
        self.update_middle_scroll_cursor();
        true
    }

    /// 绘制前按实际经过时间推进；缓存补排和异步图片改变高度后也按最新位置继续。
    pub(in crate::app) fn advance_middle_scroll(&mut self, now: Instant) {
        let Some(session) = &self.scroll.middle else {
            return;
        };
        if !self.middle_scroll_valid(session) {
            self.stop_middle_scroll();
            return;
        }
        #[cfg(windows)]
        if self
            .window
            .handle
            .as_ref()
            .is_some_and(|w| !crate::windows::middle_mouse_held(w))
        {
            self.stop_middle_scroll();
            return;
        }
        if !self.middle_scroll_running() {
            let session = self.scroll.middle.as_mut().unwrap();
            session.at = None;
            session.remainder = 0.0;
            return;
        }
        let session = self.scroll.middle.as_mut().unwrap();
        let dt = session.at.replace(now).map_or(Duration::ZERO, |at| {
            now.saturating_duration_since(at).min(MAX_STEP)
        });
        let (target, travel) = (session.target, session.velocity * dt.as_secs_f64());
        let Some((before, max)) = self.middle_scroll_position(target) else {
            self.stop_middle_scroll();
            return;
        };
        match target {
            ScrollTarget::Editor(id) => {
                let row = (before + travel / f64::from(self.fonts.line_height)).clamp(0.0, max);
                if row != before {
                    if let Some(doc) = self.editor.active_mut().filter(|doc| doc.id == id) {
                        set_scroll_line(doc, row);
                    }
                    self.clamp_scroll();
                    self.request_redraw();
                }
            }
            ScrollTarget::Markdown => {
                let session = self.scroll.middle.as_mut().unwrap();
                let wanted = (before + travel + session.remainder).clamp(0.0, max);
                let y = wanted as f32;
                session.remainder = if wanted == 0.0 || wanted == max {
                    0.0
                } else {
                    wanted - f64::from(y)
                };
                if f64::from(y) != before {
                    self.scroll_markdown_to(y);
                }
            }
            _ => {}
        }
        if !self.middle_scroll_running() {
            let session = self.scroll.middle.as_mut().unwrap();
            session.at = None;
            session.remainder = 0.0;
        }
    }

    /// 切换系统指针只在方向改变时发生，不引起正文重绘。
    pub(in crate::app) fn update_middle_scroll_cursor(&mut self) -> bool {
        let Some(session) = &self.scroll.middle else {
            return false;
        };
        let direction = if session.velocity < 0.0 {
            -1
        } else if session.velocity > 0.0 {
            1
        } else {
            0
        };
        if self.scroll.middle_cursor != Some(direction) {
            self.scroll.middle_cursor = Some(direction);
            if let Some(window) = &self.window.handle {
                window.set_cursor(self.scroll.middle_cursors.get(direction));
            }
        }
        true
    }

    /// 结束中键会话并恢复悬停及系统指针；没有会话时为常数时间空操作。
    pub(in crate::app) fn stop_middle_scroll(&mut self) -> bool {
        if self.scroll.middle.take().is_none() {
            return false;
        }
        self.refresh_pointer_hover();
        self.update_cursor_icon();
        if !self.unseen() {
            self.schedule_frame(Instant::now());
        }
        true
    }
}
