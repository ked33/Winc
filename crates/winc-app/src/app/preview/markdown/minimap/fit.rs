//! 全文概览聚合为有界透明图片：颜色按像素平均，压缩很多行时也不反复叠加成实心块。

use std::time::{Duration, Instant};

use winc_render::Rect;

use super::{Kind, Mark};

mod rows;
use rows::DirtyRows;

const WIDTH_MAX: usize = 256;
const HEIGHT_MAX: usize = 4096;
const INITIAL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(crate) struct Image {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(super) struct Geometry {
    pub area: Rect,
    pub scale_x: f32,
    pub scale_y: f32,
    pub pad: f32,
    pub pixel_scale: f32,
}

/// 仅首次排版尚有占位块时合并刷新；概览交互始终使用最新场景。
#[derive(Clone, Copy, Default)]
pub(crate) struct UpdatePolicy {
    pub(crate) initial_incomplete: bool,
    pub(crate) force: bool,
}

#[derive(PartialEq)]
struct Key {
    revision: u64,
    width: usize,
    height: usize,
    geometry: [u32; 5],
}

impl Key {
    fn same_geometry(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.geometry == other.geometry
    }

    fn same_display_geometry(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            // 只有全文高度决定的纵向缩放可以等待；尺寸、横向缩放、留白改变立即生成。
            && [0, 1, 2, 4]
                .into_iter()
                .all(|index| self.geometry[index] == other.geometry[index])
    }
}

/// 位图实际生成次数及最近一次 prepare 重算的像素行数，诊断按调用前后差分读取。
#[derive(Clone, Copy, Default)]
pub(crate) struct Work {
    pub(crate) full_builds: u64,
    pub(crate) partial_builds: u64,
    pub(crate) rows: usize,
    pub(crate) deferred: bool,
}

#[derive(Default)]
pub(super) struct Cache {
    key: Option<Key>,
    pub image: Image,
    pub builds: u64,
    pub work: Work,
    // 从最后一张位图起，所有 scene 修改都被完整记录时才允许局部更新。
    tracked_revision: Option<u64>,
    dirty: DirtyRows,
    last_build: Option<Instant>,
}

impl Cache {
    pub(super) fn reset_cadence(&mut self) {
        self.last_build = None;
    }

    pub(super) fn invalidate(&mut self) {
        self.tracked_revision = None;
        self.dirty.clear();
    }

    pub(super) fn begin_update(&mut self, revision: u64) {
        if self.key.is_none() || self.tracked_revision != Some(revision) {
            self.invalidate();
        }
    }

    /// 必须在覆盖旧轮廓前分别记录旧、新轮廓；投影使用现有位图的几何条件。
    pub(super) fn dirty_mark(&mut self, mark: &Mark) {
        if self.tracked_revision.is_none() {
            return;
        }
        let Some(key) = &self.key else { return };
        let height = key.height;
        Projection::new(key).visit(mark, |rect| self.dirty.add(rect.top, rect.bottom));
        if self.dirty.count() > height / 2 {
            // 既然已决定全图生成，就不再给后续变化轮廓重复投影/累计脏行。
            self.invalidate();
        }
    }

    pub(super) fn end_update(&mut self, revision: u64) {
        if self.tracked_revision.is_some() {
            self.tracked_revision = Some(revision);
        }
    }

    #[cfg(test)]
    pub fn prepare(&mut self, marks: &[Mark], revision: u64, geometry: Geometry) {
        self.prepare_at(
            marks,
            revision,
            geometry,
            UpdatePolicy::default(),
            Instant::now(),
        );
    }

    pub(super) fn prepare_at(
        &mut self,
        marks: &[Mark],
        revision: u64,
        geometry: Geometry,
        policy: UpdatePolicy,
        now: Instant,
    ) {
        self.work.rows = 0;
        self.work.deferred = false;
        let Geometry {
            area,
            scale_x,
            scale_y,
            pad,
            pixel_scale,
        } = geometry;
        let width = (area.w * pixel_scale).ceil().clamp(1.0, WIDTH_MAX as f32) as usize;
        let height = (area.h * pixel_scale).ceil().clamp(1.0, HEIGHT_MAX as f32) as usize;
        let key = Key {
            revision,
            width,
            height,
            geometry: [area.w, area.h, scale_x, scale_y, pad].map(f32::to_bits),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        if policy.initial_incomplete
            && !policy.force
            && self
                .key
                .as_ref()
                .is_some_and(|old| old.same_display_geometry(&key))
            && self
                .last_build
                .is_some_and(|last| now.saturating_duration_since(last) < INITIAL_INTERVAL)
        {
            // 不推进版本或清理脏行，下一次到期帧直接消费最新 scene；连续延期不重设起点。
            self.work.deferred = true;
            return;
        }
        let builds = self.builds;
        let projection = Projection::new(&key);
        let tracked = self.tracked_revision == Some(revision)
            && self.key.as_ref().is_some_and(|old| old.same_geometry(&key));
        let count = self.dirty.count();
        if tracked && count <= height / 2 {
            if count > 0 {
                let rows = self.dirty.indices(height);
                let mut raster = Raster::new(width, rows.len());
                // 所有覆盖这些行的贡献都重算，包括未变轮廓；不能从平均后的RGBA减去旧色。
                for mark in marks {
                    projection.visit(mark, |mut rect| {
                        rect.top = rows.partition_point(|&row| row < rect.top);
                        rect.bottom = rows.partition_point(|&row| row < rect.bottom);
                        raster.add_coverage(rect);
                    });
                }
                raster.finish_rows(&mut self.image, &rows);
                self.builds = self.builds.wrapping_add(1);
                self.work.partial_builds = self.work.partial_builds.wrapping_add(1);
                self.work.rows = rows.len();
            }
            // 完全在位图外的变化不需要写像素，仍要确认新版本已被完整消费。
        } else {
            let mut raster = Raster::new(width, height);
            for mark in marks {
                projection.visit(mark, |rect| raster.add_coverage(rect));
            }
            raster.finish(&mut self.image);
            self.builds = self.builds.wrapping_add(1);
            self.work.full_builds = self.work.full_builds.wrapping_add(1);
            self.work.rows = height;
        }
        self.key = Some(key);
        self.tracked_revision = Some(revision);
        self.dirty.clear();
        if self.builds != builds {
            self.last_build = Some(now);
        }
    }
}

/// 全量、脏行标记和局部生成共用完全相同的浮点运算顺序与整数像素裁剪。
struct Projection {
    width: usize,
    height: usize,
    scale_x: f32,
    scale_y: f32,
    pad: f32,
    sx: f32,
    sy: f32,
}

impl Projection {
    fn new(key: &Key) -> Self {
        let [area_w, area_h, scale_x, scale_y, pad] = key.geometry.map(f32::from_bits);
        // 主题颜色已存于场景；clear_colors 会清空场景和本缓存。位置/滚动/光标不参与键。
        Self {
            width: key.width,
            height: key.height,
            scale_x,
            scale_y,
            pad,
            sx: key.width as f32 / area_w.max(1.0),
            sy: key.height as f32 / area_h.max(1.0),
        }
    }

    fn visit(&self, mark: &Mark, mut emit: impl FnMut(Coverage)) {
        let rect = Rect::new(
            (4.0 + mark.rect.x * self.scale_x) * self.sx,
            (self.pad + mark.rect.y) * self.scale_y * self.sy,
            mark.rect.w * self.scale_x * self.sx,
            (mark.rect.h * self.scale_y * self.sy).max(1.0),
        );
        let opacity = if mark.kind == Kind::Image { 0.55 } else { 0.75 };
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as i32;
        let color = [
            channel(mark.color.r),
            channel(mark.color.g),
            channel(mark.color.b),
            channel(mark.color.a * opacity),
            1,
        ];
        let mut add = |rect| {
            if let Some(coverage) = Coverage::new(rect, color, self.width, self.height) {
                emit(coverage);
            }
        };
        if mark.outline {
            let edge = 1.0_f32.min(rect.w / 2.0).min(rect.h / 2.0);
            for line in [
                Rect::new(rect.x, rect.y, rect.w, edge),
                Rect::new(rect.x, rect.bottom() - edge, rect.w, edge),
                Rect::new(rect.x, rect.y, edge, rect.h),
                Rect::new(rect.right() - edge, rect.y, edge, rect.h),
            ] {
                add(line);
            }
        } else {
            add(rect);
        }
    }
}

#[derive(Clone, Copy)]
struct Coverage {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    color: [i32; 5],
}

impl Coverage {
    fn new(rect: Rect, color: [i32; 5], width: usize, height: usize) -> Option<Self> {
        if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
            return None;
        }
        let left = rect.x.floor().clamp(0.0, width as f32) as usize;
        let right = rect.right().ceil().clamp(0.0, width as f32) as usize;
        let top = rect.y.floor().clamp(0.0, height as f32) as usize;
        let bottom = rect.bottom().ceil().clamp(0.0, height as f32) as usize;
        (left < right && top < bottom).then_some(Self {
            left,
            right,
            top,
            bottom,
            color,
        })
    }
}

/// 矩形只更新四个角，最后一次前缀和合成像素。大图片边框也不会逐标记反复刷全图。
struct Raster {
    width: usize,
    height: usize,
    sums: Vec<[i32; 5]>,
}

impl Raster {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            sums: vec![[0; 5]; (width + 1) * (height + 1)],
        }
    }

    #[cfg(test)]
    fn add(&mut self, rect: Rect, color: [i32; 5]) {
        if let Some(rect) = Coverage::new(rect, color, self.width, self.height) {
            self.add_coverage(rect);
        }
    }

    fn add_coverage(&mut self, rect: Coverage) {
        let Coverage {
            left,
            right,
            top,
            bottom,
            color,
        } = rect;
        if left >= right || top >= bottom {
            return;
        }
        let stride = self.width + 1;
        for (index, sign) in [
            (top * stride + left, 1),
            (top * stride + right, -1),
            (bottom * stride + left, -1),
            (bottom * stride + right, 1),
        ] {
            for (sum, value) in self.sums[index].iter_mut().zip(color) {
                *sum += value * sign;
            }
        }
    }

    fn finish(self, image: &mut Image) {
        image.width = self.width as u32;
        image.height = self.height as u32;
        // 后面的逐行写回统一负责清零；旧容量继续复用，不额外清空整幅图两次。
        image.rgba.resize(self.width * self.height * 4, 0);
        self.finish_into(image, |y| y);
    }

    fn finish_rows(self, image: &mut Image, rows: &[usize]) {
        self.finish_into(image, |y| rows[y]);
    }

    fn finish_into(mut self, image: &mut Image, row_at: impl Fn(usize) -> usize) {
        let stride = self.width + 1;
        for y in 0..self.height {
            let target = row_at(y) * self.width * 4;
            // 删除或透明化轮廓后可能没有任何贡献，必须清掉旧像素，不能留下残影。
            image.rgba[target..target + self.width * 4].fill(0);
            let mut row = [0; 5];
            for x in 0..self.width {
                let index = y * stride + x;
                let above = if y == 0 {
                    [0; 5]
                } else {
                    self.sums[index - stride]
                };
                let mut total = [0; 5];
                for (channel, value) in total.iter_mut().enumerate() {
                    row[channel] += self.sums[index][channel];
                    *value = row[channel] + above[channel];
                }
                self.sums[index] = total;
                if total[4] > 0 {
                    let offset = target + x * 4;
                    for (channel, value) in total[..4].iter().enumerate() {
                        image.rgba[offset + channel] = (value / total[4]).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
