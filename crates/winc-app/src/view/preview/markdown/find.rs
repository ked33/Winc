//! 查找结果跨越语法着色或行内样式时，底色仍在各段文字下面，当前结果的轮廓按显示行合并。

use cpui_render::{Color, Rect};
use winc_typeset::Item;

/// `range` 和 `span` 都用查找文档的字符偏移，保留换算到单段文字之前的两端。
#[derive(Clone, Copy)]
pub(super) enum Mark {
    Selection(Color),
    Match {
        range: (usize, usize),
        span: (usize, usize),
    },
}

impl Mark {
    pub(super) fn point(self) -> bool {
        matches!(self, Self::Match { range: (a, b), .. } if a == b)
    }
}

/// 只缓存当前匹配的轮廓。正文、固定表头和其他顶层块分别绘制。
#[derive(Default)]
pub(super) struct Outlines {
    rows: Vec<Row>,
    last_point: Option<usize>,
}

struct Row {
    rect: Rect,
    clip: Rect,
    baseline: f32,
    end: usize,
}

impl Outlines {
    /// 空匹配在相邻两段的查询结果里都会出现，折行时甚至有两个屏幕位置。
    /// 只让首个可见位置绘制，避免视口外的行末抢走下一行行首的标记。
    pub(super) fn show_point(&mut self, at: usize, rect: Rect, clip: Rect) -> bool {
        let visible = rect.intersect(clip);
        visible.w > 0.0 && visible.h > 0.0 && self.last_point.replace(at) != Some(at)
    }

    /// `chars` 是实际画出的预览文字范围。只合并相邻、同基线且共用裁剪区域的部分。
    pub(super) fn push(
        &mut self,
        chars: std::ops::Range<usize>,
        baseline: f32,
        rect: Rect,
        clip: Rect,
    ) {
        if let Some(row) = self.rows.last_mut()
            && row.end == chars.start
            && row.baseline == baseline
            && row.clip == clip
            && (row.rect.right() - rect.x).abs() <= 0.5
        {
            let bottom = row.rect.bottom().max(rect.bottom());
            row.rect.w = row.rect.right().max(rect.right()) - row.rect.x;
            row.rect.y = row.rect.y.min(rect.y);
            row.rect.h = bottom - row.rect.y;
            row.end = chars.end;
        } else {
            self.rows.push(Row {
                rect,
                clip,
                baseline,
                end: chars.end,
            });
        }
    }

    pub(super) fn drain(&mut self) -> impl Iterator<Item = (Rect, Rect)> {
        self.last_point = None;
        self.rows.drain(..).map(|row| (row.rect, row.clip))
    }
}

/// 跨段时只在整个匹配的首尾留圆角。跨入、跨出行内代码时包含对应侧的排版留白，
/// 沿用文字前的行内底色边界，不放宽轮廓合并的间距限制。
pub(super) fn segment(
    mut rect: Rect,
    (a, b): (usize, usize),
    (from, to): (usize, usize),
    origin: f32,
    previous: Option<&Item>,
) -> (Rect, [f32; 4]) {
    if (a < from || b > to)
        && let Some(Item::Highlight { x, .. }) = previous
    {
        let before = rect.x - (origin + x.start);
        let after = origin + x.end - rect.right();
        if a < from && (0.0..rect.h / 2.0).contains(&before) {
            rect.x -= before;
            rect.w += before;
        }
        if b > to && (0.0..rect.h / 2.0).contains(&after) {
            rect.w += after;
        }
    }
    let left = if a < from { 0.0 } else { 2.0 };
    let right = if b > to { 0.0 } else { 2.0 };
    (rect, [left, right, right, left])
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIP: Rect = Rect::new(0.0, 0.0, 300.0, 100.0);

    #[test]
    fn joins_adjacent_styles_but_keeps_wrapped_rows_separate() {
        let mut outlines = Outlines::default();
        // 同一基线上的混合字号，边缘允许量字和累加字宽带来的舍入差。
        outlines.push(1..2, 20.0, Rect::new(10.0, 2.0, 10.0, 24.0), CLIP);
        outlines.push(2..4, 20.0, Rect::new(20.125, 0.0, 19.875, 28.0), CLIP);
        outlines.push(4..5, 20.0, Rect::new(40.0, 2.0, 10.0, 24.0), CLIP);
        let next = Rect::new(0.0, 30.0, 10.0, 24.0);
        outlines.push(5..6, 48.0, next, CLIP);
        assert_eq!(
            outlines.drain().collect::<Vec<_>>(),
            [(Rect::new(10.0, 0.0, 40.0, 28.0), CLIP), (next, CLIP)]
        );
    }

    #[test]
    fn keeps_separate_clips_gaps_and_noncontiguous_text() {
        let mut outlines = Outlines::default();
        let strip = Rect::new(10.0, 0.0, 100.0, 50.0);
        outlines.push(0..1, 20.0, Rect::new(0.0, 0.0, 10.0, 24.0), CLIP);
        outlines.push(1..2, 20.0, Rect::new(10.0, 0.0, 10.0, 24.0), strip);
        outlines.push(2..3, 20.0, Rect::new(40.0, 0.0, 10.0, 24.0), strip);
        outlines.push(4..5, 20.0, Rect::new(50.0, 0.0, 10.0, 24.0), strip);
        assert_eq!(outlines.drain().count(), 4);
    }

    #[test]
    fn draws_empty_matches_once_per_visible_position_and_pass() {
        let mut outlines = Outlines::default();
        let end = Rect::new(100.0, 0.0, 2.0, 20.0);
        let start = Rect::new(0.0, 20.0, 2.0, 20.0);
        assert!(!outlines.show_point(35, end, Rect::default()));
        assert!(outlines.show_point(35, start, CLIP));
        assert!(outlines.show_point(36, end, CLIP));
        assert!(!outlines.show_point(36, end, CLIP));
        assert!(!outlines.show_point(36, start, CLIP));
        assert_eq!(outlines.drain().count(), 0);
        assert!(outlines.show_point(36, start, CLIP));
    }

    #[test]
    fn only_the_outer_ends_of_a_match_have_rounded_corners() {
        let range = (29, 48);
        let radii = |hit, span| segment(CLIP, hit, span, 0.0, None).1;
        assert_eq!(radii(range, (6, 36)), [2.0, 0.0, 0.0, 2.0]);
        assert_eq!(radii(range, (36, 37)), [0.0; 4]);
        assert_eq!(radii(range, (44, 49)), [0.0, 2.0, 2.0, 0.0]);
        assert_eq!(radii((36, 37), (36, 37)), [2.0; 4]);
    }

    #[test]
    fn inline_padding_is_included_only_where_the_match_continues() {
        let background = Item::Highlight {
            x: 10.0..42.0,
            y: 0.0..20.0,
            color: Color::hex(0xeeeeee),
            radii: [4.0; 4],
        };
        let rect = Rect::new(116.0, 0.0, 20.0, 20.0);
        let bounds = |hit| segment(rect, hit, (2, 4), 100.0, Some(&background)).0;
        assert_eq!(bounds((2, 4)), rect);
        assert_eq!(bounds((1, 4)), Rect::new(110.0, 0.0, 26.0, 20.0));
        assert_eq!(bounds((2, 5)), Rect::new(116.0, 0.0, 26.0, 20.0));
        assert_eq!(bounds((1, 5)), Rect::new(110.0, 0.0, 32.0, 20.0));
    }
}
