//! 滚动动画曲线与三次贝塞尔求值内核。
//!
//! 算法参考 Chromium 的 `ui/gfx/geometry/cubic_bezier.cc` 与
//! `cc/animation/scroll_offset_animation_curve.cc`，采用纯值类型实现，无堆分配与虚表派发：
//!
//! - `Impulse`（Windows Scrolling Personality）：强初速与平滑缓停的脉冲贝塞尔曲线，
//!   时长按 `clamp(1.5 ms/px * |delta|, 200ms, 500ms)` 计算，连续滚动时保持一阶速度连续，
//!   反向时初速归零避免回弹。
//! - `EaseInOut`（标准平滑滚动）：滚轮按反比例时长（`100~200ms`）、键盘按定长（`150ms`）、
//!   跳转按平方根时长（上限 `700ms`，控制点 `(0.4, 0.0, 0.0, 1.0)`），连续重定目标时保持速度连续
//!   并以速度界约束避免短距离过冲。

use std::time::Duration;

#[cfg(test)]
mod tests;

/// 样条查找表采样点数（对应 Chromium `CUBIC_BEZIER_SPLINE_SAMPLES`）。
const SPLINE_SAMPLES: usize = 11;
/// 牛顿迭代上限（对应 Chromium `kMaxNewtonIterations`）。
const MAX_NEWTON_ITERATIONS: usize = 4;
/// 贝塞尔求解收敛容差（对应 Chromium `kBezierEpsilon = 1e-7`）。
const BEZIER_EPSILON: f64 = 1e-7;
/// `EaseInOut` 斜率夹紧上限，防止极短时间或极小距离导致控制点发散。
const MAX_SLOPE: f64 = 1000.0;

/// 位置与时长的最小有效阈值（像素 / 秒，对应 Chromium `kEpsilon`）。
const EPSILON: f64 = 0.01;
/// 曲线进入后段后提前收敛的剩余位移阈值（逻辑像素），消除不可感知的长尾空转重绘。
const EARLY_SETTLE_PX: f64 = 0.25;
/// 启用提前收敛的最小段进度比例，确保短距离动画仍完整展现前中段缓动。
const EARLY_SETTLE_PROGRESS: f64 = 0.75;

// /// `Impulse` 脉冲曲线默认控制点参数。
// const IMPULSE_X1: f64 = 0.25;
// const IMPULSE_X2: f64 = 0.0;
// const IMPULSE_Y2: f64 = 1.0;
//
// /// `Impulse` 时长参数：每像素 1.5 毫秒，夹紧到 200~500 毫秒。
// const IMPULSE_MIN_MS: f64 = 200.0;
// const IMPULSE_MAX_MS: f64 = 500.0;
// const IMPULSE_MS_PER_PX: f64 = 1.5;

/// `EaseInOut` 时长基准参数（以 60 FPS 的帧数记，最终除以 `DURATION_DIVISOR` 转为秒）。
const DURATION_DIVISOR: f64 = 60.0;
/// 键盘/定长滚动时长：`9 / 60 = 150ms`。
const CONSTANT_DURATION_FRAMES: f64 = 9.0;
/// 跳转式滚动时长上限：`0.7s`。
const DELTA_BASED_MAX_FRAMES: f64 = 0.7 * DURATION_DIVISOR;
/// 滚轮反比例时长区间：`120px` 对应 `200ms`，`480px` 对应 `100ms`。
const INVERSE_RAMP_START_PX: f64 = 120.0;
const INVERSE_RAMP_END_PX: f64 = 480.0;
const INVERSE_MIN_FRAMES: f64 = 6.0;
const INVERSE_MAX_FRAMES: f64 = 12.0;
const INVERSE_SLOPE: f64 =
    (INVERSE_MIN_FRAMES - INVERSE_MAX_FRAMES) / (INVERSE_RAMP_END_PX - INVERSE_RAMP_START_PX);
