//! 从已排版的绘制项提取轻量轮廓；不解析、重排、解码图片或逐帧量字。

use std::sync::Arc;

use cpui_render::{Font, Rect};
use winc_typeset::{Item, LaidBlock};

use super::{Key, Kind, Mark};

/// 每段只读取可在概览左侧出现的有限文字，超长代码行不扫描整行。
const TEXT_CHARS: usize = 512;
const ITEMS_MAX: usize = 32768;

/// 含首尾的均匀抽样；只有一项时取中间，避免总在内容头部消耗预算。
pub(super) fn sample(index: usize, count: usize, total: usize) -> usize {
    if count <= 1 {
        total / 2
    } else {
        ((index as u128 * (total - 1) as u128) / (count - 1) as u128) as usize
    }
}

/// 确定性流式抽样：临时空间不超过每块预算的两倍，遍历到尾部仍保留覆盖。
struct Samples {
    marks: Vec<Mark>,
    cap: usize,
    seen: usize,
    stride: usize,
    last: Option<Mark>,
}

impl Samples {
    fn new(limit: usize) -> Self {
        Self {
            marks: Vec::new(),
            cap: limit * 2,
            seen: 0,
            stride: 1,
            last: None,
        }
    }

    fn push(&mut self, mark: Mark) {
        if mark.rect.w <= 0.0 || mark.rect.h <= 0.0 {
            return;
        }
        self.last = Some(mark);
        if self.seen.is_multiple_of(self.stride) {
            if self.marks.len() == self.cap {
                let mut i = 0usize;
                self.marks.retain(|_| {
                    i += 1;
                    !i.is_multiple_of(2)
                });
                self.stride *= 2;
            }
            if self.seen.is_multiple_of(self.stride) {
                self.marks.push(mark);
            }
        }
        self.seen += 1;
    }

    fn finish(mut self, limit: usize) -> Arc<[Mark]> {
        if let Some(last) = self.last
            && self.marks.last() != Some(&last)
        {
            if self.marks.len() == self.cap {
                self.marks.pop();
            }
            self.marks.push(last);
        }
        self.marks.sort_unstable_by(|a, b| {
            a.rect
                .y
                .total_cmp(&b.rect.y)
                .then_with(|| a.rect.x.total_cmp(&b.rect.x))
        });
        let count = self.marks.len().min(limit);
        (0..count)
            .map(|i| self.marks[sample(i, count, self.marks.len())])
            .collect()
    }
}

