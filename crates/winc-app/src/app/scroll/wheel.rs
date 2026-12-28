//! 滚轮与触控板的滚动：换算滚动量（支持 Windows Scrolling Personality 视口百分比步进与
//! 按住 `Alt` 加速）、按手势锁定方向、基于 `ScrollCurve` 的速度连续鼠标滚轮过渡，以及按屏幕刷新
//! 安排绘制。
//!
//! 按住主修饰键时的缩放与调整字号在 `input/mouse.rs` 中处理，其余的滚轮事件交给
//! [`App::on_wheel`] 或带手势信息的 [`App::scroll_by_wheel`]。

use super::*;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::app::scroll::curve::{CurveStyle, ScrollCurve};

/// 其他系统上鼠标滚轮在传统模式下滚动一格的距离（逻辑像素）。
///
/// 依据 Wayland 的 `axis_value120`：一格记为 120，每单位合 1 逻辑像素。
#[cfg(not(any(windows, target_os = "macos")))]
const WHEEL_NOTCH: f32 = 120.0;

// #[cfg(not(windows))]
/// 非 Windows 系统上鼠标滚轮一格对应的默认行数，横向滚动时为字符数。
///
/// macOS 与 Linux 无统一的每格行数系统设置，取 Windows 的默认设置 3。
#[cfg(target_os = "macos")]
const WHEEL_LINES: u32 = 3;

// /// Windows Scrolling Personality 百分比滚动中每行（或每字符）对应的视口比例（5%）。
// ///
// /// 对应 Chromium `ui::kScrollPercentPerLineOrChar`：默认每格 3 行即滚动视口高度的 15%。
// pub(in crate::app) const WSP_SCROLL_PERCENT_PER_LINE: f32 = 0.05;
//
// /// Windows Scrolling Personality 在系统设为「一次滚动一屏」时每格滚动的视口比例（87.5%）。
// ///
// /// 对应 Chromium `cc::kMinFractionToStepWhenPaging`，保留 12.5% 视口上下文便于续读。
// pub(in crate::app) const WSP_PAGE_SCROLL_FRACTION: f32 = 0.875;

/// 按住 `Alt`（`⌥`）转动鼠标滚轮时每格滚动距离的倍数。
///
/// 取自调参：每格 3 行时加倍为 15 行，仍少于一屏的行数，连续转动时经过的内容不会整屏跳过。
const FAST_WHEEL: f32 = 5.0;

/// 两次触控板滚动事件的间隔超过该值时视为新的手势（毫秒）。
///
/// 取自调参：用于没有手势阶段信息的事件，远长于手势进行中相邻事件的间隔。
pub(in crate::app) const WHEEL_GESTURE_GAP: Duration = Duration::from_millis(150);

/// 最近一次触控板或触摸滚动之后保持逐帧绘制的时长（毫秒）。
///
/// 长于 60 Hz 屏幕的一帧（16.7 毫秒）：事件按刷新的节奏送达时，手势进行中显示链接不在两次事件
/// 之间暂停；手势结束后在 120 Hz 屏幕上至多多绘制 3 帧。
const SCROLL_INPUT_HOLD: Duration = Duration::from_millis(20);

/// 触控板手势锁定的滚动方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    /// 只横向滚动。
    Horizontal,
    /// 只竖直滚动。
    Vertical,
}

impl Axis {
    /// 返回位移 (`dx`, `dy`) 的主方向；两者相等时取竖直方向。
    fn of(dx: f32, dy: f32) -> Axis {
        if dy.abs() >= dx.abs() {
            Axis::Vertical
        } else {
            Axis::Horizontal
        }
    }

    /// 只保留位移 (`dx`, `dy`) 中本方向的分量。
    fn keep(self, dx: f32, dy: f32) -> (f32, f32) {
        match self {
            Axis::Vertical => (0.0, dy),
            Axis::Horizontal => (dx, 0.0),
        }
    }
}

/// 鼠标滚轮的过渡状态：一次或连续多格滚动通过速度连续的 `ScrollCurve` 分多帧完成。
///
/// 开始时记下滚动的区域，各帧都滚动该区域；鼠标移到其他区域后不改变。
#[derive(Debug, Clone)]
pub struct WheelGlide {
    /// 起点为 `(0, 0)`、终点为总目标位移（逻辑像素）的滚动动画曲线。
    curve: ScrollCurve,
    /// 截至上一帧已提交到滚动目标的累计位移（横，纵）（逻辑像素），用于消除浮点漂移。
    committed: (f64, f64),
    /// 动画起始时刻。
    started: Instant,
    /// 滚动的区域。
    pub(crate) target: ScrollTarget,
    /// 开始时鼠标的位置（逻辑像素），见 [`App::scroll_target_by`]。
    pub(crate) origin: (f32, f32),
    /// 是否按住 `Shift`：竖直滚动按横向处理。
    pub(crate) shift: bool,
    /// 开始时的前台窗格：在其他窗格上滚动时临时换到前台的那个。
    pub(crate) pane: winc_editor::panes::PaneId,
    /// 开始时的文档；换了标签之后余量不再作用于新文档。
    document: Option<DocumentId>,
    #[cfg(test)]
    test_now: Option<Instant>,
}

