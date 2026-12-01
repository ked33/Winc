use super::*;
use std::time::{Duration, Instant};
use winc_render::Color;

fn geometry() -> Geometry {
    Geometry {
        area: Rect::new(100.0, 10.0, 72.0, 600.0),
        scale_x: 0.08,
        scale_y: 0.01,
        pad: 0.0,
        pixel_scale: 1.0,
    }
}

#[test]
fn fit_image_keeps_the_document_tail_and_reuses_unchanged_geometry() {
    let marks = [0.0, 59000.0].map(|y| Mark {
        rect: Rect::new(0.0, y, 100.0, 16.0),
        color: Color::hex(0xff8800),
        kind: Kind::Text,
        outline: false,
    });
    let mut cache = Cache::default();
    cache.prepare(&marks, 1, geometry());
    let pixel = (590 * cache.image.width as usize + 4) * 4;
    assert!(cache.image.rgba[pixel + 3] > 0);
    cache.prepare(
        &marks,
        1,
        Geometry {
            area: Rect::new(200.0, 30.0, 72.0, 600.0),
            ..geometry()
        },
    );
    assert_eq!(cache.builds, 1, "平移不重建");
    cache.prepare(&marks, 2, geometry());
    assert_eq!(cache.builds, 2, "内容变化重建");
    cache.prepare(
        &marks,
        2,
        Geometry {
            pixel_scale: 2.0,
            ..geometry()
        },
    );
    assert_eq!(cache.builds, 3, "显示比例变化重建");
    assert!(cache.image.rgba.len() <= WIDTH_MAX * HEIGHT_MAX * 4);
}

#[test]
fn rectangle_aggregation_averages_overlap_and_leaves_outline_centres_empty() {
    let mut raster = Raster::new(12, 12);
    raster.add(Rect::new(1.0, 1.0, 5.0, 5.0), [255, 0, 0, 128, 1]);
    raster.add(Rect::new(4.0, 4.0, 5.0, 5.0), [0, 0, 255, 128, 1]);
    let mut image = Image::default();
    raster.finish(&mut image);
    assert_eq!(
        &image.rgba[(4 * 12 + 4) * 4..(4 * 12 + 5) * 4],
        &[127, 0, 127, 128]
    );
    assert_eq!(image.rgba[3], 0);
    let mark = Mark {
        rect: Rect::new(0.0, 0.0, 500.0, 20000.0),
        color: Color::hex(0xffffff),
        kind: Kind::Image,
        outline: true,
    };
    let mut cache = Cache::default();
    cache.prepare(&[mark], 1, geometry());
    assert_eq!(cache.image.rgba[(100 * 72 + 20) * 4 + 3], 0);
    assert!(cache.image.rgba[(100 * 72 + 4) * 4 + 3] > 0);
}

fn pixel_geometry(height: usize) -> Geometry {
    Geometry {
        area: Rect::new(0.0, 0.0, 16.0, height as f32),
        scale_x: 1.0,
        scale_y: 1.0,
        pad: 0.0,
        pixel_scale: 1.0,
    }
}

fn ink(rect: Rect, color: u32) -> Mark {
    Mark {
        rect,
        color: Color::hex(color),
        kind: Kind::Text,
        outline: false,
    }
}

fn record_change(cache: &mut Cache, revision: u64, old: &[Mark], new: &[Mark]) {
    cache.begin_update(revision);
    for mark in old.iter().chain(new) {
        cache.dirty_mark(mark);
    }
    cache.end_update(revision + 1);
}

fn assert_full_image(cache: &Cache, marks: &[Mark], revision: u64, geometry: Geometry) {
    let mut full = Cache::default();
    full.prepare(marks, revision, geometry);
    assert_eq!(full.work.full_builds, 1);
    assert_eq!(full.work.partial_builds, 0);
    assert_eq!(
        (cache.image.width, cache.image.height),
        (full.image.width, full.image.height)
    );
    assert_eq!(
        cache.image.rgba, full.image.rgba,
        "局部结果必须逐字节等于完整生成"
    );
}

