//! 原样显示的块：实时编辑时光标所在的块按源文字排版，可以带预览、分隔线或边框。

use super::*;

/// 区分单元格、表格后的空行与解析延迟；只有真正位于源码标记上才显示整表原文。
enum CellState {
    Matched(LiveCell),
    Outside,
    Pending,
    Source,
}

impl Cx<'_, '_> {
    /// 返回当前顶层块内解析之后的改动；不在光标所在的顶层块中时为 [`Drift::NONE`]。
    pub(super) fn drift(&self) -> Drift {
        self.raw.as_ref().map_or(Drift::NONE, |raw| raw.drift)
    }

    /// `block` 是否在光标所在的叶子块里（按块里第一处有原文对照的位置判断）。
    pub(super) fn raw_state(&mut self, block: &Block) -> RawState {
        let Some(raw) = &mut self.raw else {
            return RawState::Laid;
        };
        // HTML 可生成多个排版块；保持解析后的内容。标为完成，调用方即可复用该排版。
        if raw.render_html {
            raw.done = true;
            return RawState::Laid;
        }
        let start = match block {
            // 空段落（块之间多出的空行）没有对照，取段落的起点。
            Block::Paragraph(inline) | Block::Heading(_, inline) => {
                (!inline.map.is_empty() || inline.text.is_empty()).then_some(inline.source)
            }
            Block::Code { map, .. } => map.source(0),
            Block::Math(_, source) => Some(*source),
            Block::Rule(at) => *at,
            // 光标在 HTML 表格单元格里写的 Markdown 中：整张表显示原文。
            Block::Table(..) if !raw.has_table() => None,
            Block::Table(_, rows, _) => rows
                .iter()
                .flatten()
                .find(|cell| !cell.map.is_empty())
                // 全空 GFM 表格没有文字对照，但空单元格仍记录了可编辑的原文位置。
                // 生成的非空单元格没有这种位置，不能用来认领光标所在叶子块。
                .or_else(|| {
                    if (raw.table || raw.kind == RawKind::Prose)
                        && rows.iter().flatten().all(|cell| cell.text.is_empty())
                    {
                        rows.iter().flatten().next()
                    } else {
                        None
                    }
                })
                .map(|cell| cell.source),
            _ => None,
        };
        match start.map(|start| raw.drift.moved(start)) {
            Some(start) if raw.leaf.start <= start && start <= raw.parsed_end => {
                if std::mem::replace(&mut raw.done, true) {
                    return RawState::Skip;
                }
                // 代码正文已有逐行原文映射。光标在其中时沿用同一份排版，引用前缀、列表缩进
                // 和围栏不进入分词、复制或显示；编辑围栏、等待新解析时仍显示当前原文。
                if let Block::Code { lang, text, map } = block
                    && lang != "mermaid"
                    && !text.is_empty()
                    && !raw.pending
                    && let Some((first, last)) = map.source(0).zip(map.source(text.len()))
                    && (first..=last).contains(&raw.caret)
                {
                    return RawState::ActiveCode;
                }
                // 结构编辑后，当前文字可能先于后台解析增加/减少了行列。此时保持有效的
                // 表格排版，等新解析结果更新结构；不要把解析延迟显示成整表源码闪帧。
                if let Block::Table(_, rows, _) = block {
                    match self
                        .raw
                        .as_ref()
                        .map_or(CellState::Source, |raw| raw.live_cell(rows))
                    {
                        CellState::Matched(cell) => {
                            self.cell = Some(cell);
                            return RawState::Laid;
                        }
                        CellState::Outside | CellState::Pending => return RawState::Laid,
                        CellState::Source => {}
                    }
                }
                if matches!(block, Block::Paragraph(_) | Block::Heading(..))
                    && let Some(raw) = self.raw.as_ref().filter(|r| r.kind == RawKind::Prose)
                {
                    // 尚未重新解析的资源引用保留上一版布局；用孤立片段解析会丢失引用定义，
                    // 或把原本的行内内容识别为块语法，展开链接/图片源文。
                    if raw.pending && has_resources(block) {
                        return RawState::Laid;
                    }
                    let Some((mut revealed, blanks, placed)) = reveal(raw, block) else {
                        return RawState::Laid;
                    };
                    self.preedit |= placed;
                    // 外层 HTML 标签的对齐不在这一段原文里，取自解析结果。
                    if let Block::Paragraph(from) | Block::Heading(_, from) = block
                        && let Block::Paragraph(to) | Block::Heading(_, to) = &mut revealed
                        && to.align == Align::None
                    {
                        to.align = from.align;
                    }
                    return RawState::Reveal(Box::new(revealed), blanks);
                }
                if matches!(block, Block::Rule(_)) {
                    // 分隔线是结构节点：聚焦时保留线条与原文命中映射，不把标记变成可见正文。
                    return RawState::Laid;
                }
                RawState::Show
            }
            _ => RawState::Laid,
        }
    }

