//! 生成目录的逐项排版：完整文字常驻，屏外条目只保留估计或已测高度。

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Instant;

use super::*;
use winc_preview::markdown::syntax::CONTENTS;

/// 小目录继续使用普通列表排版，避免为短文档建立额外索引。
const VIRTUAL_MIN: usize = 128;
/// 视口两侧的预取区上限（逻辑像素）。
const OVERSCAN: f32 = 1200.0;

/// 大型生成目录的条目索引及有限范围的文字布局。
///
/// 只接受生成目录的无序列表结构，不能用于普通可编辑列表。调用方仍保留原始顶层块及其
/// 源文档范围；宽度、字号、字体、配色或目录内容变化后重新创建此对象。
pub struct VirtualToc {
    rows: Vec<TocRow>,
    heights: Heights,
    text: Box<str>,
    chars: usize,
    width: f32,
    base: f32,
    cached: BTreeMap<usize, RowLayout>,
}

struct TocRow {
    inline: Inline,
    depth: usize,
    start: usize,
    height: f32,
}

struct RowLayout {
    items: Vec<Item>,
}

impl VirtualToc {
    /// 为超过阈值的生成目录建立文字与估高索引；不调用字体测量或生成绘制项。
    pub fn new(block: &Block, width: f32, base: f32) -> Option<Self> {
        if !width.is_finite() || !base.is_finite() || width <= 0.0 || base <= 0.0 {
            return None;
        }
        let mut rows = Vec::new();
        collect(block, 0, &mut rows)?;
        if rows.len() <= VIRTUAL_MIN {
            return None;
        }
        let mut text = String::new();
        let mut chars = 0;
        let gap = base * LIST_GAP;
        for row in &mut rows {
            row.start = chars;
            // 与普通文字流一致，制表符显示成空格；保留自动折行处的逻辑空格，使复制和
            // 查找的字符位置不随条目是否已排版而改变。
            row.inline.text = row.inline.text.replace('\t', " ");
            let title = &row.inline.text;
            text.push_str(title);
            chars += title.chars().count();
            if !title.ends_with('\n') {
                text.push('\n');
                chars += 1;
            }
            let room = (width - base * 2.0 * (row.depth + 1) as f32).max(base);
            row.height = estimate(title, room, base);
        }
        let heights = Heights::new(rows.iter().map(|row| row.height + gap));
        Some(Self {
            rows,
            heights,
            text: text.into_boxed_str(),
            chars,
            width,
            base,
            cached: BTreeMap::new(),
        })
    }

    /// 目录的当前总高度，包括尚未测量条目的估计高度。
    pub fn height(&self) -> f32 {
        (self.heights.sum(self.rows.len()) as f32 - self.base * LIST_GAP).max(0.0)
    }

    /// 不含绘制项的占位；全文逻辑文字和字符偏移已经有效。
    pub fn placeholder(&self) -> LaidBlock {
        let mut laid = LaidBlock::new(
            self.height(),
            Vec::new(),
            Vec::new(),
            self.text.clone(),
            self.chars,
            Box::default(),
        );
        laid.virtualized = true;
        laid
    }

    /// 当前条目工作集的快照；文字包含整份目录，绘制项只包含缓存窗口。
    pub fn snapshot(&self) -> LaidBlock {
        let items = self
            .cached
            .iter()
            .flat_map(|(&i, row)| {
                let top = self.heights.sum(i) as f32;
                let start = self.rows[i].start;
                row.items
                    .iter()
                    .map(move |item| item.moved(0.0, top, start))
            })
            .collect();
        let mut laid = LaidBlock::new(
            self.height(),
            items,
            Vec::new(),
            self.text.clone(),
            self.chars,
            Box::default(),
        );
        laid.virtualized = true;
        laid
    }

    /// 视口及预取区内是否还有条目需要精排；远处条目不会触发持续续帧。
    ///
    /// `rows` 是相对目录顶边的可见范围，不需要调用方追加预取区。
    pub fn needs(&self, rows: (f32, f32)) -> bool {
        self.window(rows, true)
            .is_some_and(|mut range| range.any(|i| !self.cached.contains_key(&i)))
    }