#[test]
fn disconnected_dirty_rows_clear_removed_ink_and_keep_unchanged_overlaps() {
    let height = HEIGHT_MAX;
    let background = ink(Rect::new(0.0, 0.0, 2.0, height as f32), 0x004400);
    let border = Mark {
        outline: true,
        ..ink(Rect::new(-3.0, 0.0, 14.0, height as f32), 0x555555)
    };
    let old = [0, 65, height - 1].map(|y| ink(Rect::new(0.0, y as f32, 5.0, 1.0), 0xff0000));
    let mut cache = Cache::default();
    cache.prepare(
        &[background, border, old[0], old[1], old[2]],
        1,
        pixel_geometry(height),
    );
    let before = cache.image.rgba.clone();
    let changed = Mark {
        color: Color::hex(0x0000ff),
        ..old[0]
    };
    let transparent = Mark {
        color: old[2].color.alpha(0.0),
        ..old[2]
    };
    let marks = [background, border, changed, transparent];
    record_change(&mut cache, 1, &old, &[changed, transparent]);
    cache.prepare(&marks, 2, pixel_geometry(height));
    assert_eq!(
        (
            cache.work.full_builds,
            cache.work.partial_builds,
            cache.work.rows
        ),
        (1, 1, 3)
    );
    assert_full_image(&cache, &marks, 2, pixel_geometry(height));
    let stride = cache.image.width as usize * 4;
    for (y, (old_row, new_row)) in before
        .chunks_exact(stride)
        .zip(cache.image.rgba.chunks_exact(stride))
        .enumerate()
    {
        if ![0, 65, height - 1].contains(&y) {
            assert_eq!(new_row, old_row, "未变行 {y} 不应被改写");
        }
    }
    assert_eq!(
        cache.image.rgba[65 * stride + 8 * 4 + 3],
        0,
        "删除后旧文字必须透明"
    );
    // 最后一行有未变边框，透明化文字应恢复边框色，而非保留原来的红色混合。
    assert_ne!(
        &cache.image.rgba[(height - 1) * stride..height * stride],
        &before[(height - 1) * stride..height * stride]
    );
}

#[test]
fn clipped_thin_outlines_and_offscreen_moves_match_full_pixels() {
    let mut marks = [
        Mark {
            outline: true,
            ..ink(Rect::new(-4.5, -0.25, 10.25, 1.25), 0xff0000)
        },
        Mark {
            outline: true,
            kind: Kind::Image,
            ..ink(Rect::new(10.5, 15.5, 2.25, 2.0), 0x00ff00)
        },
        Mark {
            outline: true,
            ..ink(Rect::new(-3.5, 7.25, 0.25, 1.25), 0x0000ff)
        },
        ink(Rect::new(-3.5, 0.0, 1.25, 16.0), 0x654321),
    ];
    let mut cache = Cache::default();
    cache.prepare(&marks, 1, pixel_geometry(16));
    let old = [marks[0], marks[1], marks[2]];
    marks[0].rect.y = 0.25;
    marks[0].rect.h = 0.25;
    marks[1].rect.y = 16.5;
    marks[2].outline = false;
    marks[2].color = marks[2].color.alpha(0.5);
    record_change(&mut cache, 1, &old, &marks[..3]);
    cache.prepare(&marks, 2, pixel_geometry(16));
    assert_eq!((cache.work.partial_builds, cache.work.rows), (1, 5));
    assert_full_image(&cache, &marks, 2, pixel_geometry(16));
    let old = marks[2];
    marks[2].rect.x = 30.0;
    record_change(&mut cache, 2, &[old], &[marks[2]]);
    cache.prepare(&marks, 3, pixel_geometry(16));
    assert_eq!((cache.work.partial_builds, cache.work.rows), (2, 2));
    assert_full_image(&cache, &marks, 3, pixel_geometry(16));
}

