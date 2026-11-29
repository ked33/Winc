//! 代码块的排版：按行切分、着色和折行。

use super::*;

/// 返回代码框右上角的复制按钮范围；排版时据此为下方的语言名称留出空间。
pub fn code_copy_button(code: Rect) -> Rect {
    const SIZE: f32 = 28.0;
    Rect::new(code.right() - SIZE - 6.0, code.y + 6.0, SIZE, SIZE)
}

/// 源码编辑器和预览代码块共用的等宽字形：注释用斜体。
pub fn token_font(kind: TokenKind) -> FontKind {
    match kind {
        TokenKind::Comment => FontKind::MonoItalic,
        _ => FontKind::Mono,
    }
}

impl Cx<'_, '_> {
    /// 代码块内的行号右对齐，不属于可选择、复制的正文；静态和编辑中的代码框共用。
    pub(super) fn code_number(
        &self,
        number: usize,
        right: f32,
        baseline: f32,
        size: f32,
        cell: f32,
        out: &mut Vec<Item>,
    ) {
        let number = number.to_string();
        out.push(Item::Text {
            x: right - number.len() as f32 * cell,
            baseline,
            text: number.into(),
            font: FontKind::Mono,
            faux: Faux::default(),
            size,
            color: self.colors.muted.alpha(self.colors.muted.a * 0.6),
            span: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn code(
        &mut self,
        lang: &str,
        text: &str,
        map: &SourceMap,
        x: f32,
        y: f32,
        width: f32,
        out: &mut Vec<Item>,
    ) -> Flow {
        let pad = self.base;
        let size = self.base * 0.95;
        let line_h = (size * 1.45).round();
        let m = self.frame.metrics(FontKind::Mono, size);
        // 行号栏：容得下最大行号的位数，与代码之间隔一个字宽。
        let count = text.split('\n').count();
        let gutter = match self.line_numbers {
            true => (count.to_string().len() + 1) as f32 * m.cell,
            false => 0.0,
        };
        let room = (width - pad * 2.0 - gutter).max(size);
        let language = winc_syntax::fence_language(lang);
        let mut state = language.map_or(winc_syntax::LineState::Normal, |l| l.start_state());
        let bg_at = out.len();
        let mut top = y + pad;
        let mut first_baseline = None;
        let row = Row {
            room,
            size,
            line_h,
            ascent: m.ascent,
            descent: m.descent,
        };
        let mut line_start = 0;
        for (n, line) in text.split('\n').enumerate() {
            let source = map.source(line_start).and_then(|s| u32::try_from(s).ok());
            line_start += line.len() + 1;
            let source = source.unwrap_or(0);
            let piece = self.code_piece(line, source, language, &mut state, row);
            let baseline = top + piece.first_baseline.unwrap_or(0.0);
            first_baseline.get_or_insert(baseline);
            if self.line_numbers {
                self.code_number(
                    n + 1,
                    x + pad + gutter - m.cell,
                    baseline,
                    size,
                    m.cell,
                    out,
                );
            }
            self.paste(&piece, x + pad + gutter, top, source, out);
            top += piece.height;
        }
        let rect = self.code_footer(lang, language, Rect::new(x, y, width, top - y), out);
        out.insert(
            bg_at,
            Item::Fill {
                rect,
                color: self.colors.code_block,
                radius: 6.0,
            },
        );
        // 放在代码后面：按钮盖在文字上。
        out.push(Item::Code {
            rect,
            text: text.into(),
            diagram: false,
        });
        Flow {
            height: rect.h,
            first_baseline,
        }
    }

    /// 在最后一行之下右对齐显示语言，返回含底部留白的完整代码框。
    /// 装饰文字不进入正文及原文映射，复制、查找和选择仍使用代码本身。
    pub(super) fn code_footer(
        &mut self,
        name: &str,
        language: Option<&winc_syntax::Language>,
        body: Rect,
        out: &mut Vec<Item>,
    ) -> Rect {
        let label = match (language, name) {
            (Some(language), _) => language.name,
            (None, "") => "Plain Text",
            (None, name) => name,
        };
        let size = self.base * 0.75;
        let inset = self.base * 0.65;
        let room = body.w - 2.0 * inset;
        let ellipsis = self.frame.measure(FontKind::Ui, size, "…");
        let mut width = 0.0;
        let mut end = 0;
        let mut prefix = (0, 0.0);
        let mut shown = None;
        // 使用绘字时相同的单字/emoji 序列度量，超长的自定义标识只量到填满当前栏为止。
        for unit in winc_emoji::units(label) {
            let next = end
                + match unit {
                    winc_emoji::Unit::Char(c) => c.len_utf8(),
                    winc_emoji::Unit::Sequence(s) => s.len(),
                };
            width += self.frame.measure(FontKind::Ui, size, &label[end..next]);
            if width > room {
                if ellipsis > room {
                    return Rect {
                        h: body.h + self.base,
                        ..body
                    };
                }
                shown = Some(format!("{}…", &label[..prefix.0]).into());
                width = prefix.1 + ellipsis;
                break;
            }
            end = next;
            if width + ellipsis <= room {
                prefix = (end, width);
            }
        }
        let m = self.frame.metrics(FontKind::Ui, size);
        let top = body.bottom().max(code_copy_button(body).bottom()) + inset * 0.5;
        out.push(Item::Text {
            x: body.right() - inset - width,
            baseline: top + m.ascent,
            text: shown.unwrap_or_else(|| label.into()),
            font: FontKind::Ui,
            faux: Faux::default(),
            size,
            color: self.colors.muted,
            span: None,
        });
        Rect {
            h: top + m.ascent + m.descent + inset - body.y,
            ..body
        }
    }

    /// 排代码的一行（见 [`Cx::code_line`]），按内容、行首的词法状态和排法缓存。
    ///
    /// 长代码块改一行、在显示原文的大块里打字时，只重排改了的那一行。`source` 是这一行在原文
    /// 中的位置，取出后粘贴时按它挪；`state` 换成行末的词法状态。
    pub(super) fn code_piece(
        &mut self,
        line: &str,
        source: u32,
        language: Option<&'static winc_syntax::Language>,
        state: &mut winc_syntax::LineState,
        row: Row,
    ) -> Arc<memo::Piece> {
        let key = memo::key(|h| {
            line.hash(h);
            state.hash(h);
            language.map(|l| l.id).hash(h);
            row.room.to_bits().hash(h);
            row.size.to_bits().hash(h);
            row.line_h.to_bits().hash(h);
        });
        self.memo.touch(key);
        if let Some((piece, next)) = self.memo.lines.get(&key) {
            *state = *next;
            return Arc::clone(piece);
        }
        let mut piece =
            self.isolated(|cx, out| cx.code_line(line, Some(source), language, state, row, out));
        piece.source = source;
        let piece = Arc::new(piece);
        self.memo.lines.insert(key, (Arc::clone(&piece), *state));
        piece
    }

    /// 排代码块的一行（坐标从 0 起），太长时在字之间折到下一行；`source` 是这一行在原文中的
    /// 位置（相对顶层块），`state` 是行首的词法状态，排完换成行末的。
    pub(super) fn code_line(
        &mut self,
        line: &str,
        source: Option<u32>,
        language: Option<&'static winc_syntax::Language>,
        state: &mut winc_syntax::LineState,
        row: Row,
        out: &mut Vec<Item>,
    ) -> Flow {
        let mut chars: Vec<char> = line.chars().collect();
        let mut tokens = Vec::new();
        // 过长的行不着色，行末的状态沿用行首的，与编辑区对长行的处理相同：词法分析的耗时不随
        // 一行的长度无限增长。
        if let Some(language) = language.filter(|_| chars.len() <= winc_syntax::MAX_LINE_CHARS) {
            *state = winc_syntax::highlight_line(language, &chars, *state, &mut tokens);
        }
        // 先按原文着色，再把制表符排成空格；Shell 的 <<- 结束行会区分两者。
        for c in &mut chars {
            if *c == '\t' {
                *c = ' ';
            }
        }
        // 同一词法类别的字合成一段，`run` 是攒着的一段：文字、每个字的宽度、在块文字里的
        // 起点、横坐标、词法类别、在原文中的位置。代码行与原文逐字节相同（制表符换成的空格也是
        // 一个字节），没有不连续之处。
        let size = row.size;
        let baseline = |top: f32| top + (row.line_h - row.ascent - row.descent) / 2.0 + row.ascent;
        let flush = |out: &mut Vec<Item>,
                     run: &mut (String, Vec<f32>, usize, f32, Option<TokenKind>, Option<u32>),
                     top: f32| {
            if !run.0.is_empty() {
                let kind = run.4.unwrap_or(TokenKind::Text);
                out.push(Item::Text {
                    x: run.3,
                    baseline: baseline(top),
                    text: std::mem::take(&mut run.0).into(),
                    font: token_font(kind),
                    faux: Faux::default(),
                    size,
                    color: (self.token)(kind),
                    span: Some(Span {
                        start: run.2,
                        advances: std::mem::take(&mut run.1).into(),
                        source: run.5,
                        jumps: None,
                    }),
                });
            }
            run.4 = None;
        };
        let (mut top, mut pen) = (0.0, 0.0);
        let mut run = (String::new(), Vec::new(), 0, 0.0, None, None);
        let mut byte = 0;
        // emoji 序列的宽度记在第一个字符上，其余字符为 0，不会在序列中间折行。
        let widths = self
            .frame
            .advances_faux(FontKind::Mono, Faux::default(), size, &chars);
        let mut token = 0;
        for (i, &c) in chars.iter().enumerate() {
            while tokens.get(token).is_some_and(|t| t.end <= i) {
                token += 1;
            }
            let kind = tokens
                .get(token)
                .filter(|t| t.start <= i)
                .map_or(TokenKind::Text, |t| t.kind);
            let w = widths[i];
            if pen + w > row.room && pen > 0.0 {
                flush(out, &mut run, top);
                top += row.line_h;
                pen = 0.0;
            }
            if run.4.is_some_and(|previous| previous != kind) {
                flush(out, &mut run, top);
            }
            if run.0.is_empty() {
                run.2 = self.chars;
                run.3 = pen;
                run.5 = source.map(|s| s + byte);
            }
            byte += c.len_utf8() as u32;
            run.4 = Some(kind);
            run.0.push(c);
            run.1.push(w);
            self.text.push(c);
            self.chars += 1;
            pen += w;
        }
        flush(out, &mut run, top);
        // 空行留一段没有字的文字：光标在空行上时也有位置可画，块文字里也占一个换行。
        if chars.is_empty() {
            out.push(Item::Text {
                x: 0.0,
                baseline: baseline(0.0),
                text: "".into(),
                font: FontKind::Mono,
                faux: Faux::default(),
                size,
                color: (self.token)(TokenKind::Text),
                span: Some(Span {
                    start: self.chars,
                    advances: Arc::new([]),
                    source,
                    jumps: None,
                }),
            });
        }
        // 块文字里空行也占一个换行。
        self.text.push('\n');
        self.chars += 1;
        Flow {
            height: top + row.line_h,
            first_baseline: Some(baseline(0.0)),
        }
    }
}