    /// 优先排版可见条目，然后预取相邻条目；到达预算后返回当前可交互快照。
    ///
    /// 每次至少推进一个需要的条目；单个标题的排版不可中断。高度更新后重新选择可见范围，
    /// 防止估高变化留下不会继续补排的空白。调用方据 [`Self::needs`] 决定是否请求下一帧。
    pub fn update(
        &mut self,
        cx: &mut Cx<'_, '_>,
        env: Env,
        rows: (f32, f32),
        deadline: Instant,
    ) -> LaidBlock {
        let mut worked = false;
        loop {
            if worked && Instant::now() >= deadline {
                break;
            }
            let missing = |mut range: Range<usize>| range.find(|i| !self.cached.contains_key(i));
            let next = self
                .window(rows, false)
                .and_then(missing)
                .or_else(|| self.window(rows, true).and_then(missing));
            let Some(i) = next else { break };
            let (layout, height) = shape(cx, &self.rows[i], self.width, env);
            let height = height.max(self.base * 1.5);
            let difference = f64::from(height) - f64::from(self.rows[i].height);
            self.rows[i].height = height;
            self.heights.add(i, difference);
            self.cached.insert(i, layout);
            worked = true;
        }
        match self.window(rows, true) {
            Some(range) => self.cached.retain(|i, _| range.contains(i)),
            None => self.cached.clear(),
        }
        self.snapshot()
    }

    /// 字符偏移的显示行顶部；未排版条目返回其估计顶部，供跳转后补排。
    ///
    /// 条目起点始终返回条目顶部，与 [`Self::offset_at_y`] 的阅读锚点保持一致。
    pub fn offset_top(&self, offset: usize) -> f32 {
        let row = self
            .rows
            .partition_point(|row| row.start <= offset)
            .saturating_sub(1);
        let top = self.heights.sum(row) as f32;
        let local = offset.saturating_sub(self.rows[row].start);
        if local == 0 {
            return top;
        }
        self.cached
            .get(&row)
            .and_then(|layout| {
                layout.items.iter().find_map(|item| match item {
                    Item::Text {
                        baseline,
                        font,
                        span: Some(span),
                        ..
                    } if (span.start..span.start + span.advances.len()).contains(&local) => {
                        Some(top + (baseline - font.size * 1.05).max(0.0))
                    }
                    _ => None,
                })
            })
            .unwrap_or(top)
    }

    /// 高度所在条目的逻辑字符起点，与 [`Self::offset_top`] 配对保持阅读锚点。
    pub fn offset_at_y(&self, y: f32) -> usize {
        self.rows[self.row_at(y)].start
    }

    /// 高度所在条目是否已有完整可交互的文字布局。
    pub fn ready_at(&self, y: f32) -> bool {
        y.is_finite() && y >= 0.0 && y < self.height() && self.cached.contains_key(&self.row_at(y))
    }

    /// 释放条目绘制项，保留完整文字与已经测得的高度，供远处目录或后台标签使用。
    pub fn clear_items(&mut self) {
        self.cached.clear();
    }

    fn row_at(&self, y: f32) -> usize {
        let row = self
            .heights
            .at(f64::from(y.max(0.0)))
            .min(self.rows.len() - 1);
        // 布局坐标为 f32，索引累加使用 f64；回查刚返回的条目顶边时，不能因向下舍入
        // 误判为前一项，导致阅读锚点在反复补排时漂移。
        if row + 1 < self.rows.len() && self.heights.sum(row + 1) as f32 <= y {
            row + 1
        } else {
            row
        }
    }

    fn window(&self, (from, to): (f32, f32), prefetch: bool) -> Option<Range<usize>> {
        let height = self.height();
        if !from.is_finite() || !to.is_finite() || from >= to || to <= 0.0 || from >= height {
            return None;
        }
        let extra = if prefetch {
            (to - from).clamp(self.base * 8.0, OVERSCAN.max(self.base * 8.0))
        } else {
            0.0
        };
        let first = self.row_at((from - extra).max(0.0));
        let last = self.row_at((to + extra).min(height));
        Some(first..last + 1)
    }
}

