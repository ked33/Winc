//! 排版缓存：段落、单元格（不含图片的行内文字）、代码行、测量宽度及有界的小公式，按内容和
//! 排版条件的哈希保存排版结果，跨次排版保留。
//!
//! 长列表、长表格、长代码块各是一个顶层块，修改一个字符即需重排整块；缓存使未修改的项、行和单元格
//! 直接移到新位置，只有修改处重新测量字宽、断行。[`Memo::prepare`] 的签名变化时全部失效；各顶层块
//! 记录其使用的条目（[`Memo::take_touched`]），修改前的旧结果由 [`Memo::sweep`] 清理。

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use cpui_render::{Rect, Stroke};
use winc_preview::markdown::Inline;

use super::math::MathBox;
use super::{Cx, Flow, Item, Para, Span};

/// 清理前允许保留的旧条目数（条）。
///
/// 缓存条目超过当前排版使用的条目数加上该值时清理。普通条目平均约 0.6 KB（观测值）；
/// 小公式输出较大，另由 math 模块限制条目数和每份绘制项数。
const SLACK: usize = 1024;
/// 排版缓存的总字节上限。
const BUDGET: usize = 32 << 20;
/// 单条排版结果的字节上限。
const PIECE_LIMIT: usize = 512 << 10;
/// 测量结果及散列表的预留字节。
const MEASURE_BYTES: usize = 64;

/// 跨次排版留着的排版缓存，见模块说明。
#[derive(Default)]
pub struct Memo {
    /// 排出这些结果时的条件签名。
    key: u64,
    /// 段落的排版结果。
    pub(crate) flows: HashMap<u64, Arc<Piece>>,
    /// 代码块每一行的排版结果，缓存键包含对应的词法着色范围。
    pub(crate) lines: HashMap<u64, Arc<Piece>>,
    /// 量出的（最长词宽，整段宽，最宽的不可拆分单元宽），都是逻辑像素。
    pub(crate) measures: HashMap<u64, (f32, f32, f32)>,
    /// 小公式的完整几何；按源码、字号、显示样式与颜色缓存，由 math 模块限制容量。
    pub(crate) math: HashMap<u64, Arc<MathBox>>,
    /// 段落和代码行的缓存占用。
    bytes: usize,
    /// 按插入顺序记录缓存项 `(0=flow, 1=line, 2=measure, key)`，用于超预算时增量淘汰。
    order: VecDeque<(u8, u64)>,
    /// 上次调用 [`Memo::take_touched`] 之后读取或写入的条目。
    touched: Vec<u64>,
    /// 当前排版中图片的逻辑边长上限。
    pub(crate) image_edge: Option<u16>,
}

impl Memo {
    fn reserve(&mut self, bytes: usize) -> bool {
        if bytes > PIECE_LIMIT {
            return false;
        }
        while self.bytes + self.measures.len() * MEASURE_BYTES + bytes > BUDGET {
            let Some((kind, key)) = self.order.pop_front() else {
                self.flows.clear();
                self.lines.clear();
                self.measures.clear();
                self.bytes = 0;
                break;
            };
            match kind {
                0 => {
                    if let Some(old) = self.flows.remove(&key) {
                        self.bytes -= old.bytes();
                    }
                }
                1 => {
                    if let Some(old) = self.lines.remove(&key) {
                        self.bytes -= old.bytes();
                    }
                }
                _ => {
                    self.measures.remove(&key);
                }
            }
        }
        true
    }

    /// 缓存一个段落或代码行，超过单条上限时只用于本次排版。
    pub(crate) fn remember(&mut self, key: u64, piece: &Arc<Piece>, line: bool) {
        let bytes = piece.bytes();
        if self.reserve(bytes) {
            let map = if line {
                &mut self.lines
            } else {
                &mut self.flows
            };
            if let Some(old) = map.insert(key, Arc::clone(piece)) {
                self.bytes -= old.bytes();
            } else {
                self.order.push_back((u8::from(line), key));
            }
            self.bytes += bytes;
        }
    }