const INVERSE_OFFSET: f64 = INVERSE_MAX_FRAMES - INVERSE_RAMP_START_PX * INVERSE_SLOPE;

/// 把溢出为无穷大的浮点数夹紧到有限范围，对应 Chromium `CubicBezier::ToFinite`。
const fn to_finite(value: f64) -> f64 {
    if value == f64::INFINITY {
        f64::MAX
    } else if value == f64::NEG_INFINITY {
        f64::MIN
    } else {
        value
    }
}

/// 栈上内联的三次贝塞尔求值器，控制点为 `(0, 0)`、`(p1x, p1y)`、`(p2x, p2y)`、`(1, 1)`。
#[derive(Debug, Clone, Copy)]
pub(crate) struct CubicBezier {
    ax: f64,
    bx: f64,
    cx: f64,
    ay: f64,
    by: f64,
    cy: f64,
    start_gradient: f64,
    end_gradient: f64,
    spline_samples: [f64; SPLINE_SAMPLES],
}

impl CubicBezier {
    // /// 静止起动的 `Impulse` 脉冲曲线（编译期预计算）。
    // pub(crate) const IMPULSE: Self = Self::new(IMPULSE_X1, 0.0, IMPULSE_X2, IMPULSE_Y2);
    /// 标准 `EaseInOut` 曲线（编译期预计算）。
    pub(crate) const EASE_IN_OUT: Self = Self::new(0.42, 0.0, 0.58, 1.0);
    /// 跳转式平滑滚动曲线（Chromium 桌面端默认编程式曲线，编译期预计算）。
    pub(crate) const PROGRAMMATIC: Self = Self::new(0.4, 0.0, 0.0, 1.0);

    /// 构造控制点为 `(p1x, p1y)` 与 `(p2x, p2y)` 的三次贝塞尔曲线。
    pub(crate) const fn new(p1x: f64, p1y: f64, p2x: f64, p2y: f64) -> Self {
        let cx = 3.0 * p1x;
        let bx = 3.0 * (p2x - p1x) - cx;
        let ax = 1.0 - cx - bx;

        let cy = to_finite(3.0 * p1y);
        let by = to_finite(3.0 * (p2y - p1y) - cy);
        let ay = to_finite(1.0 - cy - by);

        let start_gradient = if p1x > 0.0 {
            p1y / p1x
        } else if p1y == 0.0 && p2x > 0.0 {
            p2y / p2x
        } else if p1y == 0.0 && p2y == 0.0 {
            1.0
        } else {
            0.0
        };

        let end_gradient = if p2x < 1.0 {
            (p2y - 1.0) / (p2x - 1.0)
        } else if p2y == 1.0 && p1x < 1.0 {
            (p1y - 1.0) / (p1x - 1.0)
        } else if p2y == 1.0 && p1y == 1.0 {
            1.0
        } else {
            0.0
        };

        let mut spline_samples = [0.0; SPLINE_SAMPLES];
        let delta_t = 1.0 / (SPLINE_SAMPLES - 1) as f64;
        let mut i = 0;
        while i < SPLINE_SAMPLES {
            let t = i as f64 * delta_t;
            spline_samples[i] = ((ax * t + bx) * t + cx) * t;
            i += 1;
        }

        Self {
            ax,
            bx,
            cx,
            ay,
            by,
            cy,
            start_gradient,
            end_gradient,
            spline_samples,
        }
    }

    // /// 构造初斜率为 `slope`（非负）的 `Impulse` 脉冲曲线。
    // pub(crate) fn impulse_with_slope(slope: f64) -> Self {
    //     let slope = if slope.is_finite() && slope > 0.0 {
    //         slope.min(MAX_SLOPE)
    //     } else {
    //         return Self::IMPULSE;
    //     };
    //     let mut x1 = IMPULSE_X1;
    //     let mut y1 = 1.0;
    //     if x1 * slope < 1.0 {
    //         y1 = x1 * slope;
    //     } else {
    //         x1 = y1 / slope;
    //     }
    //     Self::new(x1, y1, IMPULSE_X2, IMPULSE_Y2)
    // }

