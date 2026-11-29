//! 可编辑的预览中行内格式的切换：为选中的文字添加或移除粗体、斜体、行内代码、删除线、高亮的标记。
//!
//! 只读取光标所在的一行，不依赖解析结果。

use std::ops::Range;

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
        use pulldown_cmark::{Event, Parser, Tag};
        if range.is_empty() || self.hidden.is_empty() || line.get(range.clone()).is_none() {
            return (range, None);
        }
        let mut elements = Vec::new();
        let mut literal = Vec::new();
        let masked = super::delims::mask(line);
        for (event, element) in Parser::new_ext(&masked, super::options()).into_offset_iter() {
            match event {
                Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => {
                    elements.push(element)
                }
                Event::Code(_) => {
                    elements.push(element.clone());
                    literal.push(element);
                }
                Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::InlineHtml(_)
                | Event::Html(_) => {
                    literal.push(element);
                }
                _ => {}
            }
        }
        for [open, close] in super::mark::pairs(line, |at| {
            let i = literal.partition_point(|range| range.end <= at);
            literal.get(i).is_some_and(|range| range.contains(&at))
                || super::mark::escaped(line, at)
        }) {
            elements.push(open.start..close.end);
        }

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