    /// 限制图片的逻辑边长，在准备本次排版之后设置。
    pub fn limit_image_edge(&mut self, edge: u16) {
        self.image_edge = Some(edge.max(1));
    }

    /// 返回三项缓存的条目总数。
    pub fn len(&self) -> usize {
        self.flows.len() + self.lines.len() + self.measures.len() + self.math.len()
    }

    /// 是否没有任何缓存条目。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 开始一次排版，`key` 是排版条件的签名；签名与上次不同时清空缓存。
    pub fn prepare(&mut self, key: u64) {
        if key != self.key {
            *self = Memo {
                key,
                ..Memo::default()
            };
        }
    }

    /// 将已知的旧签名迁移到等价的新签名，返回是否保留了缓存。
    ///
    /// 调用方必须确认已有条目的度量和绘制结果不受变化影响，例如只替换无图片缓存的图片
    /// 任务代次。当前签名不是 `expected` 时清空并采用 `key`，不复用来源不明的条目。
    pub fn rebind_key(&mut self, expected: u64, key: u64) -> bool {
        if self.key == expected {
            self.key = key;
            true
        } else {
            *self = Memo {
                key,
                ..Memo::default()
            };
            false
        }
    }

    /// 记录读取或写入的条目 `key`。
    pub fn touch(&mut self, key: u64) {
        self.touched.push(key);
    }

    /// 返回上次调用之后读取或写入的条目（已去重）。
    ///
    /// 排版一个顶层块之前调用一次以清空记录，排版完成后再调用一次，得到该块使用的条目。
    pub fn take_touched(&mut self) -> Box<[u64]> {
        let mut keys = std::mem::take(&mut self.touched);
        keys.sort_unstable();
        keys.dedup();
        keys.into()
    }

    /// 完成一次排版后清理缓存：条目数比 `live` 多出 `SLACK` 条以上时，只保留 `live` 中的条目。
    ///
    /// `live` 是当前排版使用的条目（各顶层块的 [`Memo::take_touched`]），多出的都是修改前的旧结果。
    /// 旧结果累积到上限才清理，每次输入无需逐条检查。
    pub fn sweep<'a>(&mut self, live: impl Iterator<Item = &'a [u64]> + Clone) {
        let count: usize = live.clone().map(<[u64]>::len).sum();
        if self.len() <= count * 2 + SLACK {
            return;
        }
        self.keep_only(live);
    }

    /// 只保留 `live` 中的条目，释放其余条目占用的内存。
    pub fn keep_only<'a>(&mut self, live: impl Iterator<Item = &'a [u64]>) {
        let live: HashSet<u64> = live.flatten().copied().collect();
        self.flows.retain(|k, _| live.contains(k));
        self.lines.retain(|k, _| live.contains(k));
        self.measures.retain(|k, _| live.contains(k));
        self.math.retain(|k, _| live.contains(k));
        self.order.retain(|(_, k)| live.contains(k));
        self.bytes = self
            .flows
            .values()
            .chain(self.lines.values())
            .map(|p| p.bytes())
            .sum();
        self.flows.shrink_to_fit();
        self.lines.shrink_to_fit();
        self.measures.shrink_to_fit();
        self.math.shrink_to_fit();
    }
}

/// 单独排好的一段：坐标从 0 起，文字的位置从块文字的第 0 个字符起。
pub struct Piece {
    items: Vec<Item>,
    text: String,
    chars: usize,
    /// 这段的高度（逻辑像素）。
    pub(crate) height: f32,
    /// 第一行的基线（逻辑像素，从这段的顶部算起）；没有文字时为 `None`。
    pub(crate) first_baseline: Option<f32>,
    /// 排这段时它在原文中的位置（相对顶层块）；移动到其他位置时，文字的原文位置按差值平移。
    pub(crate) source: u32,
}