    /// 构造初斜率为 `slope` 的 `EaseInOut` 曲线。
    pub(crate) fn ease_in_out_with_slope(behavior: DurationBehavior, slope: f64) -> Self {
        let slope = if slope.is_finite() {
            slope.clamp(-MAX_SLOPE, MAX_SLOPE)
        } else {
            0.0
        };
        let (x1, x2, y2) = match behavior {
            DurationBehavior::DeltaBased => (0.4, 0.0, 1.0),
            DurationBehavior::Constant | DurationBehavior::InverseDelta => (0.42, 0.58, 1.0),
        };
        Self::new(x1, x1 * slope, x2, y2)
    }

    #[inline]
    fn sample_x(&self, t: f64) -> f64 {
        ((self.ax * t + self.bx) * t + self.cx) * t
    }

    #[inline]
    fn sample_y(&self, t: f64) -> f64 {
        to_finite(((self.ay * t + self.by) * t + self.cy) * t)
    }

    #[inline]
    fn sample_derivative_x(&self, t: f64) -> f64 {
        (3.0 * self.ax * t + 2.0 * self.bx) * t + self.cx
    }

    #[inline]
    fn sample_derivative_y(&self, t: f64) -> f64 {
        to_finite(to_finite(to_finite(3.0 * self.ay) * t + to_finite(2.0 * self.by)) * t + self.cy)
    }

    /// 在 `[0, 1]` 内反求满足 `x(t) = x` 的参数 `t`。
    fn solve_curve_x(&self, x: f64, epsilon: f64) -> f64 {
        let mut t0 = 0.0;
        let mut t1 = 1.0;
        let mut t2 = x;

        let delta_t = 1.0 / (SPLINE_SAMPLES - 1) as f64;
        for i in 1..SPLINE_SAMPLES {
            if x <= self.spline_samples[i] {
                t1 = delta_t * i as f64;
                t0 = t1 - delta_t;
                let span = self.spline_samples[i] - self.spline_samples[i - 1];
                t2 = if span > 0.0 {
                    t0 + (t1 - t0) * (x - self.spline_samples[i - 1]) / span
                } else {
                    t0
                };
                break;
            }
        }

        let newton_epsilon = BEZIER_EPSILON.min(epsilon);
        let mut err = 0.0;
        for _ in 0..MAX_NEWTON_ITERATIONS {
            err = self.sample_x(t2) - x;
            if err.abs() < newton_epsilon {
                return t2;
            }
            let d2 = self.sample_derivative_x(t2);
            if d2.abs() < BEZIER_EPSILON {
                break;
            }
            t2 -= err / d2;
        }
        if err.abs() < epsilon {
            return t2;
        }

        // 牛顿法未收敛时回退二分法，限制迭代次数以防浮点下溢死循环。
        t2 = t2.clamp(t0, t1);
        for _ in 0..64 {
            if t0 >= t1 {
                break;
            }
            let cur = self.sample_x(t2);
            if (cur - x).abs() < epsilon {
                return t2;
            }
            if x > cur {
                t0 = t2;
            } else {
                t1 = t2;
            }
            t2 = (t0 + t1) * 0.5;
        }
        t2
    }

    /// 求归一化时间 `x` 对应的曲线输出 `y(x)`。
    pub(crate) fn solve(&self, x: f64) -> f64 {
        if x <= 0.0 {
            return to_finite(self.start_gradient * x);
        }
        if x >= 1.0 {
            return to_finite(1.0 + self.end_gradient * (x - 1.0));
        }
        self.sample_y(self.solve_curve_x(x, BEZIER_EPSILON))
    }

