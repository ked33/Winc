//! 全文概览聚合为有界透明图片：颜色按像素平均，压缩很多行时也不反复叠加成实心块。

use winc_render::Rect;

use super::{Kind, Mark};

const WIDTH_MAX: usize = 256;
const HEIGHT_MAX: usize = 4096;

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

#[derive(PartialEq)]
struct Key {
    revision: u64,
    width: usize,
    height: usize,
    geometry: [u32; 5],
}

#[derive(Default)]
pub(super) struct Cache {
    key: Option<Key>,
    pub image: Image,
    pub builds: u64,
}

impl Cache {
    pub fn prepare(&mut self, marks: &[Mark], revision: u64, geometry: Geometry) {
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
        // 主题颜色已存于场景；clear_colors 会清空场景和本缓存。位置/滚动/光标不参与键。
        let sx = width as f32 / area.w.max(1.0);
        let sy = height as f32 / area.h.max(1.0);
        let mut raster = Raster::new(width, height);
        for mark in marks {
            let rect = Rect::new(
                (4.0 + mark.rect.x * scale_x) * sx,
                (pad + mark.rect.y) * scale_y * sy,
                mark.rect.w * scale_x * sx,
                (mark.rect.h * scale_y * sy).max(1.0),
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
            if mark.outline {
                let edge = 1.0_f32.min(rect.w / 2.0).min(rect.h / 2.0);
                for line in [
                    Rect::new(rect.x, rect.y, rect.w, edge),
                    Rect::new(rect.x, rect.bottom() - edge, rect.w, edge),
                    Rect::new(rect.x, rect.y, edge, rect.h),
                    Rect::new(rect.right() - edge, rect.y, edge, rect.h),
                ] {
                    raster.add(line, color);
                }
            } else {
                raster.add(rect, color);
            }
        }
        raster.finish(&mut self.image);
        self.key = Some(key);
        self.builds = self.builds.wrapping_add(1);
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

    fn add(&mut self, rect: Rect, color: [i32; 5]) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
            return;
        }
        let left = rect.x.floor().clamp(0.0, self.width as f32) as usize;
        let right = rect.right().ceil().clamp(0.0, self.width as f32) as usize;
        let top = rect.y.floor().clamp(0.0, self.height as f32) as usize;
        let bottom = rect.bottom().ceil().clamp(0.0, self.height as f32) as usize;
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

    fn finish(mut self, image: &mut Image) {
        image.width = self.width as u32;
        image.height = self.height as u32;
        image.rgba.clear();
        image.rgba.resize(self.width * self.height * 4, 0);
        let stride = self.width + 1;
        for y in 0..self.height {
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
                    let offset = (y * self.width + x) * 4;
                    for (channel, value) in total[..4].iter().enumerate() {
                        image.rgba[offset + channel] = (value / total[4]).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