impl Piece {
    /// 共享的段落文字与块文字分别计量，其他共享数据按每次引用计量。
    fn bytes(&self) -> usize {
        size_of::<Self>()
            + 80
            + 2 * self.text.capacity()
            + self.items.capacity() * (size_of::<Item>() + 64)
            + self
                .items
                .iter()
                .map(|item| match item {
                    Item::Text { text, span, .. } => {
                        text.len()
                            + span.as_ref().map_or(0, |s| {
                                size_of_val(s.advances.as_ref())
                                    + s.jumps.as_deref().map_or(0, size_of_val)
                            })
                    }
                    Item::Link {
                        url, text, title, ..
                    } => {
                        url.len()
                            + text.as_deref().map_or(0, str::len)
                            + title.as_deref().map_or(0, str::len)
                    }
                    Item::Image { path, title, .. } => {
                        path.capacity() + title.as_deref().map_or(0, str::len)
                    }
                    Item::Code { text, .. } => text.len(),
                    Item::Table { cols, rows, .. } => {
                        size_of_val(cols.as_ref()) + size_of_val(rows.as_ref())
                    }
                    Item::Path { strokes, .. } => size_of_val(strokes.as_ref()),
                    Item::Polygon { points, .. } => size_of_val(points.as_ref()),
                    _ => 0,
                })
                .sum::<usize>()
    }
}

/// 用 `f` 写入的内容算出一个哈希值。
pub fn key(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut hasher = DefaultHasher::new();
    f(&mut hasher);
    hasher.finish()
}

impl Para {
    fn hash_into(&self, h: &mut DefaultHasher) {
        let c = self.color;
        for v in [self.size, self.line, c.r, c.g, c.b, c.a] {
            v.to_bits().hash(h);
        }
        self.bold.hash(h);
        self.align.hash(h);
    }
}

impl Item {
    /// 挪到 `(dx, dy)`，文字的位置往后挪 `dc` 个字符。
    pub(crate) fn moved(&self, dx: f32, dy: f32, dc: usize) -> Item {
        let rect = |r: &Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        match self {
            Item::Text {
                x,
                baseline,
                text,
                font,
                color,
                span,
            } => Item::Text {
                x: x + dx,
                baseline: baseline + dy,
                text: text.clone(),
                font: *font,
                color: *color,
                span: span.as_ref().map(|s| Span {
                    start: s.start + dc,
                    advances: Arc::clone(&s.advances),
                    source: s.source,
                    jumps: s.jumps.clone(),
                }),
            },
            Item::Fill {
                rect: r,
                color,
                radius,
            } => Item::Fill {
                rect: rect(r),
                color: *color,
                radius: *radius,
            },
            Item::Corners {
                rect: r,
                color,
                radii,
            } => Item::Corners {
                rect: rect(r),
                color: *color,
                radii: *radii,
            },
            Item::Highlight { x, y, color, radii } => Item::Highlight {
                x: (x.start + dx)..(x.end + dx),
                y: (y.start + dy)..(y.end + dy),
                color: *color,
                radii: *radii,
            },
            Item::Image {
                rect: r,
                path,
                at,
                source_end,
                caret,
                title,
            } => Item::Image {
                rect: rect(r),
                path: path.clone(),
                at: at.map(|(c, s)| (c + dc, s)),
                source_end: *source_end,
                caret: (caret.0 + dy, caret.1),
                title: title.clone(),
            },
            Item::Link {
                occurrence,
                rect: r,
                url,
                text,
                title,
            } => Item::Link {
                occurrence: *occurrence,
                rect: rect(r),
                url: Arc::clone(url),
                text: text.clone(),
                title: title.clone(),
            },
            Item::Spot { rect: r, at } => Item::Spot {
                rect: rect(r),
                at: (at.0 + dc, at.1),
            },
            Item::Check {
                rect: r,
                checked,
                source,
            } => Item::Check {
                rect: rect(r),
                checked: *checked,
                source: *source,
            },
            Item::Table {
                rect: r,
                align,
                caret_prefix,
                cols,
                rows,
                head,
            } => Item::Table {
                rect: rect(r),
                align: *align,
                caret_prefix: *caret_prefix,
                cols: Arc::clone(cols),
                rows: Arc::clone(rows),
                head: head.clone(),
            },
            Item::Code {
                rect: r,
                text,
                chars,
                diagram,
                command,
                source,
                fold,
            } => Item::Code {
                rect: rect(r),
                text: Arc::clone(text),
                chars: if chars.is_empty() {
                    0..0
                } else {
                    chars.start + dc..chars.end + dc
                },
                diagram: *diagram,
                command: *command,
                source: *source,
                fold: *fold,
            },
            Item::Path {
                rect: r,
                strokes,
                width,
                color,
            } => Item::Path {
                rect: rect(r),
                strokes: strokes.iter().map(|&s| shift(s, dx, dy)).collect(),
                width: *width,
                color: *color,
            },
            Item::Polygon {
                rect: r,
                points,
                color,
            } => Item::Polygon {
                rect: rect(r),
                points: points.iter().map(|&(x, y)| (x + dx, y + dy)).collect(),
                color: *color,
            },
        }
    }
}