    /// 求归一化时间 `x` 处的曲线切线斜率 `dy/dx`。
    pub(crate) fn slope(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        let t = self.solve_curve_x(x, BEZIER_EPSILON);
        let dx = self.sample_derivative_x(t);
        let dy = self.sample_derivative_y(t);
        if dx == 0.0 && dy == 0.0 {
            return 0.0;
        }
        if dx == 0.0 {
            return if dy.is_sign_positive() {
                MAX_SLOPE
            } else {
                -MAX_SLOPE
            };
        }
        to_finite(dy / dx)
    }
}

/// `EaseInOut` 曲线的时长计算模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DurationBehavior {
    /// 与位移平方根成正比（上限 `700ms`），用于查找、大纲、跳到行等跳转式滚动。
    DeltaBased,
    /// 固定时长（`150ms`），用于定长键盘步进。
    Constant,
    /// 与位移反比例（`120~480px` 对应 `200~100ms`），用于鼠标滚轮。
    InverseDelta,
}

/// 滚动曲线的风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CurveStyle {
    // /// Windows Scrolling Personality 的 `Impulse` 脉冲贝塞尔曲线。
    // Impulse,
    /// Chromium 标准的 `EaseInOut` 缓入缓出曲线。
    EaseInOut(DurationBehavior),
}

impl CurveStyle {
    // pub(crate) const fn wheel(wsp: bool) -> Self {
    //     if wsp {
    //         Self::Impulse
    //     } else {
    //         Self::EaseInOut(DurationBehavior::InverseDelta)
    //     }
    // }
    /// 鼠标滚轮使用的曲线风格。
    pub(crate) const fn wheel() -> Self {
        Self::EaseInOut(DurationBehavior::InverseDelta)
    }

    // pub(crate) const fn keyboard(wsp: bool) -> Self {
    //     if wsp {
    //         Self::Impulse
    //     } else {
    //         Self::EaseInOut(DurationBehavior::Constant)
    //     }
    // }
    /// 键盘翻页与跟随光标滚屏使用的曲线风格。
    pub(crate) const fn keyboard() -> Self {
        Self::EaseInOut(DurationBehavior::Constant)
    }

    // pub(crate) const fn jump(wsp: bool) -> Self {
    //     if wsp {
    //         Self::Impulse
    //     } else {
    //         Self::EaseInOut(DurationBehavior::DeltaBased)
    //     }
    // }
    /// 文档跳转（查找、居中、跳到行、大纲等）使用的曲线风格。
    pub(crate) const fn jump() -> Self {
        Self::EaseInOut(DurationBehavior::DeltaBased)
    }

    const fn default_bezier(self) -> CubicBezier {
        match self {
            // Self::Impulse => CubicBezier::IMPULSE,
            Self::EaseInOut(DurationBehavior::DeltaBased) => CubicBezier::PROGRAMMATIC,
            Self::EaseInOut(DurationBehavior::Constant | DurationBehavior::InverseDelta) => {
                CubicBezier::EASE_IN_OUT
            }
        }
    }
}

/// 二维滚动动画曲线，支持 `f64` 坐标与速度连续重定目标。
///
/// `px_per_unit` 把曲线自身的坐标单位换算为逻辑像素（像素坐标为 `1.0`，显示行坐标为行高），
/// 使时长公式与收敛阈值在不同视图间保持一致。
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollCurve {
    initial: (f64, f64),
    target: (f64, f64),
    total_duration: Duration,
    last_retarget: Duration,
    bezier: CubicBezier,
    style: CurveStyle,
    px_per_unit: f64,
}

impl ScrollCurve {
    /// 创建从 `initial` 滚向 `target` 的曲线；`px_per_unit` 为每单位对应的逻辑像素数。
    pub(crate) fn new(
        initial: (f64, f64),
        target: (f64, f64),
        style: CurveStyle,
        px_per_unit: f64,
        delayed_by: Duration,
    ) -> Self {
        let px_per_unit = if px_per_unit.is_finite() && px_per_unit > 0.0 {
            px_per_unit
        } else {
            1.0
        };
        let delta = (target.0 - initial.0, target.1 - initial.1);
        let duration = segment_duration(style, max_dim(delta) * px_per_unit, delayed_by);
        Self {
            initial,
            target,
            total_duration: duration,
            last_retarget: Duration::ZERO,
            bezier: style.default_bezier(),
            style,
            px_per_unit,
        }
    }