    /// 列表项 `item` 的记号是否随正文显示为原文：光标在记号上时，光标所在的段落从记号所在行的
    /// 行首显示原文（见 [`Raw::leaf`]），记号就在其中。
    pub(super) fn shows_list_marker(&self, item: &ListItem) -> bool {
        let Some(raw) = (self.raw.as_ref()).filter(|r| !r.done && r.kind == RawKind::Prose) else {
            return false;
        };
        let Some(Block::Paragraph(body) | Block::Heading(_, body)) = item.blocks.first() else {
            return false;
        };
        let body = raw.drift.moved(body.source);
        body <= raw.parsed_end
            && raw.block.get(raw.leaf.start..body).is_some_and(|prefix| {
                !prefix.contains(['\n', '\r'])
                    && winc_preview::markdown::enter::has_list_marker(prefix)
            })
    }

    /// 返回光标所在的表格（`rows` 是解析出的各行）里光标所在的单元格。
    ///
    /// 按现在的原文切分（见 `winc_preview::markdown::cells`）；光标在表头下面那一行上、原文的
    /// 行数或列数与解析结果对不上（加了一行、一列还没解析）时为 `None`，整张表显示原文。
    pub(super) fn live_cell(&self, rows: &[Vec<Inline>]) -> Option<LiveCell> {
        use winc_preview::markdown::cells;
        let raw = self.raw.as_ref()?;
        let text = raw.block.get(raw.leaf.clone())?;
        let delimiter = text
            .split('\n')
            .nth(1)
            .filter(|line| cells::is_delimiter(line))?;
        let table_cols = cells::raw_count(delimiter);
        let mut start = raw.leaf.start;
        let mut row = 0;
        let mut found = None;
        for (i, line) in text.split('\n').enumerate() {
            let end = start + line.len();
            let here = (start..=end).contains(&raw.caret);
            if i == 1 {
                if here {
                    return None;
                }
            } else if !cells::is_blank(line) {
                if here {
                    let cells = cells::cells_for_cols(line, table_cols);
                    let col = cells
                        .iter()
                        .position(|c| raw.caret - start <= c.segment.end)?;
                    let segment = &cells[col].segment;
                    found = Some((row, col, start + segment.start..start + segment.end));
                }
                row += 1;
            }
            start = end + 1;
        }
        let (r, c, range) = found?;
        (row == rows.len() && c < rows[r].len()).then_some((r, c, range))
    }