/// 线 `s` 挪 `(dx, dy)`。
pub fn shift(s: Stroke, dx: f32, dy: f32) -> Stroke {
    match s {
        Stroke::Line(ax, ay, bx, by) => Stroke::Line(ax + dx, ay + dy, bx + dx, by + dy),
        Stroke::Circle(cx, cy, r) => Stroke::Circle(cx + dx, cy + dy, r),
        Stroke::Arc(cx, cy, r, from, to) => Stroke::Arc(cx + dx, cy + dy, r, from, to),
        // 排版只产生上面三种线。
        other => other,
    }
}

impl Cx<'_, '_> {
    /// 单独排一段：`f` 往空的项表、空的块文字里排，坐标从 0 起。
    pub(crate) fn isolated(&mut self, f: impl FnOnce(&mut Self, &mut Vec<Item>) -> Flow) -> Piece {
        let text = std::mem::take(&mut self.text);
        let chars = std::mem::replace(&mut self.chars, 0);
        let mut items = Vec::new();
        let flow = f(self, &mut items);
        Piece {
            items,
            text: std::mem::replace(&mut self.text, text),
            chars: std::mem::replace(&mut self.chars, chars),
            height: flow.height,
            first_baseline: flow.first_baseline,
            source: 0,
        }
    }

    /// 把单独排好的 `piece` 放到 `(x, y)`，文字接在块文字后面；它现在在原文中的位置是
    /// `source`（相对顶层块）。
    pub(crate) fn paste(
        &mut self,
        piece: &Piece,
        x: f32,
        y: f32,
        source: u32,
        out: &mut Vec<Item>,
    ) {
        let dc = self.chars;
        let ds = i64::from(source) - i64::from(piece.source);
        let item_base = u32::try_from(out.len()).unwrap_or(u32::MAX);
        let base = out.len();
        out.extend(piece.items.iter().map(|item| {
            let mut item = item.moved(x, y, dc);
            let shifted = |s: u32| u32::try_from(i64::from(s) + ds).unwrap_or(0);
            match &mut item {
                Item::Link { occurrence, .. } => *occurrence += base,
                Item::Text {
                    span: Some(span), ..
                } if ds != 0 => span.source = span.source.map(shifted),
                Item::Spot { at, .. } if ds != 0 => {
                    at.1 = shifted(at.1);
                }
                Item::Image {
                    at: Some(at),
                    source_end,
                    ..
                } if ds != 0 => {
                    at.1 = shifted(at.1);
                    *source_end = source_end.map(shifted);
                }
                Item::Table {
                    head: Some(head), ..
                } => {
                    head.start = head.start.saturating_add(item_base);
                    head.end = head.end.saturating_add(item_base);
                }
                _ => {}
            }
            item
        }));
        self.text.push_str(&piece.text);
        self.chars += piece.chars;
    }

