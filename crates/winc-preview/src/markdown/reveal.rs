//! 可编辑预览中光标所在段落或标题的排版：保留样式、原文位置和输入法组字，
//! 常规格式标记始终隐藏，点击和移动光标不改变文字外观；公式保留源码编辑能力。
//!
//! 按当前原文解析，不等待后台解析；标记隐藏后文字仍逐字对应原文，编辑作用于源文档。

use std::borrow::Cow;
use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

use super::{Block, IMAGE_MARK, Inline, Markdown, Run, SourceMap, Style, emphasis, parse};

/// 返回光标所在的段落或标题按原文 `text` 生成的块。
///
/// `text` 是叶子块的原文，续行带有引用的 `>` 和列表的缩进；`caret` 是光标相对 `text` 的
/// 字节偏移，用于定位输入空格和组字；`insert` 是输入法组字，排在光标处并加下划线，每个字都对应
/// 光标的原文位置。
/// 对照以 `text` 的开头为准（`Inline::source` 为 0）；原文已不是段落时逐字显示，不带样式。
pub fn reveal(text: &str, caret: Option<usize>, insert: Option<&str>) -> Block {
    reveal_with_defs(text, caret, insert, "")
}

/// 同 [`reveal`]，额外附加文档的链接引用定义，使引用式链接和图片保持样式。
pub fn reveal_with_defs(
    text: &str,
    caret: Option<usize>,
    insert: Option<&str>,
    link_defs: &str,
) -> Block {
    reveal_leaf(text, caret, insert, link_defs, |lines, _| {
        Block::Paragraph(lines.verbatim())
    })
}

/// 解析赶上当前版本之前更新正文或单元格。生成目录和 HTML 容器交给完整解析结果，调用方可保留原排版。
pub fn reveal_pending(text: &str, caret: Option<usize>, insert: Option<&str>) -> Option<Block> {
    reveal_leaf(text, caret, insert, "", |lines, parsed| {
        let generated = !parsed.toc_blocks.is_empty() || parsed.leaves.iter().any(|leaf| leaf.html);
        (!generated).then(|| Block::Paragraph(lines.verbatim()))
    })
}