impl WheelGlide {
    /// 固定采样时刻以验证滚动行为，不依赖墙钟等待。
    #[cfg(test)]
    pub(in crate::app) fn freeze(&mut self, duration: Duration, elapsed: Duration) {
        let now = Instant::now();
        self.curve.override_segment_duration(duration);
        self.started = now - self.curve.last_retarget() - elapsed;
        self.test_now = Some(now);
    }

    /// 返回当前曲线的总时长，供测试验证不同曲线模式的动态时长。
    #[cfg(test)]
    pub(in crate::app) fn duration(&self) -> Duration {
        self.curve.duration()
    }

    /// 返回尚未提交给目标的剩余位移（横，纵）（逻辑像素）。
    fn rest(&self) -> (f32, f32) {
        let target = self.curve.target();
        (
            (target.0 - self.committed.0) as f32,
            (target.1 - self.committed.1) as f32,
        )
    }

    /// 同方向的新滚动到达时，将新距离合并到当前曲线的目标并保持一阶速度连续。
    ///
    /// 方向相反或当前曲线已无余量时返回 `false`，由调用方按新方向开启一段过渡，
    /// 避免反向滚动时先消耗旧方向余量。
    fn extend(&mut self, delta: (f32, f32), now: Instant) -> bool {
        let left = self.rest();
        if left.0 * delta.0 + left.1 * delta.1 <= 0.0 {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.started);
        let old_target = self.curve.target();
        let new_target = (
            old_target.0 + f64::from(delta.0),
            old_target.1 + f64::from(delta.1),
        );
        self.curve.update_target(elapsed, new_target);
        true
    }

    /// 在时刻 `now` 计算本帧增量位移，返回该增量以及过渡是否已经结束。
    fn take_step(&mut self, now: Instant) -> ((f32, f32), bool) {
        let elapsed = now.saturating_duration_since(self.started);
        let done = self.curve.is_done(elapsed);
        let next = if done {
            self.curve.target()
        } else {
            self.curve.value(elapsed)
        };
        let delta = (
            (next.0 - self.committed.0) as f32,
            (next.1 - self.committed.1) as f32,
        );
        self.committed = next;
        (delta, done)
    }
}

/// 滚轮与触控板滚动的状态。
#[derive(Default)]
pub struct Wheel {
    /// 鼠标滚轮或触控板滚动的过渡状态，没有进行中的过渡时为 `None`。
    pub(crate) glide: Option<WheelGlide>,
    /// 调整字号时累计的滚动量（档），满一档调整一次。
    pub(in crate::app) zoom: f32,
    /// 双指捏合调整字号时累计的缩放量（相对变化），满一档调整一次。
    pub(in crate::app) pinch: f32,
    /// 当前的触控板手势是否用于调整字号。
    pub(in crate::app) zooming: bool,
    /// 上一次触控板滚动事件的时刻，用于区分两次手势。
    pub(in crate::app) pixel_at: Option<Instant>,
    /// 当前触控板手势锁定的方向；手势尚未产生位移时为 `None`。
    pub(crate) axis: Option<Axis>,
    /// 当前触控板手势是否开始于可以滚动的语言提示卡片上；只有这样的手势滚动卡片。
    pub(in crate::app) on_tip: bool,
    /// 最近一次触控板或触摸滚动的时刻，见 [`SCROLL_INPUT_HOLD`]。
    pub(in crate::app) input_at: Option<Instant>,
    /// 编辑区横向滚动中尚未体现在滚动位置上的距离（逻辑像素）。
    pub(in crate::app) carry_x: f64,
}

const FRACTIONAL_LINE_IS_TOUCHPAD: bool = !cfg!(target_os = "macos");

impl Wheel {
    /// 判断 `delta` 在时刻 `now` 是否来自连续高精度滚动（触控板或无级滚轮）。
    ///
    /// `PixelDelta` 始终是连续滚动；Windows / Linux 上精密触控板经 `LineDelta` 上报小数增量，
    /// 同一手势（[`WHEEL_GESTURE_GAP`] 内）偶发的整格增量也归入该手势。macOS 上传统鼠标滚轮
    /// 也会因系统加速上报小数 `LineDelta`，触控板始终使用 `PixelDelta`，因此不按触控板处理。
    fn is_continuous(&self, delta: MouseScrollDelta, now: Instant, fractional_line: bool) -> bool {
        match delta {
            MouseScrollDelta::PixelDelta(_) => true,
            MouseScrollDelta::LineDelta(x, y) if fractional_line => {
                x.fract() != 0.0
                    || y.fract() != 0.0
                    || self
                        .pixel_at
                        .is_some_and(|at| now.saturating_duration_since(at) <= WHEEL_GESTURE_GAP)
            }
            MouseScrollDelta::LineDelta(..) => false,
        }
    }

