//! 中键自动滚动的系统指针：按 DPI 缓存向上、双向、向下三种样式。
//!
//! 图形只在首次遇到某个尺寸时生成，移动和滚动时仅切换系统指针，不绘制到文档画布。

use winit::event_loop::ActiveEventLoop;
use winit::window::{Cursor, CursorIcon, CustomCursor};

/// 指针的逻辑尺寸；热点位于中央圆点。
const LOGICAL_SIZE: f64 = 24.0;
/// 每个窗口最多保留四种 DPI 的系统指针，避免跨屏移动积累系统资源。
const CACHE_LIMIT: usize = 4;
/// 栅格化时每个轴的采样数，只用于首次创建指针。
const SAMPLES: u16 = 4;

/// 按实际像素尺寸缓存的自动滚动指针。
#[derive(Default)]
pub(in crate::app) struct Cursors {
    cache: Vec<(u16, [Cursor; 3])>,
    active: usize,
}

impl Cursors {
    /// 准备当前 DPI 的三种指针；相同像素尺寸直接复用，异常比例限制到安全尺寸。
    pub(in crate::app) fn prepare(&mut self, event_loop: &ActiveEventLoop, scale: f64) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let size = (LOGICAL_SIZE * scale).round().clamp(12.0, 128.0) as u16;
        if let Some(index) = self.cache.iter().position(|entry| entry.0 == size) {
            self.active = index;
            return;
        }

        let cursors = [-1, 0, 1].map(|direction| {
            CustomCursor::from_rgba(pixels(size, direction), size, size, size / 2, size / 2)
                .map(|source| Cursor::Custom(event_loop.create_custom_cursor(source)))
                .unwrap_or(Cursor::Icon(CursorIcon::NsResize))
        });
        if self.cache.len() == CACHE_LIMIT {
            self.cache.remove(0);
        }
        self.cache.push((size, cursors));
        self.active = self.cache.len() - 1;
    }

    /// 取得当前 DPI 的指针：负数向上，零为双向，正数向下；尚未准备时使用系统上下箭头。
    pub(in crate::app) fn get(&self, direction: i8) -> Cursor {
        let index = match direction.cmp(&0) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Equal => 1,
            std::cmp::Ordering::Greater => 2,
        };
        self.cache
            .get(self.active)
            .map_or(Cursor::Icon(CursorIcon::NsResize), |entry| {
                entry.1[index].clone()
            })
    }
}

/// 透明底、白色轮廓、黑色圆点与三角箭头，在明暗背景上都可辨认。
fn pixels(size: u16, direction: i8) -> Vec<u8> {
    let mut rgba = vec![0; usize::from(size) * usize::from(size) * 4];
    let step = LOGICAL_SIZE as f32 / f32::from(size * SAMPLES);
    let samples = SAMPLES * SAMPLES;
    for y in 0..size {
        for x in 0..size {
            let (mut covered, mut white) = (0_u16, 0_u16);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let px = (f32::from(x * SAMPLES + sx) + 0.5) * step - 12.0;
                    let py = (f32::from(y * SAMPLES + sy) + 0.5) * step;
                    let radius_squared = px * px + (py - 12.0) * (py - 12.0);
                    let inner = radius_squared <= 1.6 * 1.6
                        || (direction <= 0 && arrow(px, py, false))
                        || (direction >= 0 && arrow(px, 24.0 - py, false));
                    let outer = inner
                        || radius_squared <= 2.6 * 2.6
                        || (direction <= 0 && arrow(px, py, true))
                        || (direction >= 0 && arrow(px, 24.0 - py, true));
                    covered += u16::from(outer);
                    white += u16::from(outer && !inner);
                }
            }
            // winit 接收非预乘 RGBA：先求覆盖部分的颜色，再单独写入覆盖率。
            if let Some(color) = (white * 255 + covered / 2).checked_div(covered) {
                let color = color as u8;
                let alpha = ((covered * 255 + samples / 2) / samples) as u8;
                let at = (usize::from(y) * usize::from(size) + usize::from(x)) * 4;
                rgba[at..at + 4].copy_from_slice(&[color, color, color, alpha]);
            }
        }
    }
    rgba
}

/// 朝上的三角形及其白色轮廓；向下样式通过镜像纵坐标复用。
fn arrow(x: f32, y: f32, outline: bool) -> bool {
    let (tip, base) = if outline { (1.5, 9.0) } else { (3.0, 8.0) };
    (tip..=base).contains(&y) && x.abs() <= y - tip
}