#[test]
fn revision_tracking_unions_pending_changes_and_recovers_after_unknown_history() {
    let at = |y| ink(Rect::new(0.0, y, 3.0, 1.0), 0x123456);
    let (a, b, c, d, e) = (at(2.0), at(6.0), at(10.0), at(18.0), at(22.0));
    let mut cache = Cache::default();
    // 位图尚不存在时的通知不能使首次 prepare 误用空的脏行集合。
    record_change(&mut cache, 0, &[], &[a]);
    cache.prepare(&[a], 1, pixel_geometry(32));
    assert_eq!(cache.work.full_builds, 1);
    record_change(&mut cache, 1, &[a], &[b]);
    record_change(&mut cache, 2, &[b], &[c]);
    cache.prepare(&[c], 3, pixel_geometry(32));
    assert_eq!((cache.work.partial_builds, cache.work.rows), (1, 3));
    assert_full_image(&cache, &[c], 3, pixel_geometry(32));
    // revision 4 的变化未通知；其后一次完整通知也不能修复已断开的历史。
    record_change(&mut cache, 4, &[c], &[d]);
    cache.prepare(&[d], 5, pixel_geometry(32));
    assert_eq!(
        (
            cache.work.full_builds,
            cache.work.partial_builds,
            cache.work.rows
        ),
        (2, 1, 32)
    );
    assert_full_image(&cache, &[d], 5, pixel_geometry(32));
    record_change(&mut cache, 5, &[d], &[e]);
    cache.prepare(&[e], 6, pixel_geometry(32));
    assert_eq!(
        (
            cache.work.full_builds,
            cache.work.partial_builds,
            cache.work.rows
        ),
        (2, 2, 2)
    );
    assert_full_image(&cache, &[e], 6, pixel_geometry(32));
}

#[test]
fn dirty_row_thresholds_empty_updates_and_geometry_changes_choose_safe_paths() {
    for height in [8, HEIGHT_MAX] {
        for rows in [0, height / 2, height / 2 + 1] {
            let rect = if rows == 0 {
                Rect::new(0.0, height as f32 + 2.0, 2.0, 1.0)
            } else {
                Rect::new(0.0, 0.0, 2.0, rows as f32)
            };
            let old = ink(rect, 0x123456);
            let new = Mark {
                color: Color::hex(0xabcdef),
                ..old
            };
            let mut cache = Cache::default();
            cache.prepare(&[old], 1, pixel_geometry(height));
            record_change(&mut cache, 1, &[old], &[new]);
            cache.prepare(&[new], 2, pixel_geometry(height));
            let expected = match rows {
                0 => (1, 0, 0, 1),
                n if n <= height / 2 => (1, 1, rows, 2),
                _ => (2, 0, height, 2),
            };
            assert_eq!(
                (
                    cache.work.full_builds,
                    cache.work.partial_builds,
                    cache.work.rows,
                    cache.builds
                ),
                expected
            );
            assert_full_image(&cache, &[new], 2, pixel_geometry(height));
            cache.prepare(&[new], 2, pixel_geometry(height));
            assert_eq!(cache.work.rows, 0, "已消费版本必须复用");
            assert_eq!(cache.builds, expected.3);
        }
    }
    for changed in [
        Geometry {
            area: Rect::new(0.0, 0.0, 17.0, 32.0),
            ..pixel_geometry(32)
        },
        Geometry {
            area: Rect::new(0.0, 0.0, 16.0, 33.0),
            ..pixel_geometry(32)
        },
        Geometry {
            pad: 1.0,
            ..pixel_geometry(32)
        },
        Geometry {
            scale_x: 0.5,
            ..pixel_geometry(32)
        },
        Geometry {
            scale_y: 0.5,
            ..pixel_geometry(32)
        },
        Geometry {
            pixel_scale: 2.0,
            ..pixel_geometry(32)
        },
    ] {
        let old = ink(Rect::new(0.0, 2.0, 3.0, 1.0), 0x123456);
        let new = Mark {
            color: Color::hex(0xabcdef),
            ..old
        };
        let mut cache = Cache::default();
        cache.prepare(&[old], 1, pixel_geometry(32));
        record_change(&mut cache, 1, &[old], &[new]);
        let geometry = Geometry {
            area: changed.area,
            scale_x: changed.scale_x,
            scale_y: changed.scale_y,
            pad: changed.pad,
            pixel_scale: changed.pixel_scale,
        };
        cache.prepare(&[new], 2, changed);
        assert_eq!((cache.work.full_builds, cache.work.partial_builds), (2, 0));
        assert_full_image(&cache, &[new], 2, geometry);
    }
}

fn initial_policy() -> UpdatePolicy {
    UpdatePolicy {
        initial_incomplete: true,
        force: false,
    }
}

