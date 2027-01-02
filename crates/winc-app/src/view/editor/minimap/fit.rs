//! 全篇概览：按输出像素行聚合，有界取样，分帧生成透明位图；滚动只合成缓存。

use std::time::{Duration, Instant};

use super::*;
use crate::theme::MINIMAP_ROW;
use winc_editor::{Document, DocumentId};

const CELL: f32 = 0.75;
const STROKE: f32 = 1.5;
const OPACITY: f32 = 0.75;
const COMMENT_OPACITY: f32 = 0.4;

// 单个像素行至多读四个代表行；普通文档覆盖全部行，极长文档均匀取样且包含首尾。
const SAMPLES: usize = 4;
const SLICE: Duration = Duration::from_millis(2);
const ROWS_PER_SLICE: usize = 64;
const WIDTH_MAX: usize = 128;
const HEIGHT_MAX: usize = 2048;

const KINDS: [TokenKind; 23] = [
    TokenKind::Text,
    TokenKind::Keyword,
    TokenKind::Builtin,
    TokenKind::Type,
    TokenKind::String,
    TokenKind::Escape,
    TokenKind::Interpolation,
    TokenKind::Number,
    TokenKind::Comment,
    TokenKind::Function,
    TokenKind::Decorator,
    TokenKind::Property,
    TokenKind::Variable,
    TokenKind::Tag,
    TokenKind::Attribute,
    TokenKind::Heading,
    TokenKind::Emphasis,
    TokenKind::Strong,
    TokenKind::Link,
    TokenKind::Inserted,
    TokenKind::Deleted,
    TokenKind::Warning,
    TokenKind::Separator,
];

#[derive(Clone, Copy, PartialEq)]
struct Key {
    document: DocumentId,
    revision: u64,
    mapping: u64,
    language: &'static str,
    syntax: u64,
    lines: usize,
    rows: usize,
    tab: usize,
    width: f32,
    height: f32,
    colors: [Color; 23],
}

/// 上一次完成的图保留原尺寸，插入和删除行时不会把旧图拉伸到新的高度。
#[derive(Default)]
struct Image {
    width: usize,
    height: usize,
    logical_height: f32,
    rgba: Vec<u8>,
}

/// 每个窗格只保留当前文档的完整图和一个可复用的更新缓冲区。
pub(super) struct Overview {
    key: Key,
    width: usize,
    height: usize,
    front: Image,
    /// 从 `dirty.start` 开始连续写入。完成后局部覆盖，整图则交换缓冲区。
    rgba: Vec<u8>,
    dirty: Range<usize>,
    next: usize,
    /// 回头补画时，跳过本次改动之后已经完成的连续区间。
    reuse: Range<usize>,
    last_row: Option<usize>,
    sample: Vec<u8>,
    sums: Vec<[u32; 4]>,
    chars: Vec<char>,
    tokens: Vec<Token>,
    #[cfg(test)]
    builds: usize,
}

impl Overview {
    #[cfg(test)]
    pub(super) fn stats(&self) -> (usize, bool) {
        (self.builds, self.next == self.dirty.end)
    }

    fn new(key: Key) -> Self {
        let width = (key.width.ceil() as usize).clamp(1, WIDTH_MAX);
        let height = (key.height.ceil() as usize).clamp(1, HEIGHT_MAX);
        Self {
            key,
            width,
            height,
            front: Image::default(),
            rgba: vec![0; width * height * 4],
            dirty: 0..height,
            next: 0,
            reuse: 0..0,
            last_row: None,
            sample: vec![0; width * 4],
            sums: vec![[0; 4]; width],
            chars: Vec::new(),
            tokens: Vec::new(),
            #[cfg(test)]
            builds: 1,
        }
    }

    /// 只有行映射、配色等都没变且能确认高亮影响范围时，才沿用改动范围外的像素。
    fn edited_pixels(&self, key: &Key, doc: &Document) -> Option<Range<usize>> {
        let mut previous = self.key;
        previous.revision = previous.revision.checked_add(1)?;
        if previous != *key {
            return None;
        }
        let edit = doc.byte_span_since(self.key.revision)?;
        let rope = doc.text().rope()?;
        let first = rope.try_byte_to_line(edit.new.start).ok()?;
        let last = rope.try_byte_to_line(edit.new.end).ok()?;
        let lines = doc.highlighter.repaired_lines(first..last + 1)?;
        let start = doc.row_of(lines.start);
        let end = doc.row_of(lines.end - 1) + doc.rows_of(lines.end - 1);
        Some(pixel_rows(start..end.min(key.rows), key.rows, self.height))
    }

