//! 可编辑的预览中行内格式的切换：为选中的文字添加或移除粗体、斜体、行内代码、删除线、高亮的标记。
//!
//! 常规格式切换只读取所在行；整段行内格式切换、预览输入和复制按解析后的标记定位边界。

use std::ops::Range;

use pulldown_cmark::{Event, Tag};

mod span;
pub use span::{InlineSpan, inline_span_at};

#[cfg(test)]
mod tests;

/// 切换格式要做的修改：将一行中的 `range` 替换为 `text`，之后选中 `select`。
///
/// 位置均为该行中的字节偏移；`select` 按修改之后的文字计算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toggle {
    /// 被替换的范围。
    pub range: Range<usize>,
    /// 替换成的文字。
    pub text: String,
    /// 修改之后的选区；起止相同时为光标。
    pub select: Range<usize>,
}

/// 返回退格时应越过的隐藏行内标记之前的位置（字节偏移）。
///
/// 只在光标前紧贴格式符号时解析当前行；用预览自身的原文映射区分真实标记和转义、
/// 未闭合标记、代码里的字面符号。普通文字删除不解析，调用方仍负责删除前一字素或合并段落。
pub fn before_hidden_marks(line: &str, caret: usize) -> Option<usize> {
    if !line
        .as_bytes()
        .get(caret.checked_sub(1)?)
        .is_some_and(|&b| is_mark(b))
    {
        return None;
    }
    HiddenMarks::new(line).before(caret)
}

/// 原文中可能构成受支持的行内格式标记的 ASCII 字节。
pub fn is_mark(byte: u8) -> bool {
    matches!(byte, b'*' | b'_' | b'~' | b'`' | b'=')
}

/// 已解析的开、闭标记。嵌套元素各有自己的范围，相邻标记不合并。
fn pairs(text: &str, links: bool) -> Vec<[Range<usize>; 2]> {
    let mut formats = Vec::new();
    let mut literal = Vec::new();
    let input = super::emphasis::Input::new(text);
    for (event, range) in input.events() {
        let bytes = &text.as_bytes()[range.clone()];
        let width = match event {
            Event::Start(Tag::Emphasis) => 1,
            Event::Start(Tag::Strong) => 2,
            Event::Start(Tag::Strikethrough) => bytes.iter().take_while(|&&b| b == b'~').count(),
            Event::Start(Tag::Link { .. })
                if links
                    && matches!(
                        (bytes.first(), bytes.last()),
                        (Some(b'['), Some(b')' | b']')) | (Some(b'<'), Some(b'>'))
                    ) =>
            {
                // 可见范围随后由原文映射确定，包括目标地址在内的链接尾部可以整个越过。
                1
            }
            Event::Code(_) => {
                literal.push(range.clone());
                bytes.iter().take_while(|&&b| b == b'`').count()
            }
            Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::InlineHtml(_)
            | Event::Html(_) => {
                literal.push(range);
                continue;
            }
            _ => continue,
        };
        if width > 0 && 2 * width < range.len() {
            formats.push([
                range.start..range.start + width,
                range.end - width..range.end,
            ]);
        }
    }
    formats.extend(super::mark::pairs(text, |at| {
        let i = literal.partition_point(|range| range.end <= at);
        literal.get(i).is_some_and(|range| range.contains(&at)) || super::mark::escaped(text, at)
    }));
    formats
}

/// 可见文字及其成对的隐藏标记，位置相对于当前段落、标题或单元格的原文。
#[derive(Default)]
pub struct InlineFormats(Vec<InlineFormat>);

struct InlineFormat {
    source: Range<usize>,
    visible: Range<usize>,
}

impl InlineFormats {
    /// 按预览的原文映射验证标记确实被隐藏，并找出嵌套格式中的可见首尾。
    pub fn new(text: &str) -> Self {
        Self::parse(text, false)
    }

    /// 为输入定位边界，链接的隐藏目标地址也视为链接的一部分。
    pub fn for_input(text: &str) -> Self {
        Self::parse(text, true)
    }