    /// 排一段行内文字：左上角在 `(x, y)`（逻辑像素），最宽 `width`（逻辑像素）。
    ///
    /// 没有图片的按内容缓存：图片的大小会变，带图片的每次重新排。
    pub(crate) fn flow(
        &mut self,
        inline: &Inline,
        x: f32,
        y: f32,
        width: f32,
        para: Para,
        out: &mut Vec<Item>,
    ) -> Flow {
        if !inline.images.is_empty() {
            return self.flow_at(inline, x, y, width, para, out);
        }
        let key = key(|h| {
            inline.hash(h);
            width.to_bits().hash(h);
            para.hash_into(h);
        });
        let source = u32::try_from(inline.source).unwrap_or(0);
        self.memo.touch(key);
        let piece = match self.memo.flows.get(&key) {
            Some(piece) => Arc::clone(piece),
            None => {
                let mut piece =
                    self.isolated(|cx, out| cx.flow_at(inline, 0.0, 0.0, width, para, out));
                piece.source = source;
                let piece = Arc::new(piece);
                self.memo.remember(key, &piece, false);
                piece
            }
        };
        self.paste(&piece, x, y, source, out);
        Flow {
            height: piece.height,
            first_baseline: piece.first_baseline.map(|b| b + y),
        }
    }

    /// 量一段行内文字（见 [`Cx::measure_raw`]），没有图片的按内容缓存。
    pub(crate) fn measure(&mut self, inline: &Inline, para: Para) -> (f32, f32, f32) {
        if !inline.images.is_empty() {
            return self.measure_raw(inline, para);
        }
        let key = key(|h| {
            inline.hash(h);
            para.hash_into(h);
        });
        self.memo.touch(key);
        if let Some(&hit) = self.memo.measures.get(&key) {
            return hit;
        }
        let measured = self.measure_raw(inline, para);
        if self.memo.reserve(MEASURE_BYTES) && self.memo.measures.insert(key, measured).is_none() {
            self.memo.order.push_back((2, key));
        }
        measured
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rebind_tests {
    use super::*;

    fn populated(key: u64) -> (Memo, Arc<Piece>) {
        let piece = Arc::new(Piece {
            items: Vec::new(),
            text: "cached".into(),
            chars: 6,
            height: 12.0,
            first_baseline: Some(9.0),
            source: 7,
        });
        let mut memo = Memo::default();
        memo.prepare(key);
        memo.flows.insert(11, Arc::clone(&piece));
        memo.lines.insert(12, Arc::clone(&piece));
        memo.measures.insert(13, (8.0, 40.0, 8.0));
        memo.math.insert(14, Arc::new(MathBox::default()));
        memo.touch(11);
        (memo, piece)
    }

    #[test]
    fn next_layout_keeps_all_entries_after_equivalent_rebind() {
        let (mut memo, piece) = populated(10);
        assert!(memo.rebind_key(10, 20));
        memo.prepare(20);
        assert_eq!(memo.len(), 4);
        assert!(Arc::ptr_eq(&memo.flows[&11], &piece));
        assert!(Arc::ptr_eq(&memo.lines[&12], &piece));
        assert_eq!(memo.measures[&13], (8.0, 40.0, 8.0));
        assert!(memo.math.contains_key(&14));
        assert_eq!(&*memo.take_touched(), &[11]);
    }

    #[test]
    fn wrong_old_signature_drops_entries_even_if_new_signature_matches() {
        for current in [20, 30] {
            let (mut memo, piece) = populated(current);
            assert!(!memo.rebind_key(10, 20));
            memo.prepare(20);
            assert!(memo.is_empty());
            assert!(memo.take_touched().is_empty());
            assert_eq!(Arc::strong_count(&piece), 1);
        }
    }

    #[test]
    fn changed_layout_conditions_still_clear_rebound_entries() {
        let (mut memo, piece) = populated(10);
        assert!(memo.rebind_key(10, 20));
        memo.prepare(30);
        assert!(memo.is_empty());
        assert!(memo.take_touched().is_empty());
        assert_eq!(Arc::strong_count(&piece), 1);
    }
}