    fn reset(&mut self, key: Key, doc: &Document) {
        let edited = self.edited_pixels(&key, doc);
        if self.key.document != key.document {
            // 同一窗格切换文档时，连尚未画完的首帧也不能带入新文档。
            self.front.rgba.clear();
            self.rgba.clear();
        }
        self.key = key;
        self.width = (key.width.ceil() as usize).clamp(1, WIDTH_MAX);
        self.height = (key.height.ceil() as usize).clamp(1, HEIGHT_MAX);
        self.reuse = 0..0;
        if let Some(rows) = edited {
            if self.next == self.dirty.end {
                self.next = rows.start;
                self.dirty = rows;
            } else {
                // 在文档开头连续输入也能推进后面的绘制。缓冲区起点前移时，原偏移失效。
                if rows.start >= self.dirty.start && rows.end < self.next {
                    self.reuse = rows.end..self.next;
                }
                self.dirty.start = self.dirty.start.min(rows.start);
                self.dirty.end = self.dirty.end.max(rows.end);
                self.next = self.next.min(rows.start);
            }
        } else {
            self.dirty = 0..self.height;
            self.next = 0;
        }
        self.rgba.resize(self.width * self.dirty.len() * 4, 0);
        self.sample.resize(self.width * 4, 0);
        self.sums.resize(self.width, [0; 4]);
        self.last_row = None;
        #[cfg(test)]
        {
            self.builds += 1;
        }
    }

    fn advance(&mut self, app: &App, doc: &Document) {
        if self.next == self.dirty.end {
            return;
        }
        let started = Instant::now();
        for _ in 0..ROWS_PER_SLICE {
            self.paint_row(app, doc, self.next);
            self.next += 1;
            if self.next == self.reuse.start {
                self.next = self.reuse.end;
            }
            if self.next == self.dirty.end || started.elapsed() >= SLICE {
                break;
            }
        }
        if self.next == self.dirty.end {
            if self.dirty == (0..self.height) {
                std::mem::swap(&mut self.front.rgba, &mut self.rgba);
                self.front.width = self.width;
                self.front.height = self.height;
                self.front.logical_height = self.key.height;
            } else {
                let offset = self.dirty.start * self.width * 4;
                self.front.rgba[offset..offset + self.rgba.len()].copy_from_slice(&self.rgba);
            }
        }
    }

    fn paint_row(&mut self, app: &App, doc: &Document, y: usize) {
        let total = self.key.rows;
        let offset = (y - self.dirty.start) * self.width * 4;
        let output = offset..offset + self.width * 4;
        // 短文的行间空隙直接写透明，不读文本、不执行高亮。
        let center = (y as f64 + 0.5) * total as f64 / self.height as f64;
        if total < self.height && center.fract() >= f64::from(STROKE / MINIMAP_ROW) {
            self.rgba[output].fill(0);
            return;
        }
        let start = (y as u128 * total as u128 / self.height as u128) as usize;
        let end = ((y + 1) as u128 * total as u128).div_ceil(self.height as u128) as usize;
        let count = (end - start).min(SAMPLES);
        if count > 1 {
            self.sums.fill([0; 4]);
        }
        for i in 0..count {
            let row = sample_row(start, end, i, count);
            if self.last_row != Some(row) {
                self.read_row(app, doc, row);
                self.last_row = Some(row);
            }
            if count == 1 {
                self.rgba[output].copy_from_slice(&self.sample);
                return;
            }
            for (sum, pixel) in self.sums.iter_mut().zip(self.sample.as_chunks::<4>().0) {
                let alpha = u32::from(pixel[3]);
                for channel in 0..3 {
                    sum[channel] += u32::from(pixel[channel]) * alpha;
                }
                sum[3] += alpha;
            }
        }
        let pixels = self.rgba[output].as_chunks_mut::<4>().0;
        for (pixel, sum) in pixels.iter_mut().zip(&self.sums) {
            for channel in 0..3 {
                pixel[channel] = sum[channel].checked_div(sum[3]).unwrap_or(0) as u8;
            }
            pixel[3] = (sum[3] / count as u32) as u8;
        }
    }