    /// 创建一维标量曲线（纵轴），用于编辑区显示行或单轴窗格跳转。
    pub(crate) fn scalar(initial: f64, target: f64, style: CurveStyle, px_per_unit: f64) -> Self {
        Self::new(
            (0.0, initial),
            (0.0, target),
            style,
            px_per_unit,
            Duration::ZERO,
        )
    }

    /// 曲线的风格。
    pub(crate) fn style(&self) -> CurveStyle {
        self.style
    }

    /// 曲线的当前段起点位置。
    pub(crate) fn initial(&self) -> (f64, f64) {
        self.initial
    }

    /// 曲线当前的目标位置。
    pub(crate) fn target(&self) -> (f64, f64) {
        self.target
    }

    /// 曲线的总时长（从初始起点计）。
    #[cfg(test)]
    pub(crate) fn duration(&self) -> Duration {
        self.total_duration
    }

    /// 在动画相对时刻 `t` 求取当前位置；超过总时长或满足尾段收敛阈值时返回目标位置。
    pub(crate) fn value(&self, t: Duration) -> (f64, f64) {
        let seg = self.total_duration.saturating_sub(self.last_retarget);
        if seg.is_zero() || t >= self.total_duration {
            return self.target;
        }
        if t <= self.last_retarget {
            return self.initial;
        }
        let ratio = (t - self.last_retarget).as_secs_f64() / seg.as_secs_f64();
        let progress = self.bezier.solve(ratio);
        let pos = (
            self.initial.0 + (self.target.0 - self.initial.0) * progress,
            self.initial.1 + (self.target.1 - self.initial.1) * progress,
        );
        if ratio >= EARLY_SETTLE_PROGRESS && self.near_target(pos) {
            return self.target;
        }
        pos
    }

    /// 一维标量曲线在时刻 `t` 的当前值。
    pub(crate) fn scalar_value(&self, t: Duration) -> f64 {
        self.value(t).1
    }

    /// 返回时刻 `t` 时曲线是否已经收敛完成（含尾段亚像素提前收敛）。
    pub(crate) fn is_done(&self, t: Duration) -> bool {
        let seg = self.total_duration.saturating_sub(self.last_retarget);
        if seg.is_zero() || t >= self.total_duration {
            return true;
        }
        if t <= self.last_retarget {
            return false;
        }
        let ratio = (t - self.last_retarget).as_secs_f64() / seg.as_secs_f64();
        if ratio < EARLY_SETTLE_PROGRESS {
            return false;
        }
        let progress = self.bezier.solve(ratio);
        let pos = (
            self.initial.0 + (self.target.0 - self.initial.0) * progress,
            self.initial.1 + (self.target.1 - self.initial.1) * progress,
        );
        self.near_target(pos)
    }

    /// 平移整条曲线而不改变其形状与速度（用于上方内容增删或折叠时的滚动锚点补偿）。
    pub(crate) fn apply_adjustment(&mut self, delta: (f64, f64)) {
        self.initial = (self.initial.0 + delta.0, self.initial.1 + delta.1);
        self.target = (self.target.0 + delta.0, self.target.1 + delta.1);
    }

