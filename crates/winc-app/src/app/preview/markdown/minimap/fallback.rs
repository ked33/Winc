//! 冷开启概览时，远处已释放排版项的块使用有限抽样；不为概览重新排版正文。

use std::sync::Arc;

use cpui_render::Rect;
use winc_typeset::LaidBlock;

use super::{Key, Kind, Mark};

const SAMPLES_MAX: usize = 512;
const LOOK_BEHIND: usize = 256;
const CHARS_MAX: usize = 128;

/// 只读已保存的块文字。每个抽样点最多回看 256 字节、读取 128 个字符，覆盖块首尾。
pub(super) fn summarize(block: &LaidBlock, kind: Kind, key: Key, limit: usize) -> Arc<[Mark]> {
    if limit == 0 || block.height <= 0.0 || key.width <= 0.0 {
        return Arc::new([]);
    }
    if block.text.is_empty() {
        return if kind == Kind::Image {
            Arc::new([Mark {
                rect: Rect::new(0.0, 0.0, key.width, block.height),
                color: key.text,
                kind,
                outline: true,
            }])
        } else {
            Arc::new([])
        };
    }
    let text = &*block.text;
    let line = (key.base * 1.5).max(1.0);
    let count = ((block.height / line).ceil() as usize).clamp(1, limit.min(SAMPLES_MAX));
    let mut marks = Vec::with_capacity(count);
    let mut previous = None;
    for index in 0..count {
        let last = count.saturating_sub(1).max(1);
        let bytes = text.len() - 1;
        // 商与余数分别相乘，避免在很大的块上计算 bytes * index。
        let offset = bytes / last * index + bytes % last * index / last;
        let mut offset = offset;
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let mut from = offset.saturating_sub(LOOK_BEHIND);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        let start = text[from..offset]
            .rfind('\n')
            .map_or(if from == 0 { 0 } else { offset }, |n| from + n + 1);
        if previous == Some(start) {
            continue;
        }
        previous = Some(start);
        let (mut pen, mut left, mut right) = (0.0_f32, None, 0.0_f32);
        for ch in text[start..].chars().take(CHARS_MAX) {
            if ch == '\n' || pen >= key.width {
                break;
            }
            let advance = key.base
                * if ch == '\t' {
                    2.2
                } else if ch.is_ascii() {
                    0.55
                } else {
                    1.0
                };
            if !ch.is_whitespace() {
                left.get_or_insert(pen);
                right = (pen + advance).min(key.width);
            }
            pen += advance;
        }
        let Some(left) = left.filter(|&left| right > left) else {
            continue;
        };
        let y = start as f64 / text.len().max(1) as f64 * f64::from((block.height - line).max(0.0));
        marks.push(Mark {
            rect: Rect::new(
                left,
                y as f32,
                right - left,
                (key.base * 0.6).min(block.height),
            ),
            color: key.text,
            kind,
            outline: false,
        });
    }
    marks.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_render::Color;

    fn key() -> Key {
        Key {
            width: 640.0,
            base: 15.0,
            text: Color::hex(0x123456),
            background: Color::hex(0xffffff),
            images: 0,
            numbers: false,
            code_wrap: true,
            tall: 800.0,
            bleed: (0.0, 0.0),
            headings: false,
        }
    }

    #[test]
    fn shed_text_sampling_is_bounded_and_reaches_the_end_without_solid_fills() {
        let text = "    中文 abc emoji🙂\n".repeat(2000);
        let block = LaidBlock::new(
            45000.0,
            Vec::new(),
            Vec::new(),
            text.into(),
            0,
            Box::default(),
        );
        for limit in [0, 1, 16, 8192] {
            let marks = summarize(&block, Kind::Code, key(), limit);
            assert!(marks.len() <= limit.min(SAMPLES_MAX));
            assert!(marks.iter().all(|mark| {
                !mark.outline
                    && mark.rect.h < 15.0
                    && mark.rect.x > 0.0
                    && mark.rect.w > 0.0
                    && mark.rect.right() <= 640.0
            }));
            if limit >= 16 {
                assert!(marks.iter().any(|mark| mark.rect.y > block.height * 0.9));
            }
        }
    }

    #[test]
    fn empty_images_keep_only_an_outline_and_blank_text_has_no_ink() {
        let mut block = LaidBlock::new(200.0, Vec::new(), Vec::new(), "".into(), 0, Box::default());
        let image = summarize(&block, Kind::Image, key(), 1);
        assert_eq!(image.len(), 1);
        assert!(image[0].outline);
        assert!(summarize(&block, Kind::Text, key(), 1).is_empty());
        block.text = "   \n\t  \n".into();
        assert!(summarize(&block, Kind::Text, key(), 16).is_empty());
    }
}