    fn parse(text: &str, links: bool) -> Self {
        let lines = super::reveal::Lines::strip(text);
        let pairs = pairs(&lines.plain, links);
        if pairs.is_empty() {
            return Self::default();
        }
        let inline = match super::reveal::reveal(text, None, None) {
            super::Block::Paragraph(inline) | super::Block::Heading(_, inline) => inline,
            _ => return Self::default(),
        };
        let mut visible = inline
            .map
            .0
            .iter()
            .map(|a| {
                let from = a.source as usize;
                from..from + (a.len as usize).max(1)
            })
            .collect::<Vec<_>>();
        visible.sort_unstable_by_key(|r| r.start);
        let mut ends = Vec::with_capacity(visible.len());
        for r in &visible {
            ends.push(r.end.max(ends.last().copied().unwrap_or(0)));
        }
        let intersects = |range: &Range<usize>| {
            let i = ends.partition_point(|&end| end <= range.start);
            visible.get(i).is_some_and(|r| r.start < range.end)
        };
        // 末尾用最后一个标记字符换算，避免下一个物理行去掉的前缀计入标记。
        let to_source = |r: Range<usize>| lines.to_text(r.start)..lines.to_text(r.end - 1) + 1;
        Self(
            pairs
                .into_iter()
                .filter_map(|[open, close]| {
                    let (open, close) = (to_source(open), to_source(close));
                    if intersects(&open) || intersects(&close) {
                        return None;
                    }
                    let first = ends.partition_point(|&end| end <= open.end);
                    let last = visible.partition_point(|r| r.start < close.start);
                    if first >= last {
                        return None;
                    }
                    Some(InlineFormat {
                        source: open.start..close.end,
                        visible: visible[first].start..ends[last - 1],
                    })
                })
                .collect(),
        )
    }

    /// 可见尾端对应的闭标记之后；同一显示位置上的多层闭标记一并越过。
    pub fn closing(&self, caret: usize) -> Option<usize> {
        self.0
            .iter()
            .filter(|f| (f.visible.end..=f.source.end).contains(&caret))
            .map(|f| f.source.end)
            .max()
    }

    /// 可见首端对应的开标记之前。
    pub fn opening(&self, caret: usize) -> Option<usize> {
        self.0
            .iter()
            .filter(|f| (f.source.start..=f.visible.start).contains(&caret))
            .map(|f| f.source.start)
            .min()
    }

    /// 选区恰好覆盖某段格式的全部可见文字时，复制时带上成对标记。
    pub fn copy_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.closing(range.start).unwrap_or(range.start);
        let end = self.opening(range.end).unwrap_or(range.end);
        if start >= end {
            return range;
        }
        let mut whole = start..end;
        for f in &self.0 {
            if start <= f.visible.start && f.visible.end <= end {
                whole.start = whole.start.min(f.source.start);
                whole.end = whole.end.max(f.source.end);
            }
        }
        whole
    }

    /// 返回删除源码选区时应使用的范围。
    ///
    /// 选区覆盖格式的全部可见文字时连同两端标记删除。只碰到开标记或闭标记时，
    /// 将该端点移到标记外，避免预览拖选把隐藏标记单独删除。
    pub fn delete_range(&self, range: Range<usize>) -> Range<usize> {
        if range.is_empty() {
            return range;
        }
        let mut whole = range.clone();
        let mut expanded = false;
        for format in &self.0 {
            if whole.start <= format.visible.start && format.visible.end <= whole.end {
                whole.start = whole.start.min(format.source.start);
                whole.end = whole.end.max(format.source.end);
                expanded = true;
            }
        }
        if expanded {
            return whole;
        }

        for format in &self.0 {
            let opening = format.source.start..format.visible.start;
            let closing = format.visible.end..format.source.end;
            if opening.start <= range.start && range.end <= opening.end && !opening.is_empty() {
                return opening.start..opening.start;
            }
            if closing.start <= range.start && range.end <= closing.end && !closing.is_empty() {
                return closing.end..closing.end;
            }
            // 选区从开标记进入正文时，不删除开标记。
            if whole.start >= opening.start
                && whole.start < opening.end
                && whole.end <= format.visible.end
            {
                whole.start = format.visible.start;
            }
            // 选区到达闭标记时，不删除闭标记，除非上面已经确认整段可见文字被选中。
            if whole.end > format.visible.end
                && whole.end <= closing.end
                && whole.start >= format.visible.start
                && whole.start < format.visible.end
            {
                whole.end = format.visible.end;
            }
            // 选区从闭标记开始并延伸到后文时，跳过闭标记。
            if whole.start >= closing.start && whole.start < closing.end {
                whole.start = closing.end;
            }
        }
        if whole.start > whole.end {
            whole.end = whole.start;
        }
        whole
    }
}

