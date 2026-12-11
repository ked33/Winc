//! 代码块的排版：按行切分、着色和折行。

use super::*;

/// 返回代码框右上角的复制按钮范围；排版时据此为下方的语言名称留出空间。
pub fn code_copy_button(code: Rect) -> Rect {
    const SIZE: f32 = 28.0;
    Rect::new(code.right() - SIZE - 6.0, code.y + 6.0, SIZE, SIZE)
}

/// 源码编辑器和预览代码块共用的等宽字形：注释用斜体。
pub fn token_font(kind: TokenKind, size: f32) -> Font {
    match kind {
        TokenKind::Comment => Font::mono(size).italic(),
        _ => Font::mono(size),
    }
}

/// 普通代码块的逐行进度；原文和排版条件由调用方在整个续排期间保持不变。
/// 整块着色结果与字节位置随进度保存，缓存被回收也不会从头处理已完成的行。
#[derive(Default)]
pub(super) struct CodeWork {
    layout: Option<CodeLayout>,
    finished: bool,
}

struct CodeLayout {
    pad: f32,
    gutter: f32,
    cell: f32,
    row: Row,
    language: Option<&'static winc_syntax::Language>,
    tokens: Vec<Vec<winc_syntax::Token>>,
    background: usize,
    top: f32,
    first_baseline: Option<f32>,
    next: Option<usize>,
    number: usize,
}

impl CodeWork {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// 至多排一行；行已全部排完后的下一步提交底色、语言名和复制范围。
    /// 不能发布中间结果；背景最终插入本叶段的开头，与同步代码框的绘制顺序相同。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn step(
        &mut self,
        cx: &mut Cx<'_, '_>,
        block: &Block,
        x: f32,
        y: f32,
        width: f32,
        out: &mut Out,
    ) -> Option<Flow> {
        let Block::Code { lang, text, map } = block else {
            unreachable!("代码续排始终使用同一个代码块");
        };
        debug_assert_ne!(lang, "mermaid");
        self.step_parts(cx, lang, text, map, x, y, width, &mut out.items)
    }

    #[allow(clippy::too_many_arguments)]
    fn step_parts(
        &mut self,
        cx: &mut Cx<'_, '_>,
        lang: &str,
        text: &str,
        map: &SourceMap,
        x: f32,
        y: f32,
        width: f32,
        out: &mut Vec<Item>,
    ) -> Option<Flow> {
        if self.finished {
            return None;
        }
        let layout = self.layout.get_or_insert_with(|| {
            let pad = cx.base;
            let size = cx.base * 0.95;
            let line_h = (size * 1.45).round();
            let metrics = cx.frame.metrics(Font::mono(size));
            // 行号栏按完整行数定宽；末尾空行与空代码均沿用 split 的语义。
            let gutter = if cx.line_numbers {
                (text.split('\n').count().to_string().len() + 1) as f32 * metrics.cell
            } else {
                0.0
            };
            let language = winc_syntax::fence_language(lang);
            CodeLayout {
                pad,
                gutter,
                cell: metrics.cell,
                row: Row {
                    room: (width - pad * 2.0 - gutter).max(size),
                    size,
                    line_h,
                    ascent: metrics.ascent,
                    descent: metrics.descent,
                },
                language,
                tokens: language.map_or_else(Vec::new, |l| winc_syntax::highlight_block(l, text)),
                background: out.len(),
                top: y + pad,
                first_baseline: None,
                next: Some(0),
                number: 1,
            }
        });
        if let Some(start) = layout.next {
            let rest = &text[start..];
            let line = if let Some(end) = rest.find('\n') {
                layout.next = Some(start + end + 1);
                &rest[..end]
            } else {
                layout.next = None;
                rest
            };
            let source = map
                .source(start)
                .and_then(|source| u32::try_from(source).ok())
                .unwrap_or(0);
            let piece = cx.code_piece(
                line,
                source,
                line_tokens(&layout.tokens, layout.number - 1),
                layout.row,
            );
            let baseline = layout.top + piece.first_baseline.unwrap_or(0.0);
            layout.first_baseline.get_or_insert(baseline);
            if cx.line_numbers {
                cx.code_number(
                    layout.number,
                    x + layout.pad + layout.gutter - layout.cell,
                    baseline,
                    layout.row.size,
                    layout.cell,
                    out,
                );
            }
            cx.paste(
                &piece,
                x + layout.pad + layout.gutter,
                layout.top,
                source,
                out,
            );
            layout.top += piece.height;
            layout.number += 1;
            return None;
        }
        let rect = cx.code_footer(
            lang,
            layout.language,
            Rect::new(x, y, width, layout.top - y),
            out,
        );
        out.insert(
            layout.background,
            Item::Fill {
                rect,
                color: cx.colors.code_block,
                radius: 6.0,
            },
        );
        // 放在代码后面：按钮盖在文字上。
        out.push(Item::Code {
            rect,
            text: text.into(),
            diagram: false,
            command: runs_in_terminal(lang),
            source: map.source(0).and_then(|at| u32::try_from(at).ok()),
        });
        self.finished = true;
        Some(Flow {
            height: rect.h,
            first_baseline: layout.first_baseline,
        })
    }
}