fn reveal_leaf<T: From<Block>>(
    text: &str,
    caret: Option<usize>,
    insert: Option<&str>,
    link_defs: &str,
    fallback: impl FnOnce(&Lines<'_>, &Markdown) -> T,
) -> T {
    let lines = Lines::strip(text);
    let plain = &lines.plain;
    // 去掉引用标记后没有内容（只输入了 `>`）：逐字显示原文，光标仍有位置可落。
    if plain.trim().is_empty() && !text.trim().is_empty() {
        let mut out = Out::default();
        for (i, c) in text.trim_end_matches(['\n', '\r']).char_indices() {
            out.push(c, Style::default(), Some(i));
        }
        return Block::Paragraph(Inline {
            text: out.text,
            runs: out.runs,
            map: out.map,
            ..Inline::default()
        })
        .into();
    }
    // 空段落（块之间多出的空行）上组字：只有组字的文字。
    if text.trim().is_empty()
        && let (Some(_), Some(insert)) = (caret, insert)
    {
        let mut out = Out {
            insert: Some((0, insert.to_owned())),
            ..Out::default()
        };
        out.flush();
        return Block::Paragraph(Inline {
            text: out.text,
            runs: out.runs,
            map: out.map,
            ..Inline::default()
        })
        .into();
    }
    let combined;
    let input = if link_defs.is_empty() {
        plain
    } else {
        combined = format!("{plain}\n\n{link_defs}");
        combined.as_str()
    };
    let parsed = parse(input);
    let (heading, inline) = match parsed.blocks.as_slice() {
        [Block::Paragraph(inline)] => (None, inline),
        [Block::Heading(level, inline)] => (Some(*level), inline),
        _ => return fallback(&lines, &parsed),
    };
    let base = parsed.ranges.first().map_or(0, |r| r.start) + inline.source;
    let inline = reveal_parsed(&lines, caret, insert, inline, base);
    match heading {
        Some(level) => Block::Heading(level, inline),
        None => Block::Paragraph(inline),
    }
    .into()
}

/// 以同一版本的已解析行内内容生成活动段落或单元格，保留文档级引用和原来的行内语法环境。
///
/// `text` 是当前叶子或单元格的原文；`source_start` 是它在 `inline` 所属顶层块中的起点。
/// 不重新将单元格当独立 Markdown 块解析，因此 `- `、引用图片和行内 HTML 不会因点击展开
/// 源码。返回段落的对照相对于 `text`；标题层级由调用方从原块恢复。
///
/// 调用方必须保证 `inline` 与 `text` 来自同一版本；原文已改变而解析尚未更新时应保留原布局。
/// 对照超出当前片段时回到按当前原文解析，避免使用失效的字节位置。
pub fn reveal_with_inline(
    text: &str,
    caret: Option<usize>,
    insert: Option<&str>,
    inline: &Inline,
    source_start: usize,
) -> Block {
    let Some(base) = inline.source.checked_sub(source_start) else {
        return reveal(text, caret, insert);
    };
    if inline.map.0.iter().any(|anchor| {
        let start = base + anchor.source as usize;
        let end = start + anchor.len as usize;
        !text.is_char_boundary(start) || !text.is_char_boundary(end)
    }) {
        return reveal(text, caret, insert);
    }
    // 现有对照已经包含列表、引用和换行前缀；不要再次剥离并改变其语法环境。
    let lines = Lines {
        plain: Cow::Borrowed(text),
        starts: vec![(0, 0)],
    };
    Block::Paragraph(reveal_parsed(&lines, caret, insert, inline, base))
}

fn reveal_parsed(
    lines: &Lines<'_>,
    caret: Option<usize>,
    insert: Option<&str>,
    inline: &Inline,
    base: usize,
) -> Inline {
    let plain = &lines.plain;
    let elements = elements(plain);
    let mut out = Out {
        insert: caret.zip(insert).map(|(at, text)| (at, text.to_owned())),
        ..Out::default()
    };
    let caret = caret.map(|c| lines.to_plain(c));
    let anchors = &inline.map.0;
    // 已写入的文字和已处理的原文（相对 `plain`）的末尾位置。
    let (mut t, mut s) = (0, 0);
    let emit = |out: &mut Out, gap: Range<usize>, made: Range<usize>| {
        out.gap(plain, gap, &elements, caret, lines);
        out.copy(inline, made, None, &elements, caret);
    };
    for a in anchors {
        let (at, src, len) = (a.text as usize, base + a.source as usize, a.len as usize);
        emit(&mut out, s..src.max(s), t..at.max(t));
        t = t.max(at);
        s = s.max(src);
        if len > 0 {
            out.copy(inline, at..at + len, Some((src, lines)), &elements, caret);
            t = at + len;
            s = s.max(src + len);
        } else {
            // emoji、HTML 实体、图片等生成文字由对应点定位；隐藏标记后仍必须保留该点。
            let source = lines.to_text(src);
            if out.insert.as_ref().is_some_and(|(at, _)| source >= *at) {
                out.flush();
            }
            out.map.push(out.text.len(), source, 0);
        }
    }
    emit(&mut out, s..plain.len(), t..inline.text.len());
    out.flush();
    let mut images = inline.images.clone();
    for ((at, _), image) in inline.text.match_indices(IMAGE_MARK).zip(&mut images) {
        if let Some(start) = inline.map.source(at) {
            let start = base + start;
            let end = (start + image.source_len as usize).min(plain.len());
            let len = lines.to_text(end).saturating_sub(lines.to_text(start));
            image.source_len = u32::try_from(len).unwrap_or(0);
        }
    }
    Inline {
        text: out.text,
        runs: out.runs,
        links: inline.links.clone(),
        link_titles: inline.link_titles.clone(),
        colors: inline.colors.clone(),
        images,
        align: inline.align,
        map: out.map,
        ids: inline.ids.clone(),
        source: 0,
    }
}

/// 可编辑预览中删除选区 `selected`（相对 `text` 的字节范围）时，如果选区覆盖了某个链接的
/// 全部可见文字，则把删除范围扩展到包含该链接隐藏的语法标记（如 `[` 与 `](url)`），避免留下
/// 空壳链接。无需扩展时返回 `None`。
pub fn expand_deleted_links(text: &str, selected: Range<usize>) -> Option<Range<usize>> {
    if selected.is_empty() || selected.end > text.len() {
        return None;
    }
    let mut out = selected.clone();
    let mut active: Option<(Range<usize>, Option<Range<usize>>)> = None;
    let input = emphasis::Input::new(text);
    for (event, range) in input.events() {
        match event {
            Event::Start(Tag::Link { .. }) => {
                active = Some((range, None));
            }
            Event::End(TagEnd::Link) => {
                if let Some((link, Some(visible))) = active.take()
                    && selected.start <= visible.start
                    && selected.end >= visible.end
                {
                    out.start = out.start.min(link.start);
                    out.end = out.end.max(link.end);
                }
            }
            Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::HardBreak => {
                if let Some((_, visible)) = &mut active {
                    match visible {
                        Some(v) => {
                            v.start = v.start.min(range.start);
                            v.end = v.end.max(range.end);
                        }
                        None => *visible = Some(range),
                    }
                }
            }
            _ => {}
        }
    }
    // 引用式链接（`[文字][ref]` 或 `[文字][]`）的定义常在文末，单行切片解析不到时按语法补齐。
    if out == selected {
        let before = &text[..selected.start];
        let after = &text[selected.end..];
        if before.ends_with('[')
            && !before.ends_with("![")
            && let Some(rest) = after.strip_prefix("][")
            && let Some(close) = rest.find(']')
            && !rest[..close].contains(['[', '\n', '\r'])
        {
            return Some(selected.start - 1..selected.end + 2 + close + 1);
        }
    }
    (out != selected).then_some(out)
}

/// 带标记的行内元素在 `plain` 中的字节范围。
///
/// 包括强调、粗体、删除线、高亮、链接、图片、行内代码、公式、HTML 标签和脚注引用。
fn elements(plain: &str) -> Vec<Range<usize>> {
    let mut elements = Vec::new();
    // 行内代码和公式里的 `==` 是文字，不高亮。
    let mut code = Vec::new();
    let input = emphasis::Input::new(plain);
    for (event, range) in input.events() {
        match &event {
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {
                code.push(range.clone());
            }
            _ => {}
        }
        if matches!(
            &event,
            Event::Start(
                Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            ) | Event::Code(_)
                | Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::InlineHtml(_)
                | Event::FootnoteReference(_)
        ) {
            elements.push(range);
        }
    }
    elements.extend(
        super::mark::pairs(plain, |at| {
            code.iter().any(|range| range.contains(&at)) || super::mark::escaped(plain, at)
        })
        .into_iter()
        .map(|[open, close]| open.start..close.end),
    );
    elements
}

/// 返回包含位置 `at` 的最内层元素。
fn innermost(elements: &[Range<usize>], at: usize) -> Option<&Range<usize>> {
    elements
        .iter()
        .filter(|e| e.contains(&at))
        .min_by_key(|e| e.len())
}

/// 返回光标是否接触 `range`：位于其中或紧贴其两端。
fn touches(range: &Range<usize>, caret: Option<usize>) -> bool {
    caret.is_some_and(|c| range.start <= c && c <= range.end)
}

/// 去掉续行开头引用 `>` 和缩进后的原文，以及它与原文的对应关系。
pub(super) struct Lines<'a> {
    pub(super) plain: Cow<'a, str>,
    /// 各行在 `plain` 和原文中的起点（字节偏移）。
    starts: Vec<(usize, usize)>,
}