    /// 记录一次滚轮事件的手势状态，返回 `(是否连续触控板滚动, 是否开始了新手势)`。
    fn note_gesture(
        &mut self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        now: Instant,
        fractional_line: bool,
    ) -> (bool, bool) {
        if !self.is_continuous(delta, now, fractional_line) {
            return (false, false);
        }
        let last = self.pixel_at.replace(now);
        let fresh = phase == TouchPhase::Started
            || last.is_none_or(|at| now.saturating_duration_since(at) > WHEEL_GESTURE_GAP);
        if fresh {
            self.axis = None;
        }
        (true, fresh)
    }
}

impl App {
    /// 记录一次滚轮事件 `delta` 的手势阶段 `phase`，返回 `(是否连续触控板滚动, 是否开始了新手势)`。
    ///
    /// 触控板的事件带 `TouchPhase::Started`，或与上一事件的间隔超过 [`WHEEL_GESTURE_GAP`] 时为新
    /// 手势，此时解除方向的锁定。传统整格鼠标滚轮的事件返回 `(false, false)`。
    pub(in crate::app) fn note_wheel_gesture(
        &mut self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    ) -> (bool, bool) {
        self.scroll
            .wheel
            .note_gesture(delta, phase, Instant::now(), FRACTIONAL_LINE_IS_TOUCHPAD)
    }

    /// 处理滚轮事件 `delta`：滚动鼠标所在区域对应的内容，每个事件只按位移较大的方向滚动。
    ///
    /// 用于没有手势信息的来源（触摸滚动）；窗口的滚轮事件经 [`Self::scroll_by_wheel`] 处理。
    pub(in crate::app) fn on_wheel(&mut self, delta: MouseScrollDelta) {
        if self.markdown_image_viewer_wheel(delta) {
            return;
        }
        let (x, y) = self.pointer.mouse;
        if !self.covered_by_overlay(x, y)
            && let Some(index) = self.lsp_tip_at(x, y)
        {
            if self.hits.lsp_tips[index].max_scroll() > 0.0 {
                self.lsp_tip_wheel(index, delta, false);
            }
            return;
        }
        self.dismiss_hover_card();
        if let Some(pane) = self.background_pane_at(x, y) {
            self.with_pane(pane, |app| app.scroll_by_wheel(delta, false));
            self.request_redraw();
            self.pace_wheel_frame();
        } else if let Some(group) = self.terminal_group_at(x, y) {
            self.with_terminal_group(group, |app| {
                if let Some(at) = app.terminal_pane_at(x, y) {
                    app.with_terminal_pane(at, |app| app.scroll_by_wheel(delta, false));
                } else {
                    app.scroll_by_wheel(delta, false);
                }
            });
            self.request_redraw();
            self.pace_wheel_frame();
        } else {
            self.scroll_by_wheel(delta, false);
        }
    }