    /// 在动画相对时刻 `t` 将曲线重定目标到 `new_target`，保持速度连续。
    pub(crate) fn update_target(&mut self, t: Duration, new_target: (f64, f64)) {
        let delayed_by = self.last_retarget.saturating_sub(t);
        let t = t.max(self.last_retarget);

        // if matches!(self.style, CurveStyle::EaseInOut(_)) {
        let diff = (new_target.0 - self.target.0, new_target.1 - self.target.1);
        if max_dim(diff).abs() * self.px_per_unit < EPSILON {
            self.target = new_target;
            return;
        }
        // }

        let current = self.value(t);
        let new_delta = (new_target.0 - current.0, new_target.1 - current.1);
        let new_delta_max = max_dim(new_delta);
        let new_delta_px = new_delta_max.abs() * self.px_per_unit;

        if new_delta_px < EPSILON {
            self.initial = current;
            self.target = new_target;
            self.last_retarget = t;
            self.total_duration = t;
            return;
        }

        let old_duration = self.total_duration.saturating_sub(self.last_retarget);
        if old_duration.is_zero() {
            let new_dur = segment_duration(self.style, new_delta_px, delayed_by);
            self.initial = current;
            self.target = new_target;
            self.bezier = self.style.default_bezier();
            self.last_retarget = t;
            self.total_duration = t + new_dur;
            return;
        }

        let velocity = self.calculate_velocity(t);
        let CurveStyle::EaseInOut(behavior) = self.style;
        // let new_duration = match self.style {
        //     CurveStyle::Impulse => impulse_segment_duration(new_delta_px, delayed_by),
        //     CurveStyle::EaseInOut(behavior) => {
        //         let base = ease_in_out_segment_duration(new_delta_px, behavior, delayed_by);
        //         let bound =
        //             velocity_based_duration_bound(velocity, new_delta_max, self.px_per_unit);
        //         base.min(bound)
        //     }
        // };
        let base = ease_in_out_segment_duration(new_delta_px, behavior, delayed_by);
        let bound = velocity_based_duration_bound(velocity, new_delta_max, self.px_per_unit);
        let new_duration = base.min(bound);

        if new_duration.as_secs_f64() < EPSILON {
            self.initial = current;
            self.target = new_target;
            self.last_retarget = t;
            self.total_duration = t;
            return;
        }

        // let mut new_slope = velocity * (new_duration.as_secs_f64() / new_delta_max);
        // self.bezier = match self.style {
        //     CurveStyle::Impulse => {
        //         let eps_unit = EPSILON / self.px_per_unit;
        //         if is_opposite_direction(current, self.target, new_target, eps_unit)
        //             || new_slope < 0.0
        //         {
        //             new_slope = 0.0;
        //         }
        //         CubicBezier::impulse_with_slope(new_slope)
        //     }
        //     CurveStyle::EaseInOut(behavior) => {
        //         CubicBezier::ease_in_out_with_slope(behavior, new_slope)
        //     }
        // };
        let new_slope = velocity * (new_duration.as_secs_f64() / new_delta_max);
        self.bezier = CubicBezier::ease_in_out_with_slope(behavior, new_slope);

        self.initial = current;
        self.target = new_target;
        self.last_retarget = t;
        self.total_duration = t + new_duration;
    }

    /// 供测试覆盖本段总时长，验证固定时间切片下的曲线输出。
    #[cfg(test)]
    pub(crate) fn override_segment_duration(&mut self, duration: Duration) {
        self.total_duration = self.last_retarget + duration;
    }

    /// 返回最近一次重定目标的相对时刻，供测试同步冻结时钟。
    #[cfg(test)]
    pub(crate) fn last_retarget(&self) -> Duration {
        self.last_retarget
    }

    fn near_target(&self, pos: (f64, f64)) -> bool {
        let rem = (self.target.0 - pos.0, self.target.1 - pos.1);
        max_dim(rem).abs() * self.px_per_unit < EARLY_SETTLE_PX
    }

    /// 计算时刻 `t` 主轴的瞬时速度（单位/秒）。
    fn calculate_velocity(&self, t: Duration) -> f64 {
        let seg = self.total_duration.saturating_sub(self.last_retarget);
        if seg.is_zero() || t >= self.total_duration {
            return 0.0;
        }
        let ratio = (t.saturating_sub(self.last_retarget)).as_secs_f64() / seg.as_secs_f64();
        let slope = self.bezier.slope(ratio);
        let delta = (
            self.target.0 - self.initial.0,
            self.target.1 - self.initial.1,
        );
        slope * (max_dim(delta) / seg.as_secs_f64())
    }
}