#[test]
fn initial_refresh_uses_latest_scene_at_a_fixed_fifty_millisecond_deadline() {
    let now = Instant::now();
    let mut cache = Cache::default();
    let mut mark = ink(Rect::new(0.0, 2.0, 3.0, 1.0), 0x123456);
    cache.prepare_at(&[mark], 1, pixel_geometry(32), initial_policy(), now);
    assert_eq!(cache.builds, 1, "首张位图立即生成");
    assert!(!cache.work.deferred);
    let first_image = cache.image.rgba.clone();

    for (revision, millis, y) in [(1, 10, 6.0), (2, 40, 10.0), (3, 49, 14.0)] {
        let old = mark;
        mark.rect.y = y;
        record_change(&mut cache, revision, &[old], &[mark]);
        cache.prepare_at(
            &[mark],
            revision + 1,
            pixel_geometry(32),
            initial_policy(),
            now + Duration::from_millis(millis),
        );
        assert!(cache.work.deferred, "截止前保留上一张位图");
        assert_eq!(cache.builds, 1);
        assert_eq!(cache.work.rows, 0);
        assert_eq!(cache.image.rgba, first_image);
    }

    cache.prepare_at(
        &[mark],
        4,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(50),
    );
    assert!(!cache.work.deferred, "49ms的更新不能把原来的50ms截止推迟");
    assert_eq!(
        (cache.builds, cache.work.partial_builds, cache.work.rows),
        (2, 1, 4)
    );
    assert_full_image(&cache, &[mark], 4, pixel_geometry(32));
    cache.prepare_at(
        &[mark],
        4,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(51),
    );
    assert!(!cache.work.deferred, "真正命中缓存与延期必须可区分");
    assert_eq!((cache.builds, cache.work.rows), (2, 0));
}

#[test]
fn completion_flushes_deferred_geometry_and_later_image_changes_are_immediate() {
    let now = Instant::now();
    let mut cache = Cache::default();
    let old = ink(Rect::new(0.0, 2.0, 3.0, 1.0), 0x123456);
    let mut mark = Mark {
        rect: Rect::new(0.0, 6.0, 3.0, 1.0),
        ..old
    };
    cache.prepare_at(&[old], 1, pixel_geometry(32), initial_policy(), now);
    record_change(&mut cache, 1, &[old], &[mark]);
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(10),
    );
    assert!(cache.work.deferred);
    let fitted = || Geometry {
        scale_y: 0.5,
        ..pixel_geometry(32)
    };
    // 初次排版中的文档高度变化只改变纵向比例，仍可合并到同一个截止。
    cache.prepare_at(
        &[mark],
        2,
        fitted(),
        initial_policy(),
        now + Duration::from_millis(11),
    );
    assert!(cache.work.deferred);
    assert_eq!(cache.builds, 1);
    cache.prepare_at(
        &[mark],
        2,
        fitted(),
        UpdatePolicy::default(),
        now + Duration::from_millis(12),
    );
    assert!(
        !cache.work.deferred,
        "排版完成必须立即消费延期版本与最新纵向比例"
    );
    assert_eq!((cache.builds, cache.work.full_builds), (2, 2));
    assert_full_image(&cache, &[mark], 2, fitted());

    let old = mark;
    mark.rect.y = 10.0;
    record_change(&mut cache, 2, &[old], &[mark]);
    cache.prepare_at(
        &[mark],
        3,
        fitted(),
        UpdatePolicy::default(),
        now + Duration::from_millis(13),
    );
    assert!(!cache.work.deferred, "完成后的图片变化不等待50ms");
    assert_eq!(
        (cache.builds, cache.work.partial_builds, cache.work.rows),
        (3, 1, 2)
    );
    assert_full_image(&cache, &[mark], 3, fitted());
}

