//! 表格的排版：列宽的分配、单元格的折行和对齐。

use super::*;

/// 已冻结列宽的表格；逐行追加，完成后才产生交互描述。
pub(super) struct TableLayout {
    widths: Vec<f32>,
    total: f32,
    x: f32,
    y: f32,
    top: f32,
    view: Option<f32>,
    first_item: usize,
    first_baseline: Option<f32>,
    lines: Vec<f32>,
    header: Option<std::ops::Range<u32>>,
}

/// 尚未提交的一行；只保留逐格排版的标量状态，绘制项仍按列序追加。
pub(super) struct TableRow {
    next: usize,
    start: usize,
    cell_x: f32,
    height: f32,
    first_baseline: Option<f32>,
    drift: Drift,
}

impl Cx<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn table(
        &mut self,
        aligns: &[Align],
        rows: &[Vec<Inline>],
        head: bool,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
        out: &mut Vec<Item>,
        scrolls: &mut Vec<Scroller>,
    ) -> Flow {
        let cols = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(aligns.len());
        if cols == 0 || rows.is_empty() {
            return Flow {
                height: 0.0,
                first_baseline: None,
            };
        }
        let pad_x = (self.base * 0.8125).round();
        let live = self.caret_cell(rows);
        let head_color = self.colors.table_head_text.unwrap_or(env.color);
        let base = self.base;
        let (min, max) = self.column_bounds(rows, cols, &live, pad_x, |r, c| Para {
            size: base,
            bold: head && r == 0,
            color: if head && r == 0 {
                head_color
            } else {
                env.color
            },
            line: 1.5,
            align: aligns.get(c).copied().unwrap_or(Align::None),
        });
        let mut laid = self.table_layout(&min, &max, x, y, width, out.len());
        for (r, row) in rows.iter().enumerate() {
            self.table_row(&mut laid, aligns, row, head, r, &live, env, out);
        }
        self.table_finish(laid, aligns, &live, out, scrolls)
    }

    /// 冻结列宽；同步表格和分帧表格共用同一套几何。
    pub(super) fn table_layout(
        &self,
        min: &[f32],
        max: &[f32],
        x: f32,
        y: f32,
        width: f32,
        first_item: usize,
    ) -> TableLayout {
        let (left, right) = self.table_bleed(x);
        let room = (width + left + right - 1.0).max(0.0);
        let widths = column_widths(min, max, room, self.base);
        let total = widths.iter().sum::<f32>() + 1.0;
        let (x, view) = self.table_place(x, width, total);
        TableLayout {
            widths,
            total,
            x,
            y,
            top: y,
            view,
            first_item,
            first_baseline: None,
            lines: vec![y],
            header: None,
        }
    }

    /// 排完整的一行；半行不会发布给表格命中、吸顶或水平滚动。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn table_row(
        &mut self,
        laid: &mut TableLayout,
        aligns: &[Align],
        row: &[Inline],
        head: bool,
        r: usize,
        live: &Option<CaretCell>,
        env: Env,
        out: &mut Vec<Item>,
    ) {
        let mut state = self.table_row_start(laid, out.len());
        while !self.table_row_step(laid, &mut state, aligns, row, head, r, live, env, out) {}
    }

    /// 开始一行，固定源位置漂移；未完成行不更新表头、行高或滚动范围。
    pub(super) fn table_row_start(&self, laid: &TableLayout, start: usize) -> TableRow {
        TableRow {
            next: 0,
            start,
            cell_x: laid.x,
            height: 0.0,
            first_baseline: laid.first_baseline,
            drift: self.drift(),
        }
    }

    /// 排一个单元格；末格之后提交整行几何，返回是否完成。单格和行收尾仍不可中断。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn table_row_step(
        &mut self,
        laid: &mut TableLayout,
        state: &mut TableRow,
        aligns: &[Align],
        row: &[Inline],
        head: bool,
        r: usize,
        live: &Option<CaretCell>,
        env: Env,
        out: &mut Vec<Item>,
    ) -> bool {
        let base = self.base;
        let (pad_x, pad_y) = ((base * 0.8125).round(), (base * 0.5).round());
        let head_color = self.colors.table_head_text.unwrap_or(env.color);
        let para = |header: bool, col: usize| Para {
            size: base,
            bold: header,
            color: if header { head_color } else { env.color },
            line: 1.5,
            align: aligns.get(col).copied().unwrap_or(Align::None),
        };
        let drift = state.drift;
        let mono = base * 0.85;
        let raw_row = |room: f32, cx: &mut Self| {
            let m = cx.frame.metrics(Font::mono(mono));
            Row {
                room: room.max(mono),
                size: mono,
                line_h: (base * 1.5).round(),
                ascent: m.ascent,
                descent: m.descent,
            }
        };
        let widths = &laid.widths;
        let cols = widths.len();
        let (x, total, top) = (laid.x, laid.total, laid.top);
        let c = state.next;
        let w = widths[c];
        let cell_x = state.cell_x;
        if let Some(cell) = row.get(c) {
            let first = out.len();
            let live_here = live
                .as_ref()
                .is_some_and(|(lr, lc, ..)| (*lr, *lc) == (r, c));
            let cell = match live {
                Some((_, _, source, None)) if live_here => Err(*source),
                Some((_, _, _, Some(live))) if live_here => Ok(live),
                // 空单元格同样保留一段空的原文，使其可点击，光标也有绘制位置。
                _ if cell.text.is_empty() => Err(cell.source),
                _ => Ok(cell),
            };
            let flow = match cell {
                Err(source) => {
                    let row = raw_row(w - pad_x * 2.0, self);
                    let source = u32::try_from(source).unwrap_or(0);
                    let piece = self.code_piece("", source, &[], row);
                    self.paste(&piece, cell_x + pad_x, top + pad_y, source, out);
                    Flow {
                        height: piece.height,
                        first_baseline: piece.first_baseline.map(|b| top + pad_y + b),
                    }
                }
                Ok(cell) => self.flow(
                    cell,
                    cell_x + pad_x,
                    top + pad_y,
                    w - pad_x * 2.0,
                    para(head && r == 0, c),
                    out,
                ),
            };
            // 光标所在的单元格按当前文字排出；其余单元格按解析结果排出，原文位置需要换算。
            if !live_here && drift != Drift::NONE {
                for item in &mut out[first..] {
                    item.shift_source(drift);
                }
            }
            state.height = state.height.max(flow.height);
            if r == 0 {
                state.first_baseline = state.first_baseline.or(flow.first_baseline);
            }
        }
        state.cell_x += w;
        state.next += 1;
        if state.next < cols {
            return false;
        }
        let start = state.start;
        let mut header = laid.header.clone();
        let lines = &mut laid.lines;
        let row_h = state.height.max(base * 1.5) + pad_y * 2.0;
        let header_row = head && r == 0;
        // 表头铺底色（上方两角与外框同为圆角），与正文各行区分。
        if header_row {
            out.insert(
                start,
                Item::Corners {
                    rect: Rect::new(x, top, total, row_h),
                    color: self.colors.table_head,
                    radii: [TABLE_RADIUS, TABLE_RADIUS, 0.0, 0.0],
                },
            );
        }
        let bottom = top + row_h;
        // 竖线与横线同色同宽；每行顶部跳过 1 像素，避免交点重复叠加半透明颜色。
        let verticals = |from: f32, to: f32, out: &mut Vec<Item>| {
            let mut line_x = x;
            for w in widths.iter().take(cols - 1) {
                line_x += w;
                out.push(Item::Fill {
                    rect: Rect::new(line_x, from, 1.0, to - from),
                    color: self.colors.table_line,
                    radius: 0.0,
                });
            }
        };
        verticals(top + 1.0, bottom - if header_row { 1.0 } else { 0.0 }, out);
        if header_row {
            header = Some(start as u32..out.len() as u32);
            // 吸顶表头已有底边；末尾 1 像素只在自然表格补齐，不纳入吸顶复制范围。
            verticals(bottom - 1.0, bottom, out);
        }
        lines.push(bottom);
        laid.top = bottom;
        laid.first_baseline = state.first_baseline;
        laid.header = header;
        true
    }

    /// 行都完成后一次提交完整表格描述、边框和滚动范围。
    pub(super) fn table_finish(
        &self,
        laid: TableLayout,
        aligns: &[Align],
        live: &Option<CaretCell>,
        out: &mut Vec<Item>,
        scrolls: &mut Vec<Scroller>,
    ) -> Flow {
        let TableLayout {
            widths,
            total,
            x,
            y,
            top,
            view,
            first_item,
            first_baseline,
            lines,
            header,
        } = laid;
        // 圆角外框与行间横线；横线填满交点，竖线的各段与它们相邻而不重叠。
        for &line_y in &lines[1..lines.len() - 1] {
            out.push(Item::Fill {
                rect: Rect::new(x + 1.0, line_y, total - 2.0, 1.0),
                color: self.colors.table_line,
                radius: 0.0,
            });
        }
        out.push(Item::path(
            rounded_frame(Rect::new(x, y, total, top - y + 1.0), TABLE_RADIUS),
            1.0,
            self.colors.table_frame,
        ));
        out.push(Item::Table {
            rect: Rect::new(x, y, total, top - y + 1.0),
            align: live
                .as_ref()
                .map(|(_, c, ..)| aligns.get(*c).copied().unwrap_or_default()),
            caret_prefix: live.as_ref().and_then(|(_, _, start, _)| {
                let caret = self.raw.as_ref()?.caret;
                (caret < *start).then_some((caret, *start))
            }),
            cols: widths.into(),
            rows: lines.windows(2).map(|w| w[1] - w[0]).collect(),
            head: header,
        });
        let mut height = top - y + 1.0;
        // 比显示区域宽：记下表格的各项，绘制时横向平移；下方留出滚动条的位置。
        if let Some(view) = view {
            height += SCROLL_BAR_ROOM;
            scrolls.push(Scroller {
                items: u32::try_from(first_item).unwrap_or(u32::MAX)
                    ..u32::try_from(out.len()).unwrap_or(u32::MAX),
                rect: Rect::new(x, y, view, height),
                content: total,
                bg: None,
            });
        }
        Flow {
            height,
            first_baseline,
        }
    }

    /// 返回总宽 `total` 的表格的左边缘，以及需要横向滚动时的显示宽度；`x`、`width` 是所在
    /// 一栏的左边缘和宽度。
    ///
    /// 不比一栏宽时靠左摆放。更宽时占用两侧留白（[`Cx::bleed`]），以一栏为中心向两侧展开，一侧
    /// 不够时多出的部分移到另一侧；留白也放不下时占满留白，横向滚动。
    fn table_place(&self, x: f32, width: f32, total: f32) -> (f32, Option<f32>) {
        if total <= width + 0.5 {
            return (x, None);
        }
        let (left, right) = self.table_bleed(x);
        let extra = total - width;
        if extra <= left + right + 0.5 {
            // 右侧不够时左移得更多；超出不到半个像素的部分不计，下限不超过 `left`。
            let least = (extra - right).clamp(0.0, left);
            let shift = (extra / 2.0).clamp(least, left).round();
            return (x - shift, None);
        }
        (x - left, Some(width + left + right))
    }

    /// 缩进的表格（列表、引用中）左边缘不动，只向右展开；分配列宽和摆放使用同一份留白。
    fn table_bleed(&self, x: f32) -> (f32, f32) {
        (if x <= 0.0 { self.bleed.0 } else { 0.0 }, self.bleed.1)
    }

    /// 取走并返回光标所在的单元格：（行，列，内容在原文中的起点，按排版显示的内容）。
    ///
    /// 可编辑的预览中该单元格保留样式并隐藏语法标记，规则同正文；空单元格的内容为 `None`，
    /// 排版时保留一段空的原文，使光标有绘制位置。光标不在这张表中时返回 `None`。
    fn caret_cell(&mut self, rows: &[Vec<Inline>]) -> Option<CaretCell> {
        let (r, c, range) = self.cell.take()?;
        let raw = self.raw.as_ref()?;
        let original = rows.get(r)?.get(c)?;
        if raw.pending && (!original.images.is_empty() || !original.links.is_empty()) {
            return None;
        }
        let segment = raw.block.get(range.clone())?;
        let caret = raw.caret.saturating_sub(range.start).min(segment.len());
        // 空单元格的原文位置与解析结果一致（左侧 `|` 之后一个空格处），光标进出时不跳动。
        let (start, content) = match cell_content(segment, caret) {
            Some(shown) => (range.start + shown.start, &segment[shown]),
            None => ((range.start + 1).min(range.end), ""),
        };
        let cell = if content.is_empty() {
            None
        } else {
            let caret = raw.caret.saturating_sub(start).min(content.len());
            let preedit = raw.preedit.as_deref();
            let mut block = if raw.pending {
                winc_preview::markdown::reveal::reveal_pending(content, Some(caret), preedit)?
            } else {
                winc_preview::markdown::reveal::reveal_with_inline(
                    content,
                    Some(caret),
                    preedit,
                    original,
                    start,
                )
            };
            let (Block::Paragraph(inline) | Block::Heading(_, inline)) = &mut block else {
                unreachable!("reveal 只排出段落、标题");
            };
            inline.source = start;
            Some(std::mem::take(inline))
        };
        self.preedit |= cell.is_some() && raw.preedit.is_some();
        Some((r, c, start, cell))
    }

    /// 返回 `cols` 列各自可读的最小宽度和自然宽度（逻辑像素），都含左右各 `pad_x` 的内边距。
    ///
    /// `live` 所指的单元格按其显示的内容度量；`para` 给出第 `r` 行、第 `c` 列的段落样式。
    fn column_bounds(
        &mut self,
        rows: &[Vec<Inline>],
        cols: usize,
        live: &Option<CaretCell>,
        pad_x: f32,
        para: impl Fn(usize, usize) -> Para,
    ) -> (Vec<f32>, Vec<f32>) {
        // 空列也留出两个正文字符的位置，方便点击和编辑；下限随字号缩放。
        let floor = para(0, 0).size * 2.0 + pad_x * 2.0;
        let (mut min, mut max) = (vec![floor; cols], vec![floor; cols]);
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let cell = match live {
                    Some((lr, lc, _, live)) if (*lr, *lc) == (r, c) => live.as_ref(),
                    _ => Some(cell),
                };
                let (lo, hi) = self.table_cell_bounds(cell, para(r, c), pad_x);
                min[c] = min[c].max(lo);
                max[c] = max[c].max(hi).max(min[c]);
            }
        }
        (min, max)
    }

    /// 单格的列宽约束；分帧测量和同步测量共用，含左右内边距。
    pub(super) fn table_cell_bounds(
        &mut self,
        cell: Option<&Inline>,
        style: Para,
        pad_x: f32,
    ) -> (f32, f32) {
        let (lo, hi, atom) = cell.map_or((0.0, 0.0, 0.0), |cell| self.measure(cell, style));
        // 公式不可拆分；普通长网址、路径和代码允许折行，避免撑宽整表。
        let math = cell.is_some_and(|cell| cell.runs().any(|(_, style)| style.has(Style::MATH)));
        let lo = if math { lo } else { lo.min(style.size * 5.0) }.max(atom);
        (lo + pad_x * 2.0, hi + pad_x * 2.0)
    }
}