    /// 处理滚轮事件 `delta`：滚动鼠标所在区域对应的内容。
    ///
    /// `gesture` 为 `true` 时触控板的滚动在整个手势中只沿手势开始时的主方向（见
    /// [`Self::note_wheel_gesture`]）；鼠标滚轮按每个事件的主方向。鼠标滚轮的整格滚动分多帧完成
    /// （[`WheelGlide`]），触控板的滚动量立即生效。
    pub(in crate::app) fn wheel_distance(
        &self,
        delta: MouseScrollDelta,
        continuous: bool,
    ) -> (f32, f32) {
        let (x, y) = self.pointer.mouse;
        let target = self.scroll_target_at(x, y);
        match delta {
            MouseScrollDelta::LineDelta(dx, dy) => {
                let (sx, sy) = self.wheel_step_for(target, continuous);
                let speed = if continuous { 1. } else { self.wheel_speed() };
                (dx * sx * speed, dy * sy * speed)
            }
            MouseScrollDelta::PixelDelta(p) => {
                let scale = self.frame.renderer.as_ref().map_or(1., |r| r.scale());
                (p.x as f32 / scale, p.y as f32 / scale)
            }
        }
    }
    pub(in crate::app) fn scroll_by_wheel(&mut self, delta: MouseScrollDelta, gesture: bool) {
        self.dismiss_hint();
        self.dismiss_lsp_hover();
        let scale = self
            .frame
            .renderer
            .as_ref()
            .map_or(1.0, |renderer| renderer.scale());
        let now = Instant::now();
        let line = matches!(delta, MouseScrollDelta::LineDelta(..));
        let continuous = self
            .scroll
            .wheel
            .is_continuous(delta, now, FRACTIONAL_LINE_IS_TOUCHPAD);
        let origin = self.pointer.mouse;
        let target = self.scroll_target_at(origin.0, origin.1);
        // Windows 精确触控板也可能发出 `LineDelta`，单次查询设备来源并复用于步进、倍率与动画判定。
        #[cfg(windows)]
        let from_touchpad = continuous
            || (line
                && gesture
                && self.window.handle.is_some()
                && crate::windows::wheel_from_touchpad());
        #[cfg(not(windows))]
        let from_touchpad = continuous;
        let continuous = from_touchpad;
        if gesture && let ScrollTarget::Page(doc) = target {
            self.page_interaction(Some(doc));
        }

        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                let (step_x, step_y) = self.wheel_step_for(target, from_touchpad);
                let speed = if continuous { 1.0 } else { self.wheel_speed() };
                (x * step_x * speed, y * step_y * speed)
            }
            MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
        };
        // 触控板直接接管显示位置；旧鼠标滚轮余量不能在后续帧把它拉回。
        if !line || continuous {
            self.scroll.wheel.glide = None;
        }
        if !dx.is_finite() || !dy.is_finite() || (dx, dy) == (0.0, 0.0) {
            return;
        }
        // 鼠标位于全屏查看的图上时，滚动用于平移或缩放图，不再传给被遮住的预览。
        if self.diagram_view_wheel(dx, dy) {
            self.scroll.wheel.glide = None;
            self.pace_wheel_frame();
            return;
        }
        if continuous {
            self.scroll.wheel.input_at = Some(now);
        }
        // 触控板竖直滚动时常伴有少量横向位移；只按位移较大的方向滚动，避免长行在竖直滚动时
        // 左右抖动。同一手势中的方向保持不变，斜向滑动不在两个方向之间交替。
        let axis = match self.scroll.wheel.axis {
            Some(axis) if gesture && continuous => axis,
            _ => Axis::of(dx, dy),
        };
        if gesture && continuous && (dx, dy) != (0.0, 0.0) {
            self.scroll.wheel.axis = Some(axis);
        }
        let (dx, dy) = axis.keep(dx, dy);

        let factor = if line && !continuous {
            self.wheel_distance_factor(target)
        } else {
            1.0
        };
        let (dx, dy) = (dx * factor, dy * factor);
        // 滚轮和触控板由用户直接控制：该区域的跳转过渡停在屏幕上显示的位置，从该位置继续。
        self.settle_glide_of(target);
        self.scroll.fling = None;
        if !continuous && self.wheel_glides(delta) && self.next_wheel_glide() {
            self.start_wheel_glide((dx, dy));
        } else {
            self.scroll.wheel.glide = None;
            let shift = self.wheel_shift(dx, line && !continuous);
            self.scroll_target_by(target, origin, shift, (dx, dy));
        }
        self.pace_wheel_frame();
    }

    /// 鼠标每格滚动距离的百分比，与平滑动画时长及中键速度相互独立。
    pub(in crate::app) fn wheel_scroll_distance(&self) -> u32 {
        let range = Config::WHEEL_SCROLL_DISTANCE_RANGE;
        self.config
            .wheel_scroll_distance
            .unwrap_or(Config::WHEEL_SCROLL_DISTANCE)
            .clamp(*range.start() as u32, *range.end() as u32)
    }

    /// 正文滚轮的距离倍率；默认直接返回，浮层列表沿用自己的距离。
    pub(in crate::app) fn wheel_distance_factor(&self, target: ScrollTarget) -> f32 {
        let percent = self.wheel_scroll_distance();
        if percent == Config::WHEEL_SCROLL_DISTANCE {
            return 1.0;
        }
        let (x, y) = self.pointer.mouse;
        if self
            .hits
            .suggest_card
            .is_some_and(|card| card.contains(x, y))
        {
            return 1.0;
        }
        let body = match target {
            ScrollTarget::Editor(id) => {
                self.active_shows_text()
                    && self
                        .editor
                        .active()
                        .is_some_and(|doc| doc.id == id && doc.diff.is_none())
            }
            ScrollTarget::Markdown => !self.markdown_toc_scrolls_at(x, y),
            _ => false,
        };
        if body { percent as f32 / 100.0 } else { 1.0 }
    }

    /// 是否把竖直滚动按横向处理：按住 `Shift` 转动鼠标滚轮。
    ///
    /// 只用于鼠标滚轮（`line`）。触控板本身支持横向滚动，手指离开后仍持续发出惯性滚动事件；
    /// 此时按 `⇧Tab` 等组合键，惯性滚动会被视为横向滚动，使编辑区意外右移数列。
    fn wheel_shift(&self, dx: f32, line: bool) -> bool {
        self.pointer.modifiers.shift_key() && dx == 0.0 && line
    }

    /// 鼠标滚轮按设置调整滚动距离，触控板保持原有距离。
    pub(in crate::app) fn wheel_sensitivity(&self, continuous: bool) -> f32 {
        if continuous {
            1.0
        } else {
            self.config.mouse_wheel_scroll_sensitivity.unwrap_or(1.0)
        }
    }

    /// 鼠标滚轮每格滚动距离的倍数：设置的倍数，按住 `Alt`（`⌥`）时再乘 [`FAST_WHEEL`]。
    ///
    /// 不足一格的滚动来自高精度设备，例如 Windows 的高精度触控板，事件已足够密集。
    /// 仅文档及其预览使用过渡；侧栏、菜单和终端保持直接滚动。
    fn wheel_speed(&self) -> f32 {
        let (x, y) = self.pointer.mouse;
        let speed = self.wheel_sensitivity(false);
        if self.terminal_contains(x, y) {
            let program = self.scroll_target_at(x, y) == ScrollTarget::Terminal
                && (self.terminal_reports_mouse_at(x, y)
                    || self.terminal_alternate_screen_at(x, y));
            if program { 1.0 } else { speed }
        } else if self.config.alt_wheel_acceleration == Some(true)
            && self.pointer.modifiers.alt_key()
        {
            speed * FAST_WHEEL
        } else {
            speed
        }
    }

    /// 是否对滚动量 `delta` 使用过渡：鼠标滚轮的整格滚动，以及以 `LineDelta` 上报的触控板滚动
    /// （`continuous`）。
    ///
    /// Windows 的高精度触控板上报的事件与屏幕刷新不同步，立即生效时部分帧没有位移。鼠标位于终端时
    /// 不使用过渡：终端把每格滚动转换为发给程序的按键，不可拆分。
    pub(in crate::app) fn wheel_glides(&self, delta: MouseScrollDelta) -> bool {
        let MouseScrollDelta::LineDelta(x, y) = delta else {
            return false;
        };
        let (mouse_x, mouse_y) = self.pointer.mouse;
        (x.abs() >= 1.0 || y.abs() >= 1.0) && self.scroll_target_at(mouse_x, mouse_y).is_document()
    }

    /// 鼠标滚轮滚动一格的距离（逻辑像素），依次为横向和竖直。
    ///
    /// - 终端中为 3 行：每行作为一次滚轮事件发给终端中的程序。
    /// - 文档视图在开启文档平滑滚动与 Windows Scrolling Personality 时按视口百分比定距
    ///   （每行 `5%`，按页 `87.5%`，最小 `1px`）。
    /// - 其他视图及关闭 WSP 时沿用平台传统步进：Windows 读系统设置的行数与字符数，macOS 取 3 行，
    ///   其余系统取 `WHEEL_NOTCH`。
    pub(in crate::app) fn wheel_step(&self) -> (f32, f32) {
        let (x, y) = self.pointer.mouse;
        let target = self.scroll_target_at(x, y);
        self.wheel_step_for(target, false)
    }

    /// 按目标区域 `target` 与设备来源换算鼠标滚轮一格的距离（逻辑像素）。
    fn wheel_step_for(&self, _target: ScrollTarget, _from_touchpad: bool) -> (f32, f32) {
        let (x, y) = self.pointer.mouse;
        if self.terminal_contains(x, y) {
            let lines = if self.scroll_target_at(x, y) == ScrollTarget::Terminal
                && self.terminal_reports_mouse_at(x, y)
            {
                1.0
            } else {
                3.0
            };
            return (
                self.metrics.terminal_cell * lines,
                self.fonts.terminal_line_height * lines,
            );
        }
        // if self.wsp_percent_scroll_applies(target, from_touchpad)
        //     && let Some((vw, vh)) = self.scroll_viewport_size(target)
        // {
        //     #[cfg(windows)]
        //     let (rows, chars) = crate::windows::wheel_scroll_amounts();
        //     #[cfg(not(windows))]
        //     let (rows, chars) = (Some(WHEEL_LINES), WHEEL_LINES);
        //     let pct_x = chars as f32 * WSP_SCROLL_PERCENT_PER_LINE;
        //     let pct_y = rows.map_or(WSP_PAGE_SCROLL_FRACTION, |n| {
        //         n as f32 * WSP_SCROLL_PERCENT_PER_LINE
        //     });
        //     let step_x = if pct_x > 0.0 {
        //         (pct_x * vw).max(1.0)
        //     } else {
        //         0.0
        //     };
        //     let step_y = if pct_y > 0.0 {
        //         (pct_y * vh).max(1.0)
        //     } else {
        //         0.0
        //     };
        //     return (step_x, step_y);
        // }
        self.wheel_step_legacy()
    }

    /// 传统（非 WSP 百分比）滚轮每格步长（逻辑像素）。
    fn wheel_step_legacy(&self) -> (f32, f32) {
        #[cfg(any(windows, target_os = "macos"))]
        {
            #[cfg(windows)]
            let (rows, chars) = crate::windows::wheel_scroll_amounts();
            #[cfg(target_os = "macos")]
            let (rows, chars) = (Some(WHEEL_LINES), WHEEL_LINES);
            let line = self.fonts.line_height;
            let page = (self.layout.text.h - line).max(line);
            let y = rows.map_or(page, |rows| rows as f32 * line);
            (chars as f32 * self.metrics.cell, y)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            (WHEEL_NOTCH, WHEEL_NOTCH)
        }
    }

    // /// 当前目标是否应用 Windows Scrolling Personality 的百分比滚动步进。
    // fn wsp_percent_scroll_applies(&self, target: ScrollTarget, from_touchpad: bool) -> bool {
    //     if !self.wsp_active() || from_touchpad || !target.is_document() {
    //         return false;
    //     }
    //     let (x, y) = self.pointer.mouse;
    //     if self
    //         .hits
    //         .suggest_card
    //         .is_some_and(|card| card.contains(x, y))
    //     {
    //         return false;
    //     }
    //     !(target == ScrollTarget::Markdown && self.markdown_toc_scrolls_at(x, y))
    // }
    //
    // /// 返回文档目标 `target` 的可视区域尺寸（宽，高）（逻辑像素）；尚未布局完成时返回 `None`。
    // fn scroll_viewport_size(&self, target: ScrollTarget) -> Option<(f32, f32)> {
    //     let rect = match target {
    //         ScrollTarget::Editor(_) => self.layout.text,
    //         ScrollTarget::Markdown => self.preview.markdown.area,
    //         ScrollTarget::Pdf => self.preview.pdf.area,
    //         ScrollTarget::Picture | ScrollTarget::Table => self.layout.editor,
    //         _ => return None,
    //     };
    //     (rect.w > 0.0 && rect.h > 0.0).then_some((rect.w, rect.h))
    // }

    /// 是否对鼠标滚轮使用过渡。
    ///
    /// 只有存在显示链接且开启文档平滑滚动时使用过渡，与界面动画开关独立。
    /// Windows 和 macOS 14 起按显示器的刷新率绘制；其他系统上按计时器绘制，帧与屏幕刷新不同步，
    /// 过渡只增加绘制量而不会更平滑。
    fn next_wheel_glide(&self) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        let follows_refresh = self.frame.display_link.is_some();
        #[cfg(not(any(target_os = "macos", windows)))]
        let follows_refresh = false;
        follows_refresh && self.smooth_scrolling() && self.window.handle.is_some() && !self.unseen()
    }

    /// 文档是否平滑滚动（`editor.smoothScrolling`，默认开启）。
    pub(in crate::app) fn smooth_scrolling(&self) -> bool {
        self.config.smooth_scrolling != Some(false)
    }

    // /// Windows Scrolling Personality 开关是否开启（`editor.windowsScrollingPersonality`，默认开启）。
    // pub(in crate::app) fn windows_scrolling_personality(&self) -> bool {
    //     self.config.windows_scrolling_personality != Some(false)
    // }
    //
    // /// Windows Scrolling Personality 当前是否生效：仅在开启文档平滑滚动时生效。
    // pub(in crate::app) fn wsp_active(&self) -> bool {
    //     self.smooth_scrolling() && self.windows_scrolling_personality()
    // }

    /// 将鼠标所在文档的新距离续接到速度连续的滚动曲线；切换目标时只结算原文档的余量。
    pub(in crate::app) fn start_wheel_glide(&mut self, delta: (f32, f32)) {
        if !delta.0.is_finite() || !delta.1.is_finite() || delta == (0.0, 0.0) {
            return;
        }
        let origin = self.pointer.mouse;
        let target = self.scroll_target_at(origin.0, origin.1);
        let shift = self.wheel_shift(delta.0, true);

        let now = Instant::now();
        let pane = self.editor.panes.focused;
        let document = self.editor.active().map(|doc| doc.id);
        // let style = CurveStyle::wheel(self.wsp_active());
        let style = CurveStyle::wheel();
        let mut continued = false;
        if let Some(mut glide) = self.scroll.wheel.glide.take() {
            let same_place = glide.pane == pane
                && glide.target == target
                && glide.shift == shift
                && glide.document == document;
            #[cfg(test)]
            let sample_now = glide.test_now.unwrap_or(now);
            #[cfg(not(test))]
            let sample_now = now;
            if same_place && glide.extend(delta, sample_now) {
                self.scroll.wheel.glide = Some(glide);
                continued = true;
            } else if !same_place {
                self.finish_wheel_in_pane(glide);
            }
        }
        if !continued {
            if self.wheel_at_edge(target, origin, shift, delta)
                || matches!(target, ScrollTarget::Blocked | ScrollTarget::Nothing)
            {
                return;
            }
            let curve = ScrollCurve::new(
                (0.0, 0.0),
                (f64::from(delta.0), f64::from(delta.1)),
                style,
                1.0,
                Duration::ZERO,
            );
            self.scroll.wheel.glide = Some(WheelGlide {
                curve,
                committed: (0.0, 0.0),
                started: now,
                target,
                origin,
                shift,
                pane,
                document,
                #[cfg(test)]
                test_now: None,
            });
        }
        self.request_redraw();
    }

    /// 关闭平滑滚动时将已接收的滚轮余量一次结算到目标，且不作用于后来切换的文档。
    pub(in crate::app) fn finish_wheel_glide(&mut self) {
        if let Some(glide) = self.scroll.wheel.glide.take() {
            self.finish_wheel_in_pane(glide);
        }
    }

    fn finish_wheel_in_pane(&mut self, glide: WheelGlide) {
        let finish = |app: &mut App| {
            // 设置浮层可能盖住原点；结算依据原窗格、原文档身份，不按浮层重新选择目标。
            if app.editor.panes.focused == glide.pane
                && app.editor.active().map(|doc| doc.id) == glide.document
            {
                app.scroll_target_by(glide.target, glide.origin, glide.shift, glide.rest());
            }
        };
        if glide.pane == self.editor.panes.focused {
            finish(self);
        } else if self.panes.rects.iter().any(|rect| rect.id == glide.pane) {
            self.with_pane(glide.pane, finish);
        }
    }

    /// 文档正文竖直滚动已到达边界时不再空转；浮层列表与带局部滚动的视图保留原有处理。
    fn wheel_at_edge(
        &self,
        target: ScrollTarget,
        origin: (f32, f32),
        shift: bool,
        delta: (f32, f32),
    ) -> bool {
        if shift || delta.0 != 0.0 || delta.1 == 0.0 {
            return false;
        }
        if self
            .hits
            .suggest_card
            .is_some_and(|card| card.contains(origin.0, origin.1))
        {
            return false;
        }
        match target {
            ScrollTarget::Editor(id) => self.editor.active().is_some_and(|doc| {
                doc.id == id
                    && doc.diff.is_none()
                    && ((delta.1 > 0.0 && doc.scroll_line <= 0.0)
                        || (delta.1 < 0.0 && doc.scroll_line >= self.max_scroll_line()))
            }),
            ScrollTarget::Markdown => {
                !self.markdown_toc_scrolls_at(origin.0, origin.1)
                    && self.preview.markdown.doc.is_some()
                    && {
                        let y = self.preview.markdown.scroll();
                        (delta.1 > 0.0 && y <= 0.0)
                            || (delta.1 < 0.0 && y >= self.preview.markdown.max_scroll())
                    }
            }
            ScrollTarget::Pdf => {
                let y = self.preview.pdf.scroll;
                (delta.1 > 0.0 && y <= 0.0) || (delta.1 < 0.0 && y >= self.preview.pdf.max_scroll())
            }
            _ => false,
        }
    }

    /// 应用本帧对应的滚动距离，测试中沿用当前时刻推进过渡。
    #[cfg(test)]
    pub(in crate::app) fn advance_wheel_glide(&mut self) {
        self.advance_wheel_glide_at(Instant::now());
    }

    /// 按统一的帧时刻 `now` 推进滚轮过渡，避免一帧内重复读取系统时钟。
    pub(in crate::app) fn advance_wheel_glide_at(&mut self, now: Instant) {
        let Some(pane) = self.scroll.wheel.glide.as_ref().map(|g| g.pane) else {
            return;
        };
        if pane != self.editor.panes.focused {
            // 在其他窗格上开始的：换到那个窗格里继续滚。
            let known = self.panes.rects.iter().any(|r| r.id == pane);
            if known {
                self.with_pane(pane, |app| app.step_wheel_glide(now));
            } else {
                self.scroll.wheel.glide = None;
            }
            return;
        }
        self.step_wheel_glide(now);
    }

    /// 应用本帧的一段滚动距离。
    fn step_wheel_glide(&mut self, now: Instant) {
        let Some(glide) = &mut self.scroll.wheel.glide else {
            return;
        };
        let (target, origin, shift) = (glide.target, glide.origin, glide.shift);
        let document = glide.document;
        #[cfg(test)]
        let now = glide.test_now.unwrap_or(now);
        let (delta, done) = glide.take_step(now);
        let gone = self.scroll_target_at(origin.0, origin.1) != target
            || self.editor.active().map(|doc| doc.id) != document;
        if done || gone {
            self.scroll.wheel.glide = None;
        }
        if !gone {
            if delta != (0.0, 0.0) {
                self.scroll_target_by(target, origin, shift, delta);
            }
            if self.wheel_at_edge(target, origin, shift, delta) {
                self.scroll.wheel.glide = None;
            }
        }
    }

    /// 是否在触控板或触摸滚动之后的 [`SCROLL_INPUT_HOLD`] 之内，需要继续逐帧绘制。
    pub(in crate::app) fn scroll_input_live(&self) -> bool {
        (self.scroll.wheel.input_at).is_some_and(|at| at.elapsed() < SCROLL_INPUT_HOLD)
    }

    /// 把滚轮事件引起的绘制推迟到下一次屏幕刷新，每次刷新最多绘制一帧。
    ///
    /// winit 收到重绘请求后在处理完当前事件时绘制，不等待屏幕刷新。滚轮事件与刷新不同步时，
    /// 部分刷新周期绘制两帧，部分周期没有新帧，滚动出现抖动。没有显示链接（macOS 14 以下，或
    /// Windows 上无法启动其线程）或窗口不可见时不推迟。
    pub(in crate::app) fn pace_wheel_frame(&mut self) {
        #[cfg(any(target_os = "macos", windows))]
        if self.frame.display_link.is_some() && !self.unseen() {
            self.frame.dirty = false;
            self.retry_frame(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 连续滚动时速度在新的一格到达的时刻不突变，停下后滚完全部距离。
    #[test]
    fn repeated_notches_keep_the_speed_of_the_running_glide() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut glide = WheelGlide {
            curve: ScrollCurve::new((0., 0.), (0., 60.), CurveStyle::wheel(), 1., Duration::ZERO),
            committed: (0., 0.),
            started: start,
            document: None,
            test_now: None,
            target: ScrollTarget::Popup,
            origin: (0.0, 0.0),
            shift: false,
            pane: winc_editor::panes::PaneId(0),
        };
        let mut moved = 0.0;
        let mut steps = Vec::new();
        for ms in (8..=1200).step_by(8) {
            let ((_, dy), _) = glide.take_step(at(ms));
            moved += dy;
            if (240..=720).contains(&ms) {
                steps.push(dy);
            }
            if ms % 80 == 0 && ms <= 720 {
                assert!(glide.extend((0.0, 60.0), at(ms)));
            }
        }
        assert!((moved - 600.0).abs() < 0.1, "{moved}");
        let slowest = steps.iter().copied().fold(f32::MAX, f32::min);
        let fastest = steps.iter().copied().fold(0.0, f32::max);
        assert!(fastest < slowest * 1.3, "{slowest} {fastest}");
    }

    #[test]
    fn fractional_line_deltas_are_tracked_as_continuous_touchpad_gestures() {
        let mut wheel = Wheel::default();
        let t0 = Instant::now();
        assert_eq!(
            wheel.note_gesture(
                MouseScrollDelta::LineDelta(0.0, -0.25),
                TouchPhase::Moved,
                t0,
                true,
            ),
            (true, true)
        );
        wheel.axis = Some(Axis::Vertical);
        // 手势内偶发的整格增量仍归入当前触控板手势，保留方向锁定。
        assert_eq!(
            wheel.note_gesture(
                MouseScrollDelta::LineDelta(0.0, -1.0),
                TouchPhase::Moved,
                t0 + Duration::from_millis(12),
                true,
            ),
            (true, false)
        );
        assert_eq!(wheel.axis, Some(Axis::Vertical));
        // 超过手势间隔后的整格增量按传统鼠标滚轮处理；macOS 小数 LineDelta 也不按触控板处理。
        let later = t0 + Duration::from_millis(12) + WHEEL_GESTURE_GAP + Duration::from_millis(1);
        assert_eq!(
            wheel.note_gesture(
                MouseScrollDelta::LineDelta(0.0, -1.0),
                TouchPhase::Moved,
                later,
                true,
            ),
            (false, false)
        );
        assert_eq!(
            wheel.note_gesture(
                MouseScrollDelta::LineDelta(0.0, -0.25),
                TouchPhase::Moved,
                later,
                false,
            ),
            (false, false)
        );
    }
}