    /// 排版光标所在叶子块的原文。
    ///
    /// 公式和 mermaid 图的下方另外绘制渲染结果，编辑时可以直接查看效果。
    /// 渲染结果来自最近一次的解析结果，可能比原文滞后一个解析周期。
    pub fn raw_with_preview(
        &mut self,
        block: &Block,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
        out: &mut Out,
    ) -> Flow {
        let pending = self.raw.as_ref().is_some_and(|r| r.pending);
        let code_key = match block {
            Block::Code { lang, text, .. } if lang != "mermaid" => {
                (!pending).then_some(text.as_str())
            }
            _ => None,
        };
        // 缩进代码块没有开围栏供原文识别。沿用解析出的块类型，当前文字仍逐行映射到原文。
        let indented = matches!(block, Block::Code { .. })
            && self.raw.as_ref().is_some_and(|r| r.kind == RawKind::Plain);
        let flow = if indented {
            self.raw_box("", code_key, x, y, width, out)
        } else {
            self.raw_with_code_key(code_key, x, y, width, out)
        };
        let boxed = self
            .raw
            .as_ref()
            .is_some_and(|r| matches!(r.kind, RawKind::Fenced(_)));
        let gap = (self.base * 0.75).round();
        // 代码框自带底色，与下方的渲染结果之间不再绘制分隔线。
        let below = if boxed {
            y + flow.height + gap
        } else {
            y + flow.height + gap * 2.0 + 1.0
        };
        let first = out.items.len() as u32;
        let preview = match block {
            Block::Math(..) => self.preview(block, x, below, width, env, out),
            Block::Code { lang, text, .. } if lang == "mermaid" => {
                self.diagram(text, x, below, width, env, &mut out.items)
            }
            _ => None,
        };
        let Some(preview) = preview.filter(|p| p.height > 0.0) else {
            return flow;
        };
        out.preview = Some((first, below));
        if !boxed {
            // 原文与渲染结果之间绘制一条细分隔线。
            out.items.push(Item::Fill {
                rect: Rect::new(x, y + flow.height + gap, width, 1.0),
                color: self.colors.border,
                radius: 0.0,
            });
        }
        Flow {
            height: below + preview.height - y,
            first_baseline: flow.first_baseline,
        }
    }

    /// 在 `(x, y)` 处按排版显示 `block`（不显示原文），作为原文下方的渲染结果。
    pub(super) fn preview(
        &mut self,
        block: &Block,
        x: f32,
        y: f32,
        width: f32,
        env: Env,
        out: &mut Out,
    ) -> Option<Flow> {
        let raw = self.raw.take();
        let flow = self.block(block, x, y, width, env, out);
        self.raw = raw;
        Some(flow)
    }

    /// 排版光标所在叶子块的原文（见 [`Raw`]）。
    ///
    /// 代码和公式放入代码框（见 `Cx::raw_box`）；其余块使用等宽字体并按 Markdown 着色，
    /// 保留原有换行，过长时在字符之间折行。每段文字的原文位置即其在原文中的位置。
    pub fn raw(&mut self, x: f32, y: f32, width: f32, out: &mut Out) -> Flow {
        self.raw_with_code_key(None, x, y, width, out)
    }

    fn raw_with_code_key(
        &mut self,
        code_key: Option<&str>,
        x: f32,
        y: f32,
        width: f32,
        out: &mut Out,
    ) -> Flow {
        let Some(raw) = &self.raw else {
            return Flow {
                height: 0.0,
                first_baseline: None,
            };
        };
        match &raw.kind {
            RawKind::Fenced(lang) => {
                let lang = lang.clone();
                return self.raw_box(&lang, code_key, x, y, width, out);
            }
            RawKind::Prose | RawKind::Plain => {}
        }
        let (block, leaf) = (Arc::clone(&raw.block), raw.leaf.clone());
        let text = block.get(leaf.clone()).unwrap_or_default();
        let size = self.base * 0.85;
        let line_h = (size * 1.45).round();
        let m = self.frame.metrics(Font::mono(size));
        let row = Row {
            room: width.max(size),
            size,
            line_h,
            ascent: m.ascent,
            descent: m.descent,
        };
        let language = winc_syntax::find("markdown");
        let tokens = language.map_or_else(Vec::new, |l| winc_syntax::highlight_block(l, text));
        let (mut top, mut first_baseline) = (y, None);
        let mut start = leaf.start;
        for (i, line) in text.split('\n').enumerate() {
            let source = u32::try_from(start).unwrap_or(0);
            start += line.len() + 1;
            let piece = self.code_piece(line, source, super::code::line_tokens(&tokens, i), row);
            first_baseline.get_or_insert(top + piece.first_baseline.unwrap_or(0.0));
            self.paste(&piece, x, top, source, &mut out.items);
            top += piece.height;
        }
        Flow {
            height: top - y,
            first_baseline,
        }
    }

