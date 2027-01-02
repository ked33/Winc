//! 代码块的排版：按行切分、着色和折行。

use super::*;

const CODE_BUTTON_SIZE: f32 = 28.0;
const CODE_BUTTON_INSET: f32 = 6.0;
pub(super) const CODE_TOOLBAR_HEIGHT: f32 = CODE_BUTTON_SIZE + CODE_BUTTON_INSET * 2.0;

/// 返回代码框右上角的复制按钮范围。
pub fn code_copy_button(code: Rect) -> Rect {
    Rect::new(
        code.right() - CODE_BUTTON_SIZE - CODE_BUTTON_INSET,
        code.y + CODE_BUTTON_INSET,
        CODE_BUTTON_SIZE,
        CODE_BUTTON_SIZE,
    )
}

/// 返回代码框首行左侧的折叠/展开按钮范围，与 [`code_copy_button`] 位于同一工具行。
pub fn code_fold_button(code: Rect) -> Rect {
    Rect::new(
        code.x + CODE_BUTTON_INSET,
        code.y + CODE_BUTTON_INSET,
        CODE_BUTTON_SIZE,
        CODE_BUTTON_SIZE,
    )
}

/// 返回代码块的内容哈希（见 [`Cx::toggle_id`]）；忽略行尾 `\r`，与编辑态原文保持一致。
pub(super) fn code_id(text: &str) -> u64 {
    memo::key(|h| {
        b"code".hash(h);
        for line in text.split('\n') {
            line.strip_suffix('\r').unwrap_or(line).hash(h);
            b'\n'.hash(h);
        }
    })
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
    char_start: usize,
    id: u64,
    folded: bool,
    pad: f32,
    gutter: f32,
    cell: f32,
    row: Row,
    tokens: Vec<Vec<winc_syntax::Token>>,
    numbers: Vec<Item>,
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

    /// 至多排一行；行已全部排完后的下一步提交底色和复制范围。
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
        self.step_parts(
            cx,
            lang,
            text,
            map,
            x,
            y,
            width,
            false,
            &mut out.items,
            &mut out.scrolls,
        )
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
        force_open: bool,
        out: &mut Vec<Item>,
        scrolls: &mut Vec<Scroller>,
    ) -> Option<Flow> {
        if self.finished {
            return None;
        }
        let layout = match &mut self.layout {
            Some(layout) => layout,
            None => {
                let id = cx.toggle_id(code_id(text));
                let folded = !force_open && cx.toggled.contains(&id);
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
                // 折叠时只着色、排版第一逻辑行，保留它的折行和原文位置；复制仍用全文。
                let visible = if folded {
                    text.split_once('\n').map_or(text, |(line, _)| line)
                } else {
                    text
                };
                let language = winc_syntax::fence_language(lang);
                let tokens = match language {
                    Some(l) => winc_syntax::highlight_block(l, visible),
                    None => Vec::new(),
                };
                self.layout.insert(CodeLayout {
                    char_start: cx.chars,
                    id,
                    folded,
                    pad,
                    gutter,
                    cell: metrics.cell,
                    row: Row {
                        room: if cx.code_wrap {
                            (width - pad * 2.0 - gutter).max(size)
                        } else {
                            f32::INFINITY
                        },
                        size,
                        line_h,
                        ascent: metrics.ascent,
                        descent: metrics.descent,
                    },
                    tokens,
                    numbers: Vec::new(),
                    background: out.len(),
                    top: y + pad.max(CODE_TOOLBAR_HEIGHT),
                    first_baseline: None,
                    next: Some(0),
                    number: 1,
                })
            }
        };
        if let Some(start) = layout.next {
            let rest = &text[start..];
            let line = if let Some(end) = rest.find('\n') {
                layout.next = (!layout.folded).then_some(start + end + 1);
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
                    &mut layout.numbers,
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
        let number_count = layout.numbers.len();
        out.splice(
            layout.background..layout.background,
            std::mem::take(&mut layout.numbers),
        );
        let mut rect = cx.code_footer(Rect::new(x, y, width, layout.top - y));
        out.insert(
            layout.background,
            Item::Fill {
                rect,
                color: cx.colors.code_block,
                radius: 6.0,
            },
        );
        if !cx.code_wrap {
            let start = layout.background + 1 + number_count;
            let room = (width - layout.pad * 2.0 - layout.gutter).max(layout.row.size);
            rect.h += push_code_scroller(
                out,
                start..out.len(),
                Rect::new(x + layout.pad + layout.gutter, y, room, rect.h),
                cx.colors.code_block,
                scrolls,
            );
            if let Item::Fill {
                rect: background, ..
            } = &mut out[layout.background]
            {
                *background = rect;
            }
        }
        // 放在代码后面：按钮盖在文字上。
        let char_end = if cx.chars > layout.char_start && cx.text.ends_with('\n') {
            cx.chars - 1
        } else {
            cx.chars
        };
        out.push(Item::Code {
            chars: layout.char_start..char_end,
            rect,
            text: text.into(),
            diagram: false,
            command: runs_in_terminal(lang),
            source: map.source(0).and_then(|at| u32::try_from(at).ok()),
            fold: Some((layout.id, layout.folded)),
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
        force_open: bool,
        out: &mut Vec<Item>,
        scrolls: &mut Vec<Scroller>,
    ) -> Flow {
        let mut work = CodeWork::new();
        loop {
            let next =
                work.step_parts(self, lang, text, map, x, y, width, force_open, out, scrolls);
            if let Some(flow) = next {
                return flow;
            }
        }
    }

    /// 代码框底部只保留正常内边距；语言名称由顶部交互控件绘制，不进入代码内容和原文映射。
    pub(super) fn code_footer(&self, body: Rect) -> Rect {
        Rect {
            h: body.h + self.base,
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
        self.memo.remember(key, &piece, true);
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
        let mut kinds = vec![(TokenKind::Text, TokenScope::PLAIN); chars.len()];
        for token in tokens {
            for kind in &mut kinds[token.start.min(chars.len())..token.end.min(chars.len())] {
                *kind = (token.kind, token.scope);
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
                let (kind, scope) = run.kind.unwrap_or((TokenKind::Text, TokenScope::PLAIN));
                out.push(Item::Text {
                    x: run.x,
                    baseline: baseline(top),
                    text: TextSlice::new(Arc::clone(&whole), std::mem::take(&mut run.range)),
                    font: token_font(kind, size),
                    color: (self.token)(kind, scope),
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
                color: (self.token)(TokenKind::Text, TokenScope::PLAIN),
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
    kind: Option<(TokenKind, TokenScope)>,
    /// 在原文中的位置。
    source: Option<u32>,
}

/// 未折行的代码块超出显示宽度 `rect.w` 时登记横向滚动区域，返回底部新增的滚动条高度。
pub(super) fn push_code_scroller(
    items: &[Item],
    range: std::ops::Range<usize>,
    rect: Rect,
    bg: Color,
    scrolls: &mut Vec<Scroller>,
) -> f32 {
    let max_right = items[range.clone()]
        .iter()
        .map(Item::span_x)
        .map(|(_, right)| right)
        .fold(rect.x, f32::max);
    let content = (max_right - rect.x).max(0.0);
    if content <= rect.w + 0.5 {
        return 0.0;
    }
    scrolls.push(Scroller {
        items: u32::try_from(range.start).unwrap_or(u32::MAX)
            ..u32::try_from(range.end).unwrap_or(u32::MAX),
        rect: Rect::new(rect.x, rect.y, rect.w, rect.h + SCROLL_BAR_ROOM),
        content,
        bg: Some(bg),
    });
    SCROLL_BAR_ROOM
}

/// 返回一行的着色范围。
pub(super) fn line_tokens(lines: &[Vec<winc_syntax::Token>], row: usize) -> &[winc_syntax::Token] {
    lines.get(row).map_or(&[], Vec::as_slice)
}