impl Lines<'_> {
    /// 返回去掉续行开头 `>` 和缩进后的文字，并记下各行在两个字符串中的起点。
    pub(super) fn strip(text: &str) -> Lines<'_> {
        let mut plain = String::with_capacity(text.len());
        let mut starts = Vec::new();
        let mut start = 0;
        for (i, line) in text.split('\n').enumerate() {
            // 段落续行开头的 `>` 只能视为引用标记，否则该行将开始一个新的引用。
            let skip = if i == 0 {
                0
            } else {
                plain.push('\n');
                let mut at = 0;
                let bytes = line.as_bytes();
                while let Some(&b) = bytes.get(at) {
                    if !matches!(b, b' ' | b'\t' | b'>') {
                        break;
                    }
                    at += 1;
                }
                at
            };
            starts.push((plain.len(), start + skip));
            plain.push_str(&line[skip..]);
            start += line.len() + 1;
        }
        Lines {
            plain: Cow::Owned(plain),
            starts,
        }
    }

    /// 返回 `plain` 中的位置在原文中的位置；行间的换行对应原文的换行。
    pub(super) fn to_text(&self, at: usize) -> usize {
        let i = self
            .starts
            .partition_point(|&(p, _)| p <= at)
            .saturating_sub(1);
        let (p, t) = self.starts[i];
        t + (at - p)
    }

    /// 返回原文中的位置在 `plain` 中的位置；位于已去掉的行首标记中时取该行的开头。
    fn to_plain(&self, at: usize) -> usize {
        let i = self.starts.partition_point(|&(_, t)| t <= at);
        let Some(line) = i.checked_sub(1) else {
            return 0;
        };
        let (p, t) = self.starts[line];
        let next = self.starts.get(i).map_or(usize::MAX, |&(p, _)| p);
        (p + (at - t)).min(next)
    }

    /// 返回按原文逐字显示、保留换行且不带样式的文字。
    fn verbatim(&self) -> Inline {
        let mut out = Out::default();
        let text = self.plain.trim_end_matches(['\n', '\r']);
        for (i, c) in text.char_indices() {
            if c != '\r' {
                out.push(c, Style::default(), Some(self.to_text(i)));
            }
        }
        Inline {
            text: out.text,
            runs: out.runs,
            map: out.map,
            ..Inline::default()
        }
    }
}

