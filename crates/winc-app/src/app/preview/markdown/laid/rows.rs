//! 列选择与上下添加光标使用的显示行。坐标相对正文左上角，纵坐标包含顶部留白。
//! 只读取相交的绘制项，同一基线上的不同单元格各自保留可编辑边界。

use super::{Item, Laid, Span, line_box};

struct Run<'a> {
    x: f32,
    right: f32,
    start: usize,
    span: &'a Span,
    text: &'a str,
}

impl Run<'_> {
    fn source(&self, at: usize) -> usize {
        self.start + self.span.source_of(self.text, at).expect("已过滤生成文字")
    }

    fn at(&self, x: f32) -> usize {
        let mut pen = self.x;
        let mut at = 0;
        for cluster in winc_core::movement::graphemes(self.text) {
            let next = (at + cluster.chars().count()).min(self.span.advances.len());
            let width: f32 = self.span.advances[at..next].iter().sum();
            if x < pen + width / 2.0 {
                break;
            }
            at = next;
            pen += width;
        }
        self.source(at)
    }
}

/// 一行正文或一个单元格内的一行，行内可能有字号和样式不同的多段文字。
pub(crate) struct Row<'a> {
    pub(crate) y: f32,
    baseline: f32,
    cell: Option<(f32, f32)>,
    runs: Vec<Run<'a>>,
}

impl Row<'_> {
    /// 横向与矩形相交的单元格。普通短行即使位于矩形左侧也保留行尾光标。
    pub(crate) fn intersects(&self, a: f32, b: f32) -> bool {
        self.cell.is_none_or(|(left, right)| {
            if a == b {
                left <= a && a < right
            } else {
                a.min(b) < right && a.max(b) > left
            }
        })
    }

    /// 点到这一行的距离。相同高度优先同一单元格。
    pub(crate) fn distance(&self, (x, y): (f32, f32)) -> f32 {
        let dx = self.cell.map_or(0.0, |(l, r)| (l - x).max(x - r).max(0.0));
        (self.y - y).abs() + dx
    }

    /// 离横坐标最近的字缝及它是否是行尾。选区左端优先取右侧文字，跳过隐藏标记。
    pub(crate) fn at(&self, x: f32, left: bool) -> (usize, bool) {
        let mut index = self
            .runs
            .partition_point(|r| r.right < x || (left && r.right == x));
        index = index.min(self.runs.len() - 1);
        if index > 0 && x - self.runs[index - 1].right < self.runs[index].x - x {
            index -= 1;
        }
        let run = &self.runs[index];
        let source = run.at(x);
        let end = index + 1 == self.runs.len() && source == run.source(run.span.advances.len());
        (source, end)
    }

    /// 键盘扩列沿字素边界前进。行外的虚拟列按半个正文字号移动。
    pub(crate) fn step_x(&self, x: f32, right: bool, unit: f32) -> f32 {
        let mut previous = None;
        for run in &self.runs {
            let mut pen = run.x;
            let mut at = 0;
            for cluster in winc_core::movement::graphemes(run.text) {
                if right && pen > x + 0.1 {
                    return pen;
                }
                if !right && pen < x - 0.1 {
                    previous = Some(pen);
                }
                let next = (at + cluster.chars().count()).min(run.span.advances.len());
                pen += run.span.advances[at..next].iter().sum::<f32>();
                at = next;
            }
            if right && pen > x + 0.1 {
                return pen;
            }
            if !right && pen < x - 0.1 {
                previous = Some(pen);
            }
        }
        previous.unwrap_or(if right { x + unit } else { (x - unit).max(0.0) })
    }
}

impl Laid {
    /// 取相交的文字行。折叠块和目录没有可选正文，尚未排好的块不能猜测字节位置。
    pub(crate) fn text_rows(&self, from: f32, to: f32) -> Option<Vec<Row<'_>>> {
        let (from, to) = (from.min(to) - self.pad, from.max(to) - self.pad);
        let mut rows: Vec<Row<'_>> = Vec::new();
        let mut shown = Vec::new();
        for i in self.blocks_in(from, to + 1.0) {
            if self.progress.hidden[i] || self.toc.binary_search_by_key(&i, |t| t.block).is_ok() {
                continue;
            }
            if !self.drag_geometry(i) {
                return None;
            }
            let block = &self.blocks[i].block;
            let top = self.tops[i];
            block.visible(from - top, to - top, &mut shown);
            let mut runs = Vec::new();
            for &k in &shown {
                let k = k as usize;
                let Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    span: Some(span),
                    ..
                } = &block.items[k]
                else {
                    continue;
                };
                if span.source.is_none() {
                    continue;
                }
                let (off, strip) = self.shift(i, k);
                let cell = block.tables.iter().find_map(|&table| {
                    let Item::Table { rect, cols, .. } = &block.items[table as usize] else {
                        return None;
                    };
                    if !rect.contains(*x, *baseline) {
                        return None;
                    }
                    let mut left = rect.x;
                    for &width in cols.iter() {
                        let right = left + width;
                        if *x < right {
                            let (a, b) = (left - off, right - off);
                            return Some(strip.map_or((a, b), |s| (a.max(s.x), b.min(s.right()))));
                        }
                        left = right;
                    }
                    None
                });
                if cell.is_some_and(|(l, r)| l >= r) {
                    continue;
                }
                let x = *x - off;
                let run = Run {
                    x,
                    right: x + span.advances.iter().sum::<f32>(),
                    start: self.ranges[i].start,
                    span,
                    text,
                };
                runs.push((*baseline, font.size, cell, run));
            }
            runs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.3.x.total_cmp(&b.3.x)));
            for (baseline, size, cell, run) in runs {
                let baseline = top + self.pad + baseline;
                if let Some(last) = rows.last_mut()
                    && (last.baseline - baseline).abs() < 0.5
                    && last.cell == cell
                {
                    last.runs.push(run);
                } else {
                    let (y, h) = line_box(baseline, size);
                    rows.push(Row {
                        y: y + h / 2.0,
                        baseline,
                        cell,
                        runs: vec![run],
                    });
                }
            }
        }
        Some(rows)
    }
}