/// 当前可编辑片段中，预览实际隐藏的行内格式符号以及可见文字的原文位置。
#[derive(Default)]
pub struct HiddenMarks {
    hidden: Vec<Range<usize>>,
    visible: Vec<(usize, usize)>,
    /// 前 i 个可见范围的最大终点，供嵌套格式按原文范围查找映射。
    ends: Vec<usize>,
}

impl HiddenMarks {
    /// 一次读取预览映射，供同一退格操作定位边界、判定清空和移动闭标记。
    pub fn new(line: &str) -> Self {
        let prefix = super::enter::parse(line);
        let base = line.len() - prefix.rest.len();
        let block = super::reveal::reveal(prefix.rest, None, None);
        let inline = match block {
            super::Block::Paragraph(inline) | super::Block::Heading(_, inline) => inline,
            _ => return Self::default(),
        };
        if inline.text.is_empty() || inline.map.is_empty() {
            return Self::default();
        }
        let mut marks = Self::default();
        for anchor in inline.map.0 {
            let from = base + anchor.source as usize;
            marks.visible.push((from, from + anchor.len as usize));
        }
        marks.visible.sort_unstable();
        let bytes = line.as_bytes();
        let mut at = base;
        for &(from, to) in &marks.visible {
            Self::collect_gap(bytes, at..from.min(bytes.len()), &mut marks.hidden);
            // 生成文字的映射点同样可见，不能当成隐藏标记。
            at = at.max(to.max(from + 1).min(bytes.len()));
            marks.ends.push(at);
        }
        Self::collect_gap(bytes, at..bytes.len(), &mut marks.hidden);
        marks
    }

    fn collect_gap(bytes: &[u8], gap: Range<usize>, marks: &mut Vec<Range<usize>>) {
        let mut at = gap.start;
        while at < gap.end {
            if is_mark(bytes[at]) {
                let start = at;
                while at < gap.end && is_mark(bytes[at]) {
                    at += 1;
                }
                marks.push(start..at);
            } else {
                at += 1;
            }
        }
    }

    /// 光标紧跟隐藏标记或落于标记中间时，返回标记之前的位置。
    pub fn before(&self, caret: usize) -> Option<usize> {
        let i = self
            .hidden
            .partition_point(|mark| mark.start < caret)
            .checked_sub(1)?;
        (caret <= self.hidden[i].end).then_some(self.hidden[i].start)
    }

    /// 收紧按原文计算的词首，保留紧邻可见文字的隐藏标记。
    /// 例如 __foo|bar__ 的原文词首在下划线前，删掉 foo 后 bar 仍需开标记。
    pub fn word_start(&self, range: Range<usize>) -> usize {
        let i = self.hidden.partition_point(|mark| mark.end <= range.end);
        i.checked_sub(1)
            .map_or(range.start, |i| range.start.max(self.hidden[i].end))
    }