/// 光标所在的单元格：（行，列，内容在原文中的起点，按排版显示的内容）。
pub(super) type CaretCell = (usize, usize, usize, Option<Inline>);

/// 把宽度 `width` 分给各列，返回各列的宽度（逻辑像素）。
///
/// `min`、`max` 是可读的最小宽度和自然宽度。放得下时保持紧凑；否则让各列共享 `width`，
/// 长内容分到更多空间并在列内换行。权重封顶，避免一个很长的值挤占其余列。
/// 只有最小宽度之和仍放不下时才横向滚动，不把多列表格压成逐字换行。
fn column_widths(min: &[f32], max: &[f32], width: f32, size: f32) -> Vec<f32> {
    let (sum_min, sum_max): (f32, f32) = (min.iter().sum(), max.iter().sum());
    if sum_max <= width {
        return max.to_vec();
    }
    if sum_min >= width {
        return min.to_vec();
    }
    let weights: Vec<f32> = max
        .iter()
        .map(|hi| (hi / size).clamp(3.0, 24.0).powf(0.75))
        .collect();
    let mut widths = min.to_vec();
    let mut remaining = width - sum_min;
    loop {
        let total_weight: f32 = widths
            .iter()
            .zip(max)
            .zip(&weights)
            .filter(|((w, hi), _)| w < hi)
            .map(|(_, weight)| weight)
            .sum();
        if total_weight == 0.0 || remaining <= 0.01 {
            break;
        }
        let mut used = 0.0;
        let mut capped = false;
        for ((w, hi), weight) in widths.iter_mut().zip(max).zip(&weights) {
            if *w >= *hi {
                continue;
            }
            let share = remaining * weight / total_weight;
            let growth = share.min(hi - *w);
            capped |= growth < share;
            *w += growth;
            used += growth;
        }
        // 短列已达到自然宽度时，把剩余空间继续分给长列；否则这一轮已经分完。
        if !capped || used <= 0.01 {
            break;
        }
        remaining -= used;
    }
    widths
}

/// 返回单元格原文 `segment`（两条 `|` 之间）中显示的范围，光标位于 `caret`；全为空白时为 `None`。
///
/// 紧贴 `|` 的各一个空格是边距，不显示。光标在开头的空白中时显示边距之后的空白，在末尾的空白
/// 中时显示到光标为止：输入的空格使光标前进，光标只在边距中移动时显示的内容不变。
pub fn cell_content(segment: &str, caret: usize) -> Option<std::ops::Range<usize>> {
    let lead = segment.len() - segment.trim_start().len();
    let trail = segment.trim_end().len();
    if trail <= lead {
        return None;
    }
    let head = usize::from(segment.starts_with(' '));
    let tail = segment.len() - usize::from(segment.ends_with(' '));
    let at = caret.clamp(head, tail);
    let start = if at <= lead { head } else { lead };
    Some(start..trail.max(at))
}
