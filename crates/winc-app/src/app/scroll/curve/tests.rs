//! 滚动动画曲线与三次贝塞尔求解的单元测试。

use super::*;

#[test]
fn cubic_bezier_endpoints_and_monotonicity() {
    for bezier in [
        // CubicBezier::IMPULSE,
        CubicBezier::EASE_IN_OUT,
        CubicBezier::PROGRAMMATIC,
        // CubicBezier::impulse_with_slope(2.5),
        // CubicBezier::impulse_with_slope(8.0),
    ] {
        assert!(bezier.solve(0.0).abs() < 1e-6);
        assert!((bezier.solve(1.0) - 1.0).abs() < 1e-6);
        let mut prev = 0.0;
        for step in 1..=100 {
            let x = f64::from(step) / 100.0;
            let y = bezier.solve(x);
            assert!(y.is_finite() && y >= prev - 1e-6, "x={x} y={y} prev={prev}");
            prev = y;
        }
    }
}

#[test]
fn cubic_bezier_slope_matches_numerical_derivative() {
    assert!((CubicBezier::EASE_IN_OUT.slope(0.5) - 1.5 / 0.87).abs() < 1e-6);
    let h = 1e-4;
    for bezier in [
        // CubicBezier::IMPULSE,
        CubicBezier::EASE_IN_OUT,
        CubicBezier::PROGRAMMATIC,
        // CubicBezier::impulse_with_slope(3.0),
    ] {
        for x in [0.1, 0.25, 0.5, 0.75, 0.9] {
            let expected = (bezier.solve(x + h) - bezier.solve(x - h)) / (2.0 * h);
            let actual = bezier.slope(x);
            assert!(
                (actual - expected).abs() < 2e-3,
                "x={x}: actual={actual} expected={expected}"
            );
        }
    }
}

// #[test]
// fn impulse_duration_clamps_between_200ms_and_500ms() {
//     let short = ScrollCurve::scalar(0.0, 50.0, CurveStyle::Impulse, 1.0);
//     assert_eq!(short.duration(), Duration::from_millis(200));
//
//     let mid = ScrollCurve::scalar(0.0, 200.0, CurveStyle::Impulse, 1.0);
//     assert_eq!(mid.duration(), Duration::from_millis(300));
//
//     let long = ScrollCurve::scalar(0.0, 1000.0, CurveStyle::Impulse, 1.0);
//     assert_eq!(long.duration(), Duration::from_millis(500));
// }

#[test]
fn ease_in_out_duration_behaviors_match_chromium() {
    let wheel_slow = ScrollCurve::scalar(
        0.0,
        100.0,
        CurveStyle::EaseInOut(DurationBehavior::InverseDelta),
        1.0,
    );
    assert!((wheel_slow.duration().as_secs_f64() - 0.2).abs() < 1e-6);

    let wheel_fast = ScrollCurve::scalar(
        0.0,
        600.0,
        CurveStyle::EaseInOut(DurationBehavior::InverseDelta),
        1.0,
    );
    assert!((wheel_fast.duration().as_secs_f64() - 0.1).abs() < 1e-6);

    let keyboard = ScrollCurve::scalar(
        0.0,
        300.0,
        CurveStyle::EaseInOut(DurationBehavior::Constant),
        1.0,
    );
    assert!((keyboard.duration().as_secs_f64() - 0.15).abs() < 1e-6);

    let jump = ScrollCurve::scalar(
        0.0,
        10_000.0,
        CurveStyle::EaseInOut(DurationBehavior::DeltaBased),
        1.0,
    );
    assert!((jump.duration().as_secs_f64() - 0.7).abs() < 1e-6);
}

// #[test]
// fn impulse_retarget_preserves_velocity_same_direction_and_zeroes_reverse() {
//     let mut curve = ScrollCurve::scalar(0.0, 200.0, CurveStyle::Impulse, 1.0);
//     let t = Duration::from_millis(60);
//     let eps = Duration::from_micros(50);
//     let pos_before = curve.scalar_value(t);
//     let vel_before = (curve.scalar_value(t + eps) - pos_before) / eps.as_secs_f64();
//
//     // 同向延长目标：起点连续且瞬时速度保持连续。
//     curve.update_target(t, (0.0, 400.0));
//     assert!((curve.scalar_value(t) - pos_before).abs() < 1e-6);
//     let vel_after = (curve.scalar_value(t + eps) - curve.scalar_value(t)) / eps.as_secs_f64();
//     assert!(
//         ((vel_after - vel_before) / vel_before).abs() < 0.05,
//         "before={vel_before} after={vel_after}"
//     );
//
//     // 反向重定目标：不产生沿原方向的橡皮筋过冲。
//     let t2 = Duration::from_millis(120);
//     let at_reverse = curve.scalar_value(t2);
//     curve.update_target(t2, (0.0, at_reverse - 120.0));
//     let next = curve.scalar_value(t2 + Duration::from_millis(10));
//     assert!(next <= at_reverse + 1e-6, "at={at_reverse} next={next}");
// }
//
// #[test]
// fn impulse_early_settles_subpixel_tail() {
//     let curve = ScrollCurve::scalar(0.0, 100.0, CurveStyle::Impulse, 1.0);
//     // Impulse 末尾 96% 处剩余位移不足 0.25 像素，应提前精确落位。
//     let tail = Duration::from_millis(192);
//     assert!(curve.is_done(tail));
//     assert_eq!(curve.scalar_value(tail), 100.0);
// }

#[test]
fn apply_adjustment_shifts_curve_without_changing_shape() {
    // let mut curve = ScrollCurve::scalar(10.0, 50.0, CurveStyle::Impulse, 20.0);
    let mut curve = ScrollCurve::scalar(10.0, 50.0, CurveStyle::jump(), 20.0);
    let t = Duration::from_millis(80);
    let before = curve.scalar_value(t);
    curve.apply_adjustment((0.0, 5.0));
    assert!((curve.scalar_value(t) - (before + 5.0)).abs() < 1e-9);
    assert_eq!(curve.target().1, 55.0);
}