pub(super) fn summarize(
    block: &LaidBlock,
    kind: Kind,
    key: Key,
    limit: usize,
    mut advance: impl FnMut(Font, char) -> f32,
) -> Arc<[Mark]> {
    if limit == 0 {
        return Arc::from([]);
    }
    let mut marks = Samples::new(limit);
    let count = block.items.len().min((limit * 4).max(32)).min(ITEMS_MAX);
    for i in 0..count {
        let item = &block.items[sample(i, count, block.items.len())];
        match item {
            Item::Text {
                x,
                baseline,
                text,
                font,
                color,
                span,
            } => {
                if *x >= key.width || text.is_empty() {
                    continue;
                }
                let mut cursor = *x;
                let mut start = None;
                let mut emit = |left: f32, right: f32| {
                    marks.push(Mark {
                        rect: Rect::new(
                            left,
                            baseline - font.size * 0.8,
                            right - left,
                            font.size * 0.75,
                        ),
                        color: *color,
                        kind,
                        outline: false,
                    })
                };
                for (index, c) in text.chars().take(TEXT_CHARS).enumerate() {
                    if cursor >= key.width {
                        break;
                    }
                    let width = span
                        .as_ref()
                        .and_then(|span| span.advances.get(index))
                        .copied()
                        .unwrap_or_else(|| advance(*font, c));
                    if c.is_whitespace() {
                        if let Some(left) = start.take() {
                            emit(left, cursor);
                        }
                    } else {
                        start.get_or_insert(cursor);
                    }
                    cursor += width;
                }
                if let Some(left) = start {
                    emit(left, cursor.min(key.width));
                }
            }
            Item::Image { rect, .. } => marks.push(Mark {
                rect: *rect,
                color: key.text,
                kind: Kind::Image,
                outline: true,
            }),
            Item::Check { rect, .. } => marks.push(Mark {
                rect: *rect,
                color: key.text,
                kind,
                outline: true,
            }),
            // 保留引用边线、分隔线、表格细线；大面积底色不能淹没实际文字轮廓。
            Item::Fill { rect, color, .. } | Item::Corners { rect, color, .. }
                if rect.w <= key.base * 0.25 || rect.h <= key.base * 0.25 =>
            {
                marks.push(Mark {
                    rect: *rect,
                    color: *color,
                    kind,
                    outline: false,
                });
            }
            Item::Path { rect, color, .. } | Item::Polygon { rect, color, .. } => {
                marks.push(Mark {
                    rect: *rect,
                    color: *color,
                    kind,
                    outline: true,
                });
            }
            // Code/Table 仅是交互容器；其文字由上面的 Text 使用真实颜色、位置绘制。
            _ => {}
        }
    }
    marks.finish(limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_render::Color;
    use winc_typeset::Span;

    fn key() -> Key {
        Key {
            width: 600.0,
            base: 16.0,
            text: Color::hex(0xffffff),
            background: Color::hex(0),
            images: 0,
            numbers: false,
            code_wrap: true,
            tall: 1000.0,
            bleed: (0.0, 0.0),
            headings: false,
        }
    }

    fn text(y: f32) -> Item {
        Item::Text {
            x: 12.0,
            baseline: y,
            text: "  a b中".into(),
            font: Font::mono(16.0),
            color: Color::hex(0x123456),
            span: Some(Span {
                start: 0,
                advances: Arc::from([4.0, 4.0, 7.0, 4.0, 9.0, 16.0]),
                source: None,
                jumps: None,
            }),
        }
    }

    #[test]
    fn true_advances_preserve_indentation_whitespace_and_color() {
        let block = LaidBlock::new(40.0, vec![text(20.0)], vec![], "".into(), 0, Box::default());
        let marks = summarize(&block, Kind::Code, key(), 64, |_, _| {
            panic!("已有字宽不应重测")
        });
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].rect.x, marks[0].rect.w), (20.0, 7.0));
        assert_eq!((marks[1].rect.x, marks[1].rect.w), (31.0, 25.0));
        assert!(
            marks
                .iter()
                .all(|m| m.color == Color::hex(0x123456) && m.kind == Kind::Code)
        );
    }

    #[test]
    fn code_and_table_containers_never_become_solid_blocks() {
        let rect = Rect::new(0.0, 0.0, 600.0, 500.0);
        let items = vec![
            Item::Code {
                rect,
                text: "code".into(),
                diagram: false,
                command: false,
                source: None,
                fold: None,
                chars: 0..4,
            },
            Item::Table {
                rect,
                align: None,
                caret_prefix: None,
                cols: Arc::from([]),
                rows: Arc::from([]),
                head: None,
            },
            Item::Fill {
                rect,
                color: Color::hex(0x222222),
                radius: 4.0,
            },
            text(20.0),
        ];
        let block = LaidBlock::new(500.0, items, vec![], "".into(), 0, Box::default());
        let marks = summarize(&block, Kind::Table, key(), 64, |_, _| 8.0);
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().all(|m| m.rect.h < 16.0 && !m.outline));
    }

    #[test]
    fn large_blocks_are_bounded_and_keep_the_end_of_their_content() {
        let items = (0..50000).map(|i| text(i as f32 * 24.0)).collect();
        let block = LaidBlock::new(1200000.0, items, vec![], "".into(), 0, Box::default());
        let marks = summarize(&block, Kind::Code, key(), 32, |_, _| 8.0);
        assert!(marks.len() <= 32);
        assert!(marks.first().unwrap().rect.y < 24.0);
        assert!(marks.last().unwrap().rect.y > 1199000.0);
    }
}