/// 语言为 `lang`（代码块信息字符串的第一个词）的代码块是否为在终端里运行的命令：shell（`sh`、
/// `bash`、`zsh` 等）、fish 和 PowerShell 的代码块。
///
/// `console` 等写着提示符和输出的会话记录不算：整段送进终端会把提示符和输出当成命令。
pub fn runs_in_terminal(lang: &str) -> bool {
    !lang.eq_ignore_ascii_case("console")
        && winc_syntax::fence(lang).is_some_and(|l| matches!(l.id, "shell" | "fish" | "powershell"))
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
            font: Font::mono(size),

            color: self.colors.code_number,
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
        let mut work = CodeWork::new();
        loop {
            if let Some(flow) = work.step_parts(self, lang, text, map, x, y, width, out) {
                return flow;
            }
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
        let ellipsis = self.frame.measure(Font::ui(size), "…");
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
            width += self.frame.measure(Font::ui(size), &label[end..next]);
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
        let m = self.frame.metrics(Font::ui(size));
        let top = body.bottom().max(code_copy_button(body).bottom()) + inset * 0.5;
        out.push(Item::Text {
            x: body.right() - inset - width,
            baseline: top + m.ascent,
            text: shown.unwrap_or_else(|| label.into()),
            font: Font::ui(size),

            color: self.colors.code_label,
            span: None,
        });
        Rect {
            h: top + m.ascent + m.descent + inset - body.y,
            ..body
        }
    }

    /// 排代码的一行（见 [`Cx::code_line`]），按内容、着色范围和排法缓存。
    ///
    /// 长代码块改一行、在显示原文的大块里打字时，只重排改了的那一行。`source` 是这一行在原文
    /// 中的位置，取出后粘贴时按它挪。
    pub(super) fn code_piece(
        &mut self,
        line: &str,
        source: u32,
        tokens: &[winc_syntax::Token],
        row: Row,
    ) -> Arc<memo::Piece> {
        let key = memo::key(|h| {
            line.hash(h);
            tokens.hash(h);
            row.room.to_bits().hash(h);
            row.size.to_bits().hash(h);
            row.line_h.to_bits().hash(h);
        });
        self.memo.touch(key);
        if let Some(piece) = self.memo.lines.get(&key) {
            return Arc::clone(piece);
        }
        let mut piece = self.isolated(|cx, out| cx.code_line(line, Some(source), tokens, row, out));
        piece.source = source;
        let piece = Arc::new(piece);
        self.memo.lines.insert(key, Arc::clone(&piece));
        piece
    }

    /// 排代码块的一行（坐标从 0 起），太长时在字之间折到下一行；`source` 是这一行在原文中的
    /// 位置（相对顶层块）。
    pub(super) fn code_line(
        &mut self,
        line: &str,
        source: Option<u32>,
        tokens: &[winc_syntax::Token],
        row: Row,
        out: &mut Vec<Item>,
    ) -> Flow {
        let chars: Vec<char> = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        // 颜色和字体都由词法类别决定，注释斜体与源码编辑器一致。
        let mut kinds = vec![TokenKind::Text; chars.len()];
        for token in tokens {
            for kind in &mut kinds[token.start.min(chars.len())..token.end.min(chars.len())] {
                *kind = token.kind;
            }
        }
        // 同一行同一词法类别的字合成一段（`run`）。代码行与原文逐字节相同（制表符换成的空格也是一个
        // 字节），没有不连续之处。各段都从整行中截取：按整行整形，与量出的宽度一致（连续的全角
        // 标点、emoji 之后的间距随上下文变化）。
        let whole: Arc<str> = chars.iter().collect::<String>().into();
        let size = row.size;
        let baseline = |top: f32| top + (row.line_h - row.ascent - row.descent) / 2.0 + row.ascent;
        let flush = |out: &mut Vec<Item>, run: &mut Run, top: f32| {
            if !run.range.is_empty() {
                out.push(Item::Text {
                    x: run.x,
                    baseline: baseline(top),
                    text: TextSlice::new(Arc::clone(&whole), std::mem::take(&mut run.range)),
                    font: token_font(run.kind.unwrap_or(TokenKind::Text), size),
                    color: (self.token)(run.kind.unwrap_or(TokenKind::Text)),
                    span: Some(Span {
                        start: run.start,
                        advances: std::mem::take(&mut run.widths).into(),
                        source: run.source,
                        jumps: None,
                    }),
                });
            }
            run.kind = None;
        };
        let (mut top, mut pen) = (0.0, 0.0);
        let mut run = Run::default();
        let mut byte = 0;
        // emoji 序列的宽度记在第一个字符上，其余字符为 0，不会在序列中间折行。
        let widths = self
            .frame
            .advances_in(Font::mono(size), &whole, 0..whole.len());
        for (i, &c) in chars.iter().enumerate() {
            let w = widths[i];
            if pen + w > row.room && pen > 0.0 {
                flush(out, &mut run, top);
                top += row.line_h;
                pen = 0.0;
            }
            if run.kind.is_some_and(|previous| previous != kinds[i]) {
                flush(out, &mut run, top);
            }
            if run.range.is_empty() {
                run.range = byte as usize..byte as usize;
                run.start = self.chars;
                run.x = pen;
                run.source = source.map(|s| s + byte);
            }
            byte += c.len_utf8() as u32;
            run.kind = Some(kinds[i]);
            run.range.end = byte as usize;
            run.widths.push(w);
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
                font: Font::mono(size),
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

/// 代码行中攒着的同一词法类别的一段。
#[derive(Default)]
struct Run {
    /// 在整行中的字节范围。
    range: std::ops::Range<usize>,
    /// 每个字的宽度。
    widths: Vec<f32>,
    /// 在块文字里的起点（字符）。
    start: usize,
    /// 横坐标。
    x: f32,
    /// 词法类别；还没有字时为 `None`。
    kind: Option<TokenKind>,
    /// 在原文中的位置。
    source: Option<u32>,
}

/// 返回一行的着色范围。
pub(super) fn line_tokens(lines: &[Vec<winc_syntax::Token>], row: usize) -> &[winc_syntax::Token] {
    lines.get(row).map_or(&[], Vec::as_slice)
}