#[test]
fn geometry_and_document_resets_bypass_an_initial_pending_refresh() {
    let now = Instant::now();
    let old = ink(Rect::new(0.0, 2.0, 3.0, 1.0), 0x123456);
    let mark = Mark {
        color: Color::hex(0xabcdef),
        ..old
    };
    for changed in [
        Geometry {
            area: Rect::new(0.0, 0.0, 17.0, 32.0),
            ..pixel_geometry(32)
        },
        Geometry {
            area: Rect::new(0.0, 0.0, 16.0, 33.0),
            ..pixel_geometry(32)
        },
        Geometry {
            scale_x: 0.5,
            ..pixel_geometry(32)
        },
        Geometry {
            pad: 1.0,
            ..pixel_geometry(32)
        },
        Geometry {
            pixel_scale: 2.0,
            ..pixel_geometry(32)
        },
    ] {
        let mut cache = Cache::default();
        cache.prepare_at(&[old], 1, pixel_geometry(32), initial_policy(), now);
        record_change(&mut cache, 1, &[old], &[mark]);
        cache.prepare_at(
            &[mark],
            2,
            pixel_geometry(32),
            initial_policy(),
            now + Duration::from_millis(10),
        );
        assert!(cache.work.deferred);
        let expected_geometry = Geometry {
            area: changed.area,
            scale_x: changed.scale_x,
            scale_y: changed.scale_y,
            pad: changed.pad,
            pixel_scale: changed.pixel_scale,
        };
        cache.prepare_at(
            &[mark],
            2,
            changed,
            initial_policy(),
            now + Duration::from_millis(11),
        );
        assert!(!cache.work.deferred);
        assert_eq!((cache.builds, cache.work.full_builds), (2, 2));
        assert_full_image(&cache, &[mark], 2, expected_geometry);
    }

    let mut cache = Cache::default();
    cache.prepare_at(&[old], 1, pixel_geometry(32), initial_policy(), now);
    record_change(&mut cache, 1, &[old], &[mark]);
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(10),
    );
    assert!(cache.work.deferred);
    cache.reset_cadence();
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(11),
    );
    assert!(!cache.work.deferred, "显式重建不能沿用上一次排版的刷新截止");
    assert_eq!(cache.builds, 2);
    assert_full_image(&cache, &[mark], 2, pixel_geometry(32));

    cache = Cache::default();
    cache.prepare_at(
        &[mark],
        1,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(12),
    );
    assert!(!cache.work.deferred, "新文档的首张立即生成");
    assert_eq!(cache.builds, 1);
    assert_full_image(&cache, &[mark], 1, pixel_geometry(32));
}

#[test]
fn forced_interaction_refreshes_immediately_without_turning_deferral_into_a_hit() {
    let now = Instant::now();
    let mut cache = Cache::default();
    let old = ink(Rect::new(0.0, 2.0, 3.0, 1.0), 0x123456);
    let mut mark = Mark {
        rect: Rect::new(0.0, 6.0, 3.0, 1.0),
        ..old
    };
    cache.prepare_at(&[old], 1, pixel_geometry(32), initial_policy(), now);
    record_change(&mut cache, 1, &[old], &[mark]);
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(10),
    );
    assert!(cache.work.deferred);
    // hover与drag由绘制入口转换为同一个force策略。
    let forced = UpdatePolicy {
        force: true,
        ..initial_policy()
    };
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        forced,
        now + Duration::from_millis(11),
    );
    assert!(!cache.work.deferred);
    assert_eq!(cache.builds, 2);
    assert_full_image(&cache, &[mark], 2, pixel_geometry(32));
    cache.prepare_at(
        &[mark],
        2,
        pixel_geometry(32),
        forced,
        now + Duration::from_millis(12),
    );
    assert!(!cache.work.deferred);
    assert_eq!((cache.builds, cache.work.rows), (2, 0));

    let old = mark;
    mark.rect.y = 10.0;
    record_change(&mut cache, 2, &[old], &[mark]);
    for millis in [20, 60] {
        cache.prepare_at(
            &[mark],
            3,
            pixel_geometry(32),
            initial_policy(),
            now + Duration::from_millis(millis),
        );
        assert!(cache.work.deferred, "下一次截止从11ms的实际刷新开始");
        assert_eq!(cache.builds, 2);
    }
    cache.prepare_at(
        &[mark],
        3,
        pixel_geometry(32),
        initial_policy(),
        now + Duration::from_millis(61),
    );
    assert!(!cache.work.deferred, "缓存命中和延期均不能重新延长截止");
    assert_eq!(cache.builds, 3);
    assert_full_image(&cache, &[mark], 3, pixel_geometry(32));
}