fn collect(block: &Block, depth: usize, out: &mut Vec<TocRow>) -> Option<()> {
    let Block::List(None, items) = block else {
        return None;
    };
    if depth >= 6 {
        return None;
    }
    for item in items {
        if item.task.is_some() || item.bare || !(1..=2).contains(&item.blocks.len()) {
            return None;
        }
        let Block::Paragraph(inline) = &item.blocks[0] else {
            return None;
        };
        if inline.text.trim().is_empty()
            || inline.text.contains(winc_preview::markdown::IMAGE_MARK)
            || !inline.images.is_empty()
            || !inline.ids.is_empty()
            || inline.map != SourceMap::default()
            || inline.align != Align::None
            || !matches!(&inline.links[..], [link] if link.starts_with(CONTENTS))
            || inline
                .runs()
                .any(|(_, style)| style.flags != 0 || style.link != 1)
        {
            return None;
        }
        out.push(TocRow {
            inline: inline.clone(),
            depth,
            start: 0,
            height: 0.0,
        });
        if let Some(nested) = item.blocks.get(1) {
            collect(nested, depth + 1, out)?;
        }
    }
    Some(())
}

fn estimate(text: &str, width: f32, base: f32) -> f32 {
    text.split('\n')
        .map(|line| {
            let units: f32 = line
                .chars()
                .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
                .sum();
            (units * base / width).ceil().max(1.0) * base * 1.5
        })
        .sum()
}

fn shape(cx: &mut Cx<'_, '_>, row: &TocRow, width: f32, env: Env) -> (RowLayout, f32) {
    let previous_text = std::mem::take(&mut cx.text);
    let previous_chars = std::mem::take(&mut cx.chars);
    let raw = cx.raw.take();
    let cell = cx.cell.take();
    let mut items = Vec::new();
    let x = cx.base * 2.0 * (row.depth + 1) as f32;
    let para = cx.body_para(env);
    // 此缓存由目录本身按条目保留，不在全局 Memo 中留下所有曾滚过的目录项。
    let flow = cx.flow_at(&row.inline, x, 0.0, (width - x).max(1.0), para, &mut items);
    let right = x - cx.base * LIST_MARKER_GAP;
    let left = cx.number_marker_x("1.", right)
        + cx.frame
            .glyph_left_bearing(Font::new(cx.prose, cx.base), '1');
    cx.bullet(
        left,
        0.0,
        flow.first_baseline,
        Env {
            depth: env.depth + row.depth,
            ..env
        },
        &mut items,
    );
    // 自动折行可能跳过空格；将显示片段定位到完整标题，而非使用已经压缩的 flow 字符偏移。
    let (mut byte, mut chars) = (0, 0);
    for item in &mut items {
        if let Item::Text {
            text,
            span: Some(span),
            ..
        } = item
            && let Some(next) = row.inline.text[byte..].find(text.as_ref())
        {
            chars += row.inline.text[byte..byte + next].chars().count();
            span.start = chars;
            span.source = None;
            span.jumps = None;
            chars += text.chars().count();
            byte += next + text.len();
        }
    }
    cx.text = previous_text;
    cx.chars = previous_chars;
    cx.raw = raw;
    cx.cell = cell;
    (RowLayout { items }, flow.height)
}

/// 前缀高度索引；校正一个条目不会逐项更新后面的目录坐标。
struct Heights {
    tree: Vec<f64>,
}

impl Heights {
    fn new(values: impl Iterator<Item = f32>) -> Self {
        let mut tree = vec![0.0];
        tree.extend(values.map(f64::from));
        for i in 1..tree.len() {
            let next = i + (i & i.wrapping_neg());
            if next < tree.len() {
                let value = tree[i];
                tree[next] += value;
            }
        }
        Self { tree }
    }

    fn sum(&self, mut end: usize) -> f64 {
        let mut total = 0.0;
        while end > 0 {
            total += self.tree[end];
            end &= end - 1;
        }
        total
    }

    fn add(&mut self, index: usize, difference: f64) {
        let mut i = index + 1;
        while i < self.tree.len() {
            self.tree[i] += difference;
            i += i & i.wrapping_neg();
        }
    }

    fn at(&self, mut y: f64) -> usize {
        let mut index = 0;
        let mut step = self.tree.len().next_power_of_two() >> 1;
        while step != 0 {
            let next = index + step;
            if next < self.tree.len() && self.tree[next] <= y {
                index = next;
                y -= self.tree[next];
            }
            step >>= 1;
        }
        index
    }
}

#[cfg(test)]
mod tests;