    fn read_row(&mut self, app: &App, doc: &Document, row: usize) {
        self.sample.fill(0);
        self.chars.clear();
        self.tokens.clear();
        let (line, part) = doc.folds().line_and_part(row);
        if line >= doc.text().line_count() {
            return;
        }
        let columns = ((self.key.width - PAD).max(0.0) / CELL) as usize;
        let window = (doc.is_wrapping() && doc.rows_of(line) > 1)
            .then(|| doc.line_window(line, part..part + 1))
            .flatten();
        let (range, indent, first_col) = if let Some(window) = &window {
            let segment = part.saturating_sub(window.part);
            let range = window.breaks.range(segment, window.chars.len());
            let end = range.end.min(range.start.saturating_add(columns + 1));
            self.chars
                .extend_from_slice(&window.chars[range.start..end]);
            (
                0..self.chars.len(),
                window.breaks.indent_of(segment),
                window.col + range.start,
            )
        } else {
            // 不换行时只读图宽所需前缀；换行按现有有界断行数据取当前段。
            let cap = if doc.is_wrapping() {
                MAX_LINE_BYTES
            } else {
                (columns + 1) * 4
            };
            let content = doc.text().line_prefix(line, cap);
            self.chars
                .extend(content.slice().chars().take(MAX_LINE_CHARS));
            let breaks = fit_breaks(doc.line_breaks(line), self.chars.len());
            let range = breaks.range(part.min(breaks.rows() - 1), self.chars.len());
            let end = range.end.min(range.start.saturating_add(columns + 1));
            (range.start..end, breaks.indent_of(part), 0)
        };
        // 复用已经完成的行高亮，不为远处的概览采样推进整篇词法分析。
        if doc.known_highlight_tokens(line, &mut self.tokens) {
            if first_col > 0 {
                self.tokens.retain(|token| token.end > first_col);
                for token in &mut self.tokens {
                    token.start = token.start.saturating_sub(first_col);
                    token.end = token.end.saturating_sub(first_col);
                }
            }
        } else if first_col == 0 {
            // 未缓存的行仅分析有界前缀；行内窗口不从中间猜测语法。
            let source: String = self.chars.iter().collect();
            self.tokens = winc_syntax::highlight_block(doc.highlighter.language(), &source)
                .into_iter()
                .next()
                .unwrap_or_default();
        }
        let width = self.width;
        let scale = width as f32 / self.key.width;
        let pixels = &mut self.sample;
        strokes(
            (&self.chars, &self.tokens),
            (range, indent),
            self.key.tab,
            columns,
            |cells, kind| {
                let color = app.palette.token(kind, TokenScope::PLAIN);
                let alpha = color.a
                    * if kind == TokenKind::Comment {
                        COMMENT_OPACITY
                    } else {
                        OPACITY
                    };
                let rgba = [color.r, color.g, color.b, alpha]
                    .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                let from = ((PAD + cells.start as f32 * CELL) * scale).floor() as usize;
                let to = (((PAD + cells.end as f32 * CELL) * scale).ceil() as usize).min(width);
                for pixel in pixels[from.min(to) * 4..to * 4].as_chunks_mut::<4>().0 {
                    pixel.copy_from_slice(&rgba);
                }
            },
        );
    }
}

/// 与绘制的取样区间互为反向映射，包含两端只覆盖部分显示行的像素。
fn pixel_rows(rows: Range<usize>, total: usize, height: usize) -> Range<usize> {
    let start = rows.start as u128 * height as u128 / total as u128;
    let end = (rows.end as u128 * height as u128).div_ceil(total as u128);
    start as usize..end as usize
}