/// 返回二维向量中绝对值更大的那个分量（带符号）。
fn max_dim(delta: (f64, f64)) -> f64 {
    if delta.0.abs() > delta.1.abs() {
        delta.0
    } else {
        delta.1
    }
}

// /// 判断 `new_target` 相对 `old_target` 是否在主运动轴上反向（对应 Chromium `IsNewTargetInOppositeDirection`）。
// fn is_opposite_direction(
//     current: (f64, f64),
//     old_target: (f64, f64),
//     new_target: (f64, f64),
//     epsilon: f64,
// ) -> bool {
//     let old_delta = (old_target.0 - current.0, old_target.1 - current.1);
//     let new_delta = (new_target.0 - current.0, new_target.1 - current.1);
//     if (old_delta.0 - new_delta.0).abs() < epsilon {
//         (old_delta.1 >= 0.0) != (new_delta.1 >= 0.0)
//     } else if (old_delta.1 - new_delta.1).abs() < epsilon {
//         (old_delta.0 >= 0.0) != (new_delta.0 >= 0.0)
//     } else {
//         false
//     }
// }

/// 速度界时长上限：高初速配合短剩余距离时缩短时长，避免橡皮筋过冲。
fn velocity_based_duration_bound(velocity: f64, new_delta: f64, px_per_unit: f64) -> Duration {
    if new_delta.abs() * px_per_unit < EPSILON {
        return Duration::ZERO;
    }
    if velocity.abs() * px_per_unit < EPSILON {
        return Duration::MAX;
    }
    let bound = (new_delta / velocity) * 2.5;
    if !bound.is_finite() || bound < 0.0 {
        Duration::MAX
    } else {
        Duration::from_secs_f64(bound)
    }
}

fn segment_duration(style: CurveStyle, delta_px: f64, delayed_by: Duration) -> Duration {
    // match style {
    //     CurveStyle::Impulse => impulse_segment_duration(delta_px, delayed_by),
    //     CurveStyle::EaseInOut(behavior) => {
    //         ease_in_out_segment_duration(delta_px, behavior, delayed_by)
    //     }
    // }
    let CurveStyle::EaseInOut(behavior) = style;
    ease_in_out_segment_duration(delta_px, behavior, delayed_by)
}

// /// `Impulse` 时长公式：`clamp(1.5 ms/px * |delta_px|, 200ms, 500ms) - delayed_by`。
// fn impulse_segment_duration(delta_px: f64, delayed_by: Duration) -> Duration {
//     let ms = (IMPULSE_MS_PER_PX * delta_px.abs()).clamp(IMPULSE_MIN_MS, IMPULSE_MAX_MS);
//     Duration::from_nanos((ms * 1_000_000.0).round() as u64).saturating_sub(delayed_by)
// }

/// `EaseInOut` 时长公式（对应 Chromium `EaseInOutSegmentDuration`）。
fn ease_in_out_segment_duration(
    delta_px: f64,
    behavior: DurationBehavior,
    delayed_by: Duration,
) -> Duration {
    let frames = match behavior {
        DurationBehavior::Constant => CONSTANT_DURATION_FRAMES,
        DurationBehavior::DeltaBased => delta_px.abs().sqrt().min(DELTA_BASED_MAX_FRAMES),
        DurationBehavior::InverseDelta => (INVERSE_OFFSET + delta_px.abs() * INVERSE_SLOPE)
            .clamp(INVERSE_MIN_FRAMES, INVERSE_MAX_FRAMES),
    };
    let nanos = (frames / DURATION_DIVISOR * 1_000_000_000.0).round();
    Duration::from_nanos(nanos.max(0.0) as u64).saturating_sub(delayed_by)
}