/// 拼接生成的文字。
#[derive(Default)]
struct Out {
    text: String,
    runs: Vec<Run>,
    map: SourceMap,
    /// 尚未写入的输入法组字及其在原文中的位置；写入到原文位置不小于该值的第一个字符之前。
    insert: Option<(usize, String)>,
}

impl Out {
    fn push(&mut self, c: char, style: Style, source: Option<usize>) {
        if source.is_some_and(|s| self.insert.as_ref().is_some_and(|(at, _)| s >= *at)) {
            self.flush();
        }
        let at = self.text.len();
        self.text.push(c);
        match self.runs.last_mut() {
            Some(run) if run.style == style => run.end = self.text.len(),
            _ => self.runs.push(Run {
                end: self.text.len(),
                style,
            }),
        }
        if let Some(source) = source {
            self.map.push(at, source, c.len_utf8());
        }
    }

    /// 写入输入法组字（加下划线）。组字的字都对应光标的原文位置，排版后据此找到组字。
    fn flush(&mut self) {
        if let Some((at, text)) = self.insert.take() {
            self.map.push(self.text.len(), at, 0);
            let style = Style {
                flags: Style::UNDERLINE,
                ..Style::default()
            };
            for c in text.chars() {
                self.push(c, style, None);
            }
        }
    }

    /// 写入原有的文字 `range`（样式不变）；`source` 是 `range` 在 `plain` 中的起点及对照。
    ///
    /// 由原文生成的文字没有起点；公式接触光标时仍允许编辑 LaTeX 原文。
    fn copy(
        &mut self,
        inline: &Inline,
        range: Range<usize>,
        source: Option<(usize, &Lines<'_>)>,
        elements: &[Range<usize>],
        caret: Option<usize>,
    ) {
        let mut runs = inline.runs().skip_while(|(r, _)| r.end <= range.start);
        let mut run = runs.next();
        for (i, c) in inline.text[range.clone()].char_indices() {
            let at = range.start + i;
            while let Some((r, _)) = &run
                && r.end <= at
            {
                run = runs.next();
            }
            let mut style = run.as_ref().map_or(Style::default(), |(_, s)| *s);
            if style.has(Style::MATH)
                && source
                    .and_then(|(s, _)| innermost(elements, s + i))
                    .is_some_and(|e| touches(e, caret))
            {
                style.flags = (style.flags & !Style::MATH) | Style::CODE;
            }
            self.push(c, style, source.map(|(s, lines)| lines.to_text(s + i)));
        }
    }

    /// 常规标记不显示；保留公式编辑与光标处段首、行尾的输入空白。
    fn gap(
        &mut self,
        plain: &str,
        gap: Range<usize>,
        elements: &[Range<usize>],
        caret: Option<usize>,
        lines: &Lines<'_>,
    ) {
        let mut chars = plain[gap.clone()].char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let at = gap.start + i;
            if let Some(element) = innermost(elements, at) {
                // 公式仍可切入 LaTeX 原文编辑；常见行内样式与标题标记始终隐藏。
                if plain[element.clone()].starts_with('$') && touches(element, caret) {
                    self.push(
                        c,
                        Style {
                            flags: Style::SYNTAX,
                            link: 0,
                            color: 0,
                            background: 0,
                        },
                        Some(lines.to_text(at)),
                    );
                }
                continue;
            }
            if !matches!(c, ' ' | '\t') {
                continue;
            }
            let from = plain[..at].trim_end_matches([' ', '\t']).len();
            let to = at + plain[at..].len() - plain[at..].trim_start_matches([' ', '\t']).len();
            let edge = from == 0 || to == plain.len() || plain[to..].starts_with(['\n', '\r']);
            let visible = edge && touches(&(from..to), caret);
            let mut push = |i: usize, c: char| {
                let at = gap.start + i;
                if visible && innermost(elements, at).is_none() {
                    self.push(c, Style::default(), Some(lines.to_text(at)));
                }
            };
            push(i, c);
            while let Some(&(i, c)) = chars.peek() {
                if !matches!(c, ' ' | '\t') {
                    break;
                }
                chars.next();
                push(i, c);
            }
        }
    }
}

#[cfg(test)]
mod tests;