fn sample_row(start: usize, end: usize, index: usize, count: usize) -> usize {
    if count <= 1 {
        start
    } else {
        start + (index as u128 * (end - start - 1) as u128 / (count - 1) as u128) as usize
    }
}

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>, index: usize) {
    let area = app.layout.minimap;
    let doc = &app.editor.documents[index];
    let rows = doc.row_count().max(1);
    let height = (rows as f64 * f64::from(MINIMAP_ROW)).min(f64::from(area.h)) as f32;
    let key = Key {
        document: doc.id,
        revision: doc.revision,
        mapping: doc.folds().generation(),
        language: doc.highlighter.language().id,
        syntax: doc.highlighter.syntax_revision(),
        lines: doc.text().line_count(),
        rows,
        tab: doc.tab_width(app.editor.tab_width),
        width: area.w,
        height,
        colors: KINDS.map(|kind| app.palette.token(kind, TokenScope::PLAIN)),
    };
    let pane = app.editor.panes.focused;
    let mut cache = app.caches.minimap.borrow_mut();
    cache.prepare(&app.palette, &app.config, frame.scale());
    // 已关闭窗格的位图立即释放；每个仍在显示的窗格只存当前文档，避免来回驱逐未完成任务。
    cache
        .fit
        .retain(|id, _| *id == pane || app.editor.panes.others.iter().any(|p| p.id == *id));
    let overview = cache.fit.entry(pane).or_insert_with(|| Overview::new(key));
    if overview.key != key {
        overview.reset(key, doc);
    }
    overview.advance(app, doc);
    let (_, slider, active) = app.minimap_view();
    let p = &app.palette;
    frame.rect_clipped(
        slider,
        SLIDER_RADIUS,
        if active { p.selected_inactive } else { p.hover },
        area,
    );
    let caret = doc.row_at(doc.selection.head);
    let y = area.y + (caret as f64 / rows as f64 * f64::from(height)) as f32;
    frame.rect_clipped(
        Rect::new(area.x, y, area.w, STROKE),
        0.0,
        p.accent.alpha(p.accent.a * 0.5),
        area,
    );
    // 首次打开仍逐帧显示，之后只合成最近一次完整的结果。
    let front = &overview.front;
    let (width, pixels, h, rgba) = if front.rgba.is_empty() {
        (overview.width, overview.height, height, &overview.rgba)
    } else {
        (front.width, front.height, front.logical_height, &front.rgba)
    };
    frame.pixels_scaled(
        Rect::new(area.x, area.y, area.w, h),
        width as u32,
        pixels as u32,
        rgba,
        area,
    );
    let pending = overview.next < overview.dirty.end;
    drop(cache);
    if pending {
        app.request_redraw();
    }
}

fn strokes(
    (chars, tokens): (&[char], &[Token]),
    (range, indent): (std::ops::Range<usize>, usize),
    tab_width: usize,
    columns: usize,
    mut f: impl FnMut(std::ops::Range<usize>, TokenKind),
) {
    let mut run: Option<(std::ops::Range<usize>, TokenKind)> = None;
    let (mut cell, mut next) = (indent, 0);
    for (i, &c) in chars.iter().enumerate().take(range.end).skip(range.start) {
        if cell >= columns {
            break;
        }
        while next < tokens.len() && tokens[next].end <= i {
            next += 1;
        }
        let kind = tokens
            .get(next)
            .filter(|token| token.start <= i)
            .map_or(TokenKind::Text, |token| token.kind);
        let width = match c {
            '\t' => tab_width.max(1) - cell % tab_width.max(1),
            c if c.is_ascii() => 1,
            _ => 2,
        };
        let blank = c.is_whitespace();
        match &mut run {
            Some((cells, same)) if !blank && *same == kind && cells.end == cell => {
                cells.end = cell + width;
            }
            _ => {
                if let Some((cells, kind)) = run.take() {
                    f(cells, kind);
                }
                if !blank {
                    run = Some((cell..cell + width, kind));
                }
            }
        }
        cell += width;
    }
    if let Some((cells, kind)) = run {
        f(cells.start..cells.end.min(columns), kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_rows_cover_exactly_the_pixels_sampling_an_edited_line() {
        for total in 1..=32 {
            for height in 1..=32 {
                for row in 0..total {
                    let dirty = pixel_rows(row..row + 1, total, height);
                    for y in 0..height {
                        let sampled = y * total / height..((y + 1) * total).div_ceil(height);
                        assert_eq!(dirty.contains(&y), sampled.contains(&row));
                    }
                }
            }
        }
        assert_eq!(
            pixel_rows(usize::MAX - 1..usize::MAX, usize::MAX, 2048),
            2047..2048
        );
    }

    #[test]
    fn sampling_covers_bucket_ends_and_does_not_overflow_large_documents() {
        assert_eq!(
            (0..4).map(|i| sample_row(10, 14, i, 4)).collect::<Vec<_>>(),
            [10, 11, 12, 13]
        );
        assert_eq!(sample_row(0, usize::MAX, 0, 4), 0);
        assert_eq!(sample_row(0, usize::MAX, 3, 4), usize::MAX - 1);
        assert_eq!(sample_row(30, 31, 0, 1), 30);
    }
}