    /// 将光标所在的代码或公式的原文放入代码框，内容按 `lang` 着色。
    ///
    /// 代码框的底色、边距、字号与排版后的代码块相同；框后光标所在的空行排在框外。围栏行只在
    /// 光标位于其上时显示，并以较淡的颜色绘制。因此点击进入代码块时外观不变、文字不移动；
    /// 用 ←→ 移出内容首尾时显示围栏，可以修改语言标识。
    pub(super) fn raw_box(
        &mut self,
        lang: &str,
        code_key: Option<&str>,
        x: f32,
        y: f32,
        width: f32,
        out: &mut Out,
    ) -> Flow {
        let Some(raw) = &self.raw else {
            return Flow {
                height: 0.0,
                first_baseline: None,
            };
        };
        let (block, leaf) = (Arc::clone(&raw.block), raw.leaf.clone());
        let fenced = matches!(raw.kind, RawKind::Fenced(_));
        let nowrap = fenced && !self.code_wrap;
        let blanks = blanks(raw);
        let text = block.get(leaf.clone()).unwrap_or_default();
        let indented = raw.kind == RawKind::Plain;
        let text = if indented {
            text.trim_end_matches(['\r', '\n'])
        } else {
            text.trim_end()
        };
        let code = indented || (fenced && !text.trim_start().starts_with("$$"));
        let language = winc_syntax::fence_language(lang);
        let markdown = winc_syntax::find("markdown");
        let line_start = block[..leaf.start].rfind('\n').map_or(0, |at| at + 1);
        let depth = quote_depth(&block[line_start..leaf.start]);
        let body = if fenced {
            fenced_code_in(text, depth)
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        let pad = self.base;
        let size = self.base * 0.95;
        let m = self.frame.metrics(Font::mono(size));
        let numbered = self.line_numbers && fenced && !matches!(lang, "mermaid" | "latex");
        let line_count = body.split('\n').count();
        let gutter = if numbered {
            (line_count.to_string().len() + 1) as f32 * m.cell
        } else {
            0.0
        };
        let row = Row {
            room: if nowrap {
                f32::INFINITY
            } else {
                (width - pad * 2.0 - gutter).max(size)
            },
            size,
            line_h: (size * 1.45).round(),
            ascent: m.ascent,
            descent: m.descent,
        };
        let tokens = language.map_or_else(Vec::new, |l| winc_syntax::highlight_block(l, &body));
        let bg_at = out.items.len();
        let top_pad = if code {
            pad.max(super::code::CODE_TOOLBAR_HEIGHT)
        } else {
            pad
        };
        let (mut top, mut first_baseline) = (y + top_pad, None);
        let mut start = leaf.start;
        let count = text.split('\n').count();
        let caret = raw.caret;
        let mut code_line = 0;
        for (i, physical) in text.split('\n').enumerate() {
            let line = physical.strip_suffix('\r').unwrap_or(physical);
            let skip = if i > 0 {
                winc_preview::markdown::cells::strip_quote_prefix(line, depth).0
            } else {
                0
            };
            let shown = &line[skip..];
            let source = u32::try_from(start + skip).unwrap_or(0);
            let here = (start..=start + physical.len()).contains(&caret);
            start += physical.len() + 1;
            // 第一行，以及（行数不少于两行且确为围栏时）最后一行是围栏，按 Markdown 着色。
            let fence = fenced && count > 1 && (i == 0 || (i + 1 == count && is_fence(shown)));
            if fence && !here {
                continue;
            }
            let piece = if fence {
                let tokens =
                    markdown.map_or_else(Vec::new, |l| winc_syntax::highlight_block(l, shown));
                self.code_piece(shown, source, super::code::line_tokens(&tokens, 0), row)
            } else {
                self.code_piece(
                    shown,
                    source,
                    super::code::line_tokens(&tokens, i.saturating_sub(usize::from(fenced))),
                    row,
                )
            };
            let baseline = top + piece.first_baseline.unwrap_or(0.0);
            first_baseline.get_or_insert(baseline);
            if !fence {
                code_line += 1;
                if numbered {
                    self.code_number(
                        code_line,
                        x + pad + gutter - m.cell,
                        baseline,
                        size,
                        m.cell,
                        &mut out.items,
                    );
                }
            }
            let at = out.items.len();
            self.paste(&piece, x + pad + gutter, top, source, &mut out.items);
            if fence {
                // 围栏只是标记，以较淡的颜色绘制。
                let muted = self.colors.code_fence;
                for item in &mut out.items[at..] {
                    if let Item::Text { color, .. } = item {
                        *color = muted;
                    }
                }
            }
            top += piece.height;
        }
        let body_rect = Rect::new(x, y, width, top - y);
        let rect = if code {
            self.code_footer(body_rect)
        } else {
            Rect {
                h: body_rect.h + pad,
                ..body_rect
            }
        };
        out.items.insert(
            bg_at,
            Item::Fill {
                rect,
                color: self.colors.code_block,
                radius: 6.0,
            },
        );
        // 代码块在编辑时同样显示复制和折叠按钮，复制围栏之间的代码。
        if fenced && !matches!(lang, "mermaid" | "latex") {
            let code_text = body.as_ref();
            let id = self.toggle_id(super::code::code_id(code_key.unwrap_or(code_text)));
            out.items.push(Item::Code {
                rect,
                text: code_text.into(),
                chars: 0..0,
                diagram: false,
                command: runs_in_terminal(lang),
                source: u32::try_from(leaf.start).ok(),
                fold: Some((id, false)),
            });
        }
        let mut blank_out = Out::default();
        let extra = self.blank_lines(&blanks, x, rect.bottom(), width, &mut blank_out);
        out.items.append(&mut blank_out.items);
        Flow {
            height: rect.h + extra,
            first_baseline,
        }
    }
}

impl Raw {
    /// 按当前原文定位单元格，并区分解析延迟、引用前缀和真正的表格源码标记。
    fn live_cell(&self, rows: &[Vec<Inline>]) -> CellState {
        use winc_preview::markdown::cells;
        if !self.table && self.kind != RawKind::Prose {
            return CellState::Source;
        }
        let Some(text) = self.block.get(self.leaf.clone()) else {
            return CellState::Source;
        };
        let mut start = self.leaf.start;
        let mut row = 0;
        let mut found = None;
        let mut gap = None;
        let mut gap_is_tail = true;
        let mut intact_rows = true;
        for (i, physical) in text.split('\n').enumerate() {
            let end = start + physical.len();
            let here = (start..=end).contains(&self.caret);
            let blank = physical.trim().is_empty();
            if i >= 2 && blank {
                gap.get_or_insert(start);
            } else if gap.is_some() {
                gap_is_tail = false;
            }
            // 首行已经从叶子块起点截取；续行仍含引用标记，单元格位置必须加回前缀长度。
            let line = if i == 0 {
                physical
            } else {
                cells::unquote(physical)
            };
            if !blank && line.trim().is_empty() {
                // 空引用标记仍是原文结构，不是表格后可忽略的物理空行。
                intact_rows = false;
            }
            let content_start = start + physical.len() - line.len();
            if here && self.caret < content_start && !blank {
                return CellState::Source;
            }
            // 只有表头后的第二行定义列；正文里的 `| --- | --- |` 仍是普通数据行。
            if i == 1 && cells::is_delimiter(line) {
                if here {
                    return CellState::Source;
                }
            } else if !line.trim().is_empty() {
                if here {
                    let cells = cells::cells(line);
                    let Some(col) = cells
                        .iter()
                        .position(|c| self.caret - content_start <= c.segment.end)
                    else {
                        return CellState::Source;
                    };
                    let segment = &cells[col].segment;
                    found = Some((
                        row,
                        col,
                        content_start + segment.start..content_start + segment.end,
                    ));
                }
                row += 1;
            }
            start = end + 1;
        }
        let valid_header = || {
            let mut lines = text.lines();
            match (lines.next(), lines.next().map(cells::unquote)) {
                (Some(header), Some(delimiter)) => {
                    cells::is_delimiter(delimiter)
                        && cells::cells(header).len() == cells::cells(delimiter).len()
                }
                _ => false,
            }
        };
        // 末行换行后的 EOF 仍可能归到表格叶子；gap 延伸时则标为正文。两种情况都应保留
        // 已有效排版的表格，且只有真实的尾部空白才属于外部，不能隐藏损坏结构或新正文。
        if gap_is_tail
            && intact_rows
            && gap.is_some_and(|start| start <= self.caret && self.caret <= self.leaf.end)
            && row == rows.len()
            && valid_header()
        {
            return CellState::Outside;
        }
        if !self.table {
            return CellState::Source;
        }
        let Some((r, c, range)) = found else {
            return CellState::Source;
        };
        if row == rows.len() && rows.get(r).is_some_and(|row| c < row.len()) {
            return CellState::Matched((r, c, range));
        }
        if !self.pending {
            return CellState::Source;
        }
        // cells() 也能切分普通文字；只有表头和分隔行仍完整时，才把不匹配视作解析延迟。
        if valid_header() {
            CellState::Pending
        } else {
            CellState::Source
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_rows(blocks: &[Block]) -> Option<&[Vec<Inline>]> {
        blocks.iter().find_map(|block| match block {
            Block::Table(_, rows, _) => Some(rows.as_slice()),
            Block::Quote(_, blocks) => table_rows(blocks),
            Block::List(_, items) => items.iter().find_map(|item| table_rows(&item.blocks)),
            _ => None,
        })
    }

    fn raw_table(text: &str, caret: usize) -> (Raw, Vec<Vec<Inline>>) {
        let parsed = winc_preview::markdown::parse(text);
        let leaf = parsed.leaves.iter().find(|leaf| leaf.table).unwrap();
        let mut raw = Raw::new(
            text.into(),
            leaf.range.clone(),
            leaf.range.end,
            Drift::NONE,
            caret,
            false,
            None,
        );
        raw.table = true;
        (raw, table_rows(&parsed.blocks).unwrap().to_vec())
    }

    #[test]
    fn container_table_cells_keep_their_source_ranges() {
        let table = "| 名称 | 值 |\n|---|---|\n| 韩语 | 回放 / VOD |\n";
        for prefix in ["", "> ", "> > ", "  "] {
            let mut text = table
                .lines()
                .map(|line| format!("{prefix}{line}\n"))
                .collect::<String>();
            if prefix == "  " {
                text.insert_str(0, "- 项目\n\n");
            }
            for ending in ["\n", "\r\n"] {
                let text = text.replace('\n', ending);
                let caret = text.find("VOD").unwrap() + 3;
                let (raw, rows) = raw_table(&text, caret);
                let CellState::Matched((row, col, range)) = raw.live_cell(&rows) else {
                    panic!("container table must keep its cells: {prefix:?}, {ending:?}");
                };
                assert_eq!((row, col), (1, 1));
                assert_eq!(&text[range], " 回放 / VOD ");
            }
        }
        let text = "- | 名称 | 值 |\n  |---|---|\n  | 韩语 | 回放 / VOD |\n";
        let caret = text.find("VOD").unwrap() + 3;
        let (raw, rows) = raw_table(text, caret);
        assert!(matches!(
            raw.live_cell(&rows),
            CellState::Matched((1, 1, _))
        ));
    }

    #[test]
    fn quoted_table_markers_still_show_source() {
        let text = "> | 名称 | 值 |\n> |---|---|\n> | 韩语 | 回放 |\n";
        let body = text.find("\n> | 韩语").unwrap() + 1;
        for caret in [text.find("---").unwrap() + 1, body, text.len() - 1] {
            let (mut raw, rows) = raw_table(text, caret);
            for pending in [false, true] {
                raw.pending = pending;
                assert!(matches!(raw.live_cell(&rows), CellState::Source));
            }
        }
    }

    #[test]
    fn delimiter_shaped_body_rows_are_editable_cells() {
        for prefix in ["", "> "] {
            let text = format!("{prefix}| 名称 | 值 |\n{prefix}|---|---|\n{prefix}| --- | --- |\n");
            let caret = text.rfind("---").unwrap() + 3;
            let (mut raw, rows) = raw_table(&text, caret);
            assert_eq!(rows.len(), 2);
            let CellState::Matched((row, col, range)) = raw.live_cell(&rows) else {
                panic!("delimiter-shaped body row must remain editable");
            };
            assert_eq!((row, col), (1, 1));
            assert_eq!(&text[range], " --- ");
            raw.caret = text.find("---").unwrap() + 1;
            assert!(matches!(raw.live_cell(&rows), CellState::Source));
            raw.caret = text.len();
            assert!(matches!(raw.live_cell(&rows), CellState::Outside));
        }
    }

    #[test]
    fn table_trailing_newlines_are_outside_the_table() {
        for table in [
            "| 名称 | 值 |\n|---|---|\n| 韩语 | 回放 |",
            "|  |  |\n|---|---|",
            "> | 名称 | 值 |\n> |---|---|\n> | 韩语 | 回放 |",
        ] {
            for ending in ["\n", "\r\n"] {
                let text = format!("{}{ending}", table.replace('\n', ending));
                let (mut raw, rows) = raw_table(&text, text.len());
                assert_eq!(raw.leaf.end, text.len());
                assert!(matches!(raw.live_cell(&rows), CellState::Outside));
                // 尚未解析出的空行可令同一叶子延伸并标为正文；光标处于缩进中也在表格外。
                raw.block = format!("{text} \t{ending}  ").into();
                raw.leaf.end = raw.block.len();
                raw.caret = raw.leaf.end - 1;
                raw.table = false;
                raw.kind = RawKind::Prose;
                raw.pending = true;
                assert!(matches!(raw.live_cell(&rows), CellState::Outside));
            }
        }
    }

    #[test]
    fn outside_carets_do_not_hide_damaged_tables_or_new_paragraphs() {
        let text = "| 名称 | 值 |\n|---|---|\n| 韩语 | 回放 |\n";
        let (mut raw, rows) = raw_table(text, text.len());
        for changed in [
            text.replacen("---", "bad", 1),
            format!("{text}\n后续正文\n"),
            format!("{text}> \n"),
            format!("{text}| 新增 | 行 |\n"),
        ] {
            raw.block = changed.into();
            raw.leaf.end = raw.block.len();
            raw.caret = raw.leaf.end;
            for pending in [false, true] {
                raw.pending = pending;
                assert!(matches!(raw.live_cell(&rows), CellState::Source));
            }
        }
    }

    #[test]
    fn pending_quoted_table_rows_keep_the_last_valid_layout() {
        let text = "> | 名称 | 值 |\n> |---|---|\n> | 韩语 | 回放 |\n";
        let (mut raw, rows) = raw_table(text, text.find("回放").unwrap());
        let edited = format!("{text}> | 新增 | 内容 |\n");
        raw.caret = edited.find("内容").unwrap();
        raw.leaf.end = edited.len();
        raw.block = edited.into();
        raw.pending = true;
        assert!(matches!(raw.live_cell(&rows), CellState::Pending));
        raw.block = raw.block.replacen("---", "bad", 1).into();
        assert!(matches!(raw.live_cell(&rows), CellState::Source));
    }
}