    /// 扩展删除范围以清理所有失去可见内容的格式，并给出可移到尾部空白之前的闭标记终点。
    /// 行内代码保留空白的原有含义。两项判定共用同一批格式元素及文字映射。
    pub fn deletion(&self, line: &str, range: Range<usize>) -> (Range<usize>, Option<usize>) {
        if range.is_empty() || self.hidden.is_empty() || line.get(range.clone()).is_none() {
            return (range, None);
        }
        let elements = pairs(line, false)
            .into_iter()
            .map(|[open, close]| open.start..close.end)
            .collect::<Vec<_>>();

        let mut whole = range.clone();
        for element in &elements {
            if element.start >= range.end || element.end <= range.start {
                continue;
            }
            let first = self.ends.partition_point(|&end| end <= element.start);
            let last = self
                .visible
                .partition_point(|&(from, _)| from < element.end);
            let mut removed = false;
            let emptied = self.visible[first..last].iter().all(|&(from, to)| {
                // 首尾可见的是字面标记。生成文字的对应点也不足以证明其内容已被删除。
                if from == to {
                    return !element.contains(&from);
                }
                if (from <= element.start && element.start < to)
                    || (from < element.end && element.end <= to)
                {
                    return false;
                }
                let (from, to) = (from.max(element.start), to.min(element.end));
                if from >= to {
                    return true;
                }
                removed = true;
                range.start <= from && to <= range.end
            });
            if emptied && removed {
                whole.start = whole.start.min(element.start);
                whole.end = whole.end.max(element.end);
            }
        }
        // 只有原本有效的闭标记可移过空白。代码的反引号排除在此条件之外。
        let can_move = |&b: &u8| matches!(b, b'*' | b'_' | b'~' | b'=');
        let closing = if line[..whole.start].ends_with(char::is_whitespace)
            && line.as_bytes().get(whole.end).is_some_and(can_move)
        {
            let marks = line.as_bytes()[whole.end..]
                .iter()
                .take_while(|b| can_move(b))
                .count();
            elements
                .iter()
                .filter(|element| {
                    element.start < whole.start
                        && element.end > whole.end
                        && element.end <= whole.end + marks
                })
                .map(|element| element.end)
                .filter(|&end| self.before(end).is_some_and(|at| at <= whole.end))
                .max()
        } else {
            None
        };
        (whole, closing)
    }
}

/// `line` 中的选区 `selection` 是否已有标记 `mark`，即 [`toggle`] 会移除标记。
pub fn active(line: &str, selection: Range<usize>, mark: &str) -> bool {
    if selection.is_empty() {
        return false;
    }
    let t = toggle(line, selection, mark);
    t.text.len() < t.range.len()
}

/// 返回在 `line`（不含换行符）中对选区 `selection` 切换标记 `mark` 要做的修改。
///
/// `mark` 是 `**`、`*`、`` ` ``、`~~` 或 `==`。选中的文字两侧或内部两端已有该标记时移除，否则添加；
/// 添加时标记紧贴文字，选区两端的空格留在标记之外。没有选区时：光标在一对空标记中间则移除
/// 这对标记，光标之后紧跟标记则移到标记之后，否则插入一对标记并将光标放在中间。
///
/// # Panics
///
/// `mark` 为空，或 `selection` 不在 `line` 的字符边界上时 panic。
pub fn toggle(line: &str, selection: Range<usize>, mark: &str) -> Toggle {
    let (c, n) = (mark.as_bytes()[0], mark.len());
    let run = |text: &str, back: bool| {
        let same = |b: &u8| *b == c;
        if back {
            text.bytes().rev().take_while(same).count()
        } else {
            text.bytes().take_while(same).count()
        }
    };
    // 连续的标记字符是否含有该格式：一个 `*` 是斜体，两个是粗体，三个两者都有。
    let marked = |count: usize| if n == 1 { count % 2 == 1 } else { count >= n };
    let (start, end) = (selection.start, selection.end);
    let before = marked(run(&line[..start], true));
    let after = marked(run(&line[end..], false));
    if start == end {
        return if before && after {
            Toggle {
                range: start - n..end + n,
                text: String::new(),
                select: start - n..start - n,
            }
        } else if after {
            Toggle {
                range: start..start,
                text: String::new(),
                select: start + n..start + n,
            }
        } else {
            Toggle {
                range: start..start,
                text: mark.repeat(2),
                select: start + n..start + n,
            }
        };
    }
    let inner = &line[start..end];
    if before && after {
        return Toggle {
            range: start - n..end + n,
            text: inner.to_owned(),
            select: start - n..end - n,
        };
    }
    if inner.len() >= 2 * n && marked(run(inner, false)) && marked(run(inner, true)) {
        let text = &inner[n..inner.len() - n];
        return Toggle {
            range: start..end,
            text: text.to_owned(),
            select: start..start + text.len(),
        };
    }
    let lead = inner.len() - inner.trim_start().len();
    let core = inner.trim();
    if core.is_empty() {
        return Toggle {
            range: start..end,
            text: format!("{mark}{inner}{mark}"),
            select: start + n..end + n,
        };
    }
    let tail = &inner[lead + core.len()..];
    Toggle {
        range: start..end,
        text: format!("{}{mark}{core}{mark}{tail}", &inner[..lead]),
        select: start + lead + n..start + lead + n + core.len(),
    }
}
