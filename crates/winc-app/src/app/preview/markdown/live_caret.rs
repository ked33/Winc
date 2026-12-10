//! Markdown 预览中实时编辑的光标：源位置与预览位置的换算、水平与垂直移动、点击和拖选。

use super::*;

/// 选区用于布局的位置；`reveal` 为假时只定位，不把末尾的围栏或表格边界切换为源码。
struct LayoutPosition {
    source: usize,
    reveal: bool,
}

impl App {
    /// 可编辑的预览中文字光标的原文位置（字节偏移，按当前文字计算）。
    pub(crate) fn live_caret_source(&self) -> Option<usize> {
        let rope = self.editor.active()?.text().rope()?;
        let head = self.editor.active()?.selection.head;
        Some(rope.char_to_byte(head.min(rope.len_chars())))
    }

    /// 返回解析之后的改动：解析结果中的原文位置据此换算为当前文字中的位置（字节偏移）。
    ///
    /// 改动的起点取自文档的改动记录，并累积已观察到的未变前缀；连续输入无需保留无限日志。
    /// 两次观察之间的记录不足以确定时从文档开头算起。
    pub(crate) fn markdown_drift(&self) -> winc_typeset::Drift {
        use winc_typeset::Drift;
        let md = &self.preview.markdown;
        let (Some(doc), Some(parsed), Some(revision)) =
            (self.editor.active(), &md.parsed, md.checked)
        else {
            return Drift::NONE;
        };
        let Some(rope) = doc.text().rope() else {
            return Drift::NONE;
        };
        if md.doc != Some(doc.id) {
            return Drift::NONE;
        }
        let (last, prefix) = md
            .drift_progress
            .get()
            .filter(|&(parsed, last, _)| parsed == revision && last <= doc.revision)
            .map_or((revision, usize::MAX), |(_, last, prefix)| (last, prefix));
        let from = prefix.min(doc.unchanged_chars_since(last));
        md.drift_progress.set(Some((revision, doc.revision, from)));
        let delta = rope.len_bytes() as isize - parsed.len as isize;
        if delta == 0 || from == usize::MAX {
            return Drift::NONE;
        }
        let from = rope.char_to_byte(from.min(rope.len_chars()));
        Drift { from, delta }
    }

    /// 返回可编辑的预览中光标所在的叶子块，见 [`LiveLeaf`]；尚未解析或没有叶子块时为 `None`。
    ///
    /// 光标在第一个叶子块之前时取第一个。拖动选择文字时取按下处（选区的起点）所在的块：
    /// 拖到其他块上时该块不切换回排版，鼠标下方的内容不移位。
    pub(crate) fn live_leaf(&self) -> Option<LiveLeaf> {
        let caret = match self.preview.markdown.live_drag {
            Some(drag) if self.live_dragging() => drag.before?,
            _ => self.live_caret_source()?,
        };
        self.live_leaf_at(caret)
    }

    /// 布局使用选区内的位置，不把下一行首的排他终点当作待输入的光标。
    /// 真正的选区和编辑位置保持不变，复制、删除仍包含整行换行符。
    pub(crate) fn live_layout_source(&self) -> Option<usize> {
        self.live_layout_position().map(|position| position.source)
    }

    fn live_layout_position(&self) -> Option<LayoutPosition> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        let line_start = head == rope.line_to_char(line);
        let at = if head > doc.selection.anchor && line_start {
            // 回到上一行正文的末尾，完整跳过 CRLF。只减一会停在 LF 上，超出紧凑列表
            // 当前项的叶子范围，从而误认下一项并把两项的源码一起展开。
            line_end(rope, line - 1)
        } else {
            head
        };
        let source = rope.char_to_byte(at);
        let head_source = rope.char_to_byte(head);
        // 选区跨过多个分隔空行时，前一字符仍可能落在空白中。只退回原叶子之外临时延展的
        // 空行；段落内部的换行和解析器已有的空段落仍按原来的结构布局。
        if !doc.selection.is_empty()
            && let Some(leaf) = self.live_leaf_at(source)
        {
            // 表格内部整行选区的端点也可能在行尾竖线之外，尚未到达整个表格的末尾。
            // 只选择边界不进入源码编辑；格内选择和真正单击分隔符仍沿用原来的行为。
            if leaf.table
                && (line_start || self.live_table_cell_at(leaf.leaf.start, source).is_none())
            {
                return Some(LayoutPosition {
                    source,
                    reveal: false,
                });
            }
            if head_source < leaf.parsed_end || leaf.parsed_end <= leaf.leaf.start {
                return Some(LayoutPosition {
                    source,
                    reveal: true,
                });
            }
            let end = rope.byte_to_char(leaf.parsed_end.min(rope.len_bytes()));
            let last = rope.char_to_byte(end.saturating_sub(1));
            // 原叶子之后的物理行才是临时空行；代码、表格后的分隔同样处理，不能依赖
            // 只描述正文字体的 LiveLeaf::blank。零长度空段和原叶子内部的行首不回退。
            // 用真实终点判断边界；仅选到块末尾换行时，归一化后的 source 已在上一行。
            if rope.byte_to_line(head_source) > rope.byte_to_line(last) {
                // 选区端点在代码或表格后的分隔中时仅定位；回退到围栏/尾列后进入源码编辑
                // 也会改变块高。真正点击这些边界时仍按原来的编辑路径显示源码。
                let reveal = self.live_leaf_at(last).is_some_and(|leaf| leaf.prose);
                return Some(LayoutPosition {
                    source: last,
                    reveal,
                });
            }
        }
        Some(LayoutPosition {
            source,
            reveal: true,
        })
    }

    /// 用于排版的叶子块；鼠标按住时优先保留按下前的布局位置。
    pub(crate) fn live_layout_leaf(&self) -> Option<LiveLeaf> {
        let caret = match self.preview.markdown.live_drag {
            Some(drag) if self.live_dragging() => drag.layout_before?,
            _ => {
                let position = self.live_layout_position()?;
                if !position.reveal {
                    return None;
                }
                position.source
            }
        };
        self.live_leaf_at(caret)
    }

    /// 以当前原文中的字节位置寻找叶子块，编辑和布局分别传入各自的端点。
    fn live_leaf_at(&self, caret: usize) -> Option<LiveLeaf> {
        let doc = self.editor.active()?;
        let parsed = self.preview.markdown.parsed.as_ref()?;
        let rope = doc.text().rope()?;
        let len = rope.len_bytes();
        // 解析结果中的范围先换算为当前文字中的位置，再与光标比较。
        let drift = self.markdown_drift();
        let start = |at: usize| drift.moved_start(at).min(len);
        let end = |at: usize| drift.moved(at).min(len);
        let i = parsed
            .leaves
            .partition_point(|l| start(l.range.start) <= caret);
        let line = rope.byte_to_line(caret);
        let line_start = rope.line_to_byte(line);
        let line_end = rope
            .try_line_to_byte(line + 1)
            .map_or(len, |b| b.saturating_sub(1).max(caret))
            .min(len);
        let block_of = |at: usize| {
            parsed.ranges.iter().rposition(|r| {
                let r = start(r.start)..end(r.end);
                r.start <= at && at < r.end.max(r.start + 1)
            })
        };
        // 叶子块的终点，含同一行末尾的空格。
        let tail = |p: &std::ops::Range<usize>| {
            let open = p.end > p.start && rope.byte(p.end - 1) != b'\n';
            let spaces = rope
                .bytes_at(p.end)
                .take_while(|b| matches!(b, b' ' | b'\t'));
            p.end + if open { spaces.count() } else { 0 }
        };
        let current = |r: &std::ops::Range<usize>| start(r.start)..end(r.end).max(start(r.start));
        let prev = i.checked_sub(1).map(|k| &parsed.leaves[k]);
        let prev = prev.map(|l| (l, current(&l.range)));
        let next = parsed.leaves.get(i).map(|l| (l, current(&l.range)));
        // 移除空列表项的记号后，原缩进或引用前缀仍属于空行，不能认领同一容器中的下一项。
        // 真正的新空项有自己的零长度叶子，仍由下面第一个分支定位。
        let container_gap = prev
            .as_ref()
            .filter(|(kind, p)| {
                kind.prose
                    && p.end <= line_start
                    && caret > tail(p)
                    && block_of(p.start).is_some()
                    && block_of(p.start) == block_of(caret)
            })
            .and_then(|_| {
                let line = rope.byte_slice(line_start..line_end);
                let owned;
                let text = if let Some(text) = line.as_str() {
                    text
                } else {
                    owned = line.to_string();
                    &owned
                };
                let (quote, indent) = winc_preview::markdown::enter::margins(text);
                text[quote + indent..]
                    .trim()
                    .is_empty()
                    .then_some(quote > 0)
            });
        // 光标位于同一顶层块（如列表）内两段之间的空行上，且在下一叶子块所在行之前时，不属于
        // 下一叶子块的记号；归到上一叶子块之后的空行处理，避免把下一项的原文拼进 `leaf` 导致
        // 露出原始列表标记，也不跨块回退到上一顶层块。
        let in_same_block_gap =
            |p: &Option<(&winc_preview::markdown::LeafRange, std::ops::Range<usize>)>,
             n: &std::ops::Range<usize>| {
                line_end < n.start
                    && rope.line(line).chars().all(char::is_whitespace)
                    && p.as_ref()
                        .is_some_and(|(_, prev)| block_of(prev.start) == block_of(caret))
            };
        let (kind, found, leaf, gap) = match (prev, next) {
            (Some((l, p)), _) if caret <= tail(&p) => (l, p.clone(), p.start..tail(&p), false),
            (Some((l, p)), _) if container_gap.is_some() => {
                // 引用前缀不是正文；片段停在本行起点，让排版通过上一行的换行建立空行锚点。
                let end = if container_gap == Some(true) {
                    line_start
                } else {
                    line_end
                };
                (l, p.clone(), p.start..end, true)
            }
            // 光标在块的标记上（引用的 `>`、提示块的 `[!NOTE]`、列表的序号），尚未到达其第一个
            // 叶子块：取该叶子块，从光标所在行显示原文。
            (ref p, Some((l, n)))
                if block_of(n.start).is_some()
                    && block_of(n.start) == block_of(caret)
                    && !in_same_block_gap(p, &n) =>
            {
                (l, n.clone(), line_start.min(n.start)..n.end, false)
            }
            // 光标在叶子块之后的空行上：范围延伸到光标所在行，使光标在原文的空行上有位置。
            (Some((l, p)), _) => (l, p.clone(), p.start..line_end, true),
            (None, Some((l, n))) => (l, n.clone(), n, false),
            (None, None) => return None,
        };
        // 块之间的空行视为正文：回车另起一段。
        let prose = gap || kind.prose;
        let table = !gap && kind.table;
        let before = rope.byte_slice(line_start..caret.max(line_start));
        let blank = line_start > found.start
            && kind.prose
            && (container_gap.is_some() || before.chars().all(char::is_whitespace));
        let block = block_of(found.start)?;
        let range = &parsed.ranges[block];
        let range = start(range.start)..end(range.end).max(leaf.end);
        // 输入之后、重新解析之前，范围来自上一版文档：起点可能已超出文档，也可能不在字符边界上；
        // 先将范围限制在当前文档内，之后才能按范围截取原文。
        let snap = |at: usize| rope.char_to_byte(rope.byte_to_char(at.min(len)));
        let leaf = snap(leaf.start)..snap(leaf.end).max(snap(leaf.start));
        let range = snap(range.start)..snap(range.end).max(snap(range.start));
        let last = rope.byte_to_line(leaf.end.min(len));
        let edge =
            (!prose && !table && (line <= rope.byte_to_line(leaf.start) || line + 1 >= last))
                .then_some(line);
        Some(LiveLeaf {
            block,
            range,
            leaf,
            parsed_end: found.end,
            drift,
            revision: doc.revision,
            prose,
            table,
            blank,
            at: caret,
            edge,
        })
    }

    /// 当前物理行内可按预览格式编辑的原文范围。表格只允许处理当前格显示的文字。
    pub(super) fn live_inline_edit_bounds(&self, caret: usize) -> Option<std::ops::Range<usize>> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let live = self.live_leaf()?;
        let line = rope.byte_to_line(caret);
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end(rope, line));
        if caret > end || !(live.leaf.start..=live.leaf.end).contains(&caret) {
            return None;
        }
        if live.prose {
            return Some(start..end);
        }
        live.table
            .then(|| self.live_cell_edit_bounds(live.leaf.start, caret))
            .flatten()
    }

    fn live_cell_edit_bounds(
        &self,
        leaf_start: usize,
        caret: usize,
    ) -> Option<std::ops::Range<usize>> {
        let cell = self.live_table_cell_at(leaf_start, caret)?;
        let rope = self.editor.active()?.text().rope()?;
        let segment = rope.byte_slice(cell.segment.clone());
        let owned;
        let text = if let Some(text) = segment.as_str() {
            text
        } else {
            owned = segment.to_string();
            &owned
        };
        let base = cell.segment.start;
        let shown = winc_typeset::cell_content(text, caret - base)?;
        let bounds = base + shown.start..base + shown.end;
        (bounds.start..=bounds.end)
            .contains(&caret)
            .then_some(bounds)
    }

    /// 查找表格当前物理行的单元格，换算为文档中的原文字节范围。
    pub(super) fn live_table_cell_at(
        &self,
        leaf_start: usize,
        caret: usize,
    ) -> Option<winc_preview::markdown::cells::Cell> {
        use winc_preview::markdown::cells;

        let rope = self.editor.active()?.text().rope()?;
        let (first, line) = (rope.byte_to_line(leaf_start), rope.byte_to_line(caret));
        if line < first || line == first + 1 {
            return None;
        }
        // 表头从叶子起点开始（前面可能有列表或引用标记），续行需扣除引用前缀。
        let start = rope.line_to_byte(line).max(leaf_start);
        let end = rope.char_to_byte(line_end(rope, line));
        let slice = rope.byte_slice(start..end);
        let owned;
        let physical = if let Some(text) = slice.as_str() {
            text
        } else {
            owned = slice.to_string();
            &owned
        };
        let row = if line == first {
            physical
        } else {
            cells::unquote(physical)
        };
        let base = end - row.len();
        let col = caret.checked_sub(base)?;
        let cell = cells::cell_at(row, col)?;
        Some(cells::Cell {
            segment: base + cell.segment.start..base + cell.segment.end,
            content: base + cell.content.start..base + cell.content.end,
        })
    }

    /// 行内格式可能跨物理行。只解析接触标记的叶子或单元格，不扫描选区途经的块。
    fn live_format_scope(&self, at: usize, links: bool) -> Option<std::ops::Range<usize>> {
        use winc_preview::markdown::format;

        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let byte = |at| rope.get_byte(at);
        let touches = |at| {
            byte(at).is_some_and(|b| {
                format::is_mark(b) || (links && matches!(b, b'[' | b']' | b')' | b'<' | b'>'))
            })
        };
        let prev = at.checked_sub(1);
        let padded_code = (byte(at) == Some(b' ') && byte(at + 1) == Some(b'`'))
            || (prev.and_then(byte) == Some(b' ')
                && at.checked_sub(2).and_then(byte) == Some(b'`'));
        if !touches(at) && !prev.is_some_and(touches) && !padded_code {
            return None;
        }
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id) || md.checked != Some(doc.revision) {
            return None;
        }
        let leaves = &md.parsed.as_ref()?.leaves;
        let i = leaves.partition_point(|l| l.range.start <= at);
        let leaf = &leaves[i.checked_sub(1)?];
        if at > leaf.range.end {
            return None;
        }
        if leaf.prose {
            return Some(leaf.range.clone());
        }
        leaf.table
            .then(|| self.live_cell_edit_bounds(leaf.range.start, at))
            .flatten()
    }

    /// 可见格式边界映射到原文中隐藏标记之前或之后的位置。
    pub(super) fn live_format_edge(&self, at: usize, closing: bool) -> Option<usize> {
        use winc_preview::markdown::format::InlineFormats;

        let rope = self.editor.active()?.text().rope()?;
        let scope = self.live_format_scope(at, true)?;
        let formats = InlineFormats::for_input(&rope.byte_slice(scope.clone()).to_string());
        let offset = at - scope.start;
        let edge = if closing {
            formats.closing(offset)
        } else {
            formats.opening(offset)
        }?;
        Some(scope.start + edge)
    }

    pub(in crate::app) fn live_format_copy_range(
        &self,
        range: std::ops::Range<usize>,
    ) -> std::ops::Range<usize> {
        use winc_preview::markdown::format::InlineFormats;

        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return range;
        };
        let source = rope.char_to_byte(range.start)..rope.char_to_byte(range.end);
        let left = self.live_format_scope(source.start, false);
        let right = self
            .live_format_scope(source.end, false)
            .filter(|s| Some(s) != left.as_ref());
        let mut copy = source.clone();
        for scope in left.into_iter().chain(right) {
            let base = scope.start;
            let formats = InlineFormats::new(&rope.byte_slice(scope.clone()).to_string());
            let local = source.start.saturating_sub(base)..source.end - base;
            let expanded = formats.copy_range(local);
            let includes = |at| (base..=scope.end).contains(&at);
            if includes(source.start) {
                copy.start = base + expanded.start;
            }
            if includes(source.end) {
                copy.end = base + expanded.end;
            }
        }
        if copy.start >= copy.end {
            return range;
        }
        rope.byte_to_char(copy.start)..rope.byte_to_char(copy.end)
    }

    /// 是否正在可编辑的预览上拖动选择文字。
    pub(super) fn live_dragging(&self) -> bool {
        self.pointer.drag == crate::app::Drag::MarkdownText
            && self.preview.markdown.live_drag.is_some()
    }

    /// ←→ 移出光标所在的块、落到块之间的空行上时，跳过这些空行，到下一块的开头或上一块的
    /// 末尾：排版后的预览不显示空行，光标不停留在不可见的位置。
    ///
    /// 后方（前方）没有块时停在空行上。落到不显示的块标记（列表记号、引用的 `>`、续行的
    /// 缩进）中时同样跳过，见 [`App::live_visible`]。其余情形返回 `false`，交给编辑区逐字移动。
    pub(super) fn live_horizontal(&mut self, right: bool) -> bool {
        self.preview.markdown.line_end = None;
        let extend = self.pointer.modifiers.shift_key();
        if !extend && self.live_collapse_table_selection(right) {
            return true;
        }
        let Some(live) = self.live_leaf() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let (sel, chars) = (doc.selection, rope.len_chars());
        if !sel.is_empty() && !extend {
            return false;
        }
        let next = match right {
            true if sel.head < chars => sel.head + 1,
            false if sel.head > 0 => sel.head - 1,
            _ => return false,
        };
        // 正文中没有空行，落到空行上即表示离开了该块；代码块中的空行是代码的一部分。
        let byte = rope.char_to_byte(next);
        let outside = live.prose
            || if right {
                byte >= live.leaf.end
            } else {
                byte < live.leaf.start
            };
        // 显示为空段落的空行（见 `Markdown::with_blank_lines`）是光标可以停留的一行。
        let blank = |line: usize| {
            rope.line(line).chars().all(char::is_whitespace) && !self.live_blank_line(line)
        };
        let mut line = rope.char_to_line(next);
        let mut target = next;
        if outside && blank(line) {
            if right {
                while line < rope.len_lines() && blank(line) {
                    line += 1;
                }
                if line < rope.len_lines() {
                    target = rope.line_to_char(line);
                }
            } else {
                while blank(line) && line > 0 {
                    line -= 1;
                }
                if self.live_blank_line(line) {
                    target = rope.line_to_char(line);
                } else if !blank(line) {
                    target = line_end(rope, line);
                }
            }
        }
        let mut target = self.live_visible(target, right);
        // 隐藏的闭标记可能刚把目标推进段后空行，再按同一规则到下一个可见块。
        // 叶子的末尾包含换行时，也可能直接到下一非空行；其块前缀和行内开标记仍需归一化。
        if right && target != next {
            let mut line = rope.char_to_line(target.min(chars));
            if blank(line) {
                while line < rope.len_lines() && blank(line) {
                    line += 1;
                }
                if line < rope.len_lines() {
                    target = rope.line_to_char(line);
                }
            }
            target = self.live_visible(target, true);
        }
        if target == next {
            return false;
        }
        if let Some(doc) = self.editor.active_mut() {
            doc.goal_cell = None;
            doc.collapse_selections();
            let anchor = if extend { doc.selection.anchor } else { target };
            doc.selection = winc_core::Selection::new(anchor, target);
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 第 `line` 行是否为显示成空段落的空行（见 `Markdown::with_blank_lines`）；解析结果不是
    /// 当前版本时为 `false`。
    pub(super) fn live_blank_line(&self, line: usize) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let (Some(parsed), Some(rope)) = (self.preview.markdown.parsed.as_ref(), doc.text().rope())
        else {
            return false;
        };
        if self.preview.markdown.checked != Some(doc.revision) || line >= rope.len_lines() {
            return false;
        }
        let start = rope.line_to_byte(line);
        let i = parsed.leaves.partition_point(|l| l.range.start < start);
        parsed
            .leaves
            .get(i)
            .is_some_and(|l| l.range.start == start && l.range.is_empty())
    }

    /// 原文第 `at` 个字节所在的叶子块是否为正文（段落、标题）；不在任何叶子块中时为
    /// `Some(false)`，解析结果不是当前版本时为 `None`。
    pub(super) fn live_prose_at(&self, at: usize) -> Option<bool> {
        let doc = self.editor.active()?;
        if self.preview.markdown.checked != Some(doc.revision) {
            return None;
        }
        let leaves = &self.preview.markdown.parsed.as_ref()?.leaves;
        let i = leaves.partition_point(|l| l.range.start <= at);
        Some(
            i.checked_sub(1)
                .map(|i| &leaves[i])
                .is_some_and(|l| l.prose && at <= l.range.end),
        )
    }

    /// 返回第 `line` 行开头在预览中不显示的块标记的长度（字符）。
    ///
    /// 叶子块的第一行取叶子块之前的部分（引用的 `>`、列表记号、任务框），正文的续行取引用
    /// 标记和缩进。解析结果不是当前版本时为 0。
    pub(super) fn live_hidden_prefix(&self, line: usize) -> usize {
        let Some(doc) = self.editor.active() else {
            return 0;
        };
        if self.preview.markdown.checked != Some(doc.revision) {
            return 0;
        }
        let (Some(parsed), Some(rope)) = (self.preview.markdown.parsed.as_ref(), doc.text().rope())
        else {
            return 0;
        };
        if line >= rope.len_lines() {
            return 0;
        }
        let start = rope.line_to_byte(line);
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches(['\n', '\r']);
        let i = parsed
            .leaves
            .partition_point(|l| l.range.start <= start + text.len());
        let Some(leaf) = i.checked_sub(1).map(|i| &parsed.leaves[i]) else {
            return 0;
        };
        let hidden = if leaf.range.start >= start {
            leaf.range.start - start
        } else if leaf.prose && start <= leaf.range.end {
            winc_preview::markdown::enter::indent(text)
        } else {
            0
        };
        rope.byte_to_char((start + hidden).min(rope.len_bytes())) - rope.line_to_char(line)
    }

    /// 光标位置 `pos`（字符偏移）落在不显示的块标记中时，返回移动方向上最近的可见位置；
    /// 否则返回 `pos`。
    ///
    /// 向后（`forward`）时取该行内容的开头，向前时取上方最近一个非空行的末尾或可见空段落的
    /// 行首；上方没有内容时留在该行内容的开头。
    pub(super) fn live_visible(&self, pos: usize, forward: bool) -> usize {
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return pos;
        };
        let line = rope.char_to_line(pos.min(rope.len_chars()));
        let start = rope.line_to_char(line);
        let hidden = self.live_hidden_prefix(line);
        if pos - start >= hidden {
            return self.live_inline_visible(pos, forward).unwrap_or(pos);
        }
        let hidden_blank =
            |l: usize| rope.line(l).chars().all(char::is_whitespace) && !self.live_blank_line(l);
        match (0..line).rev().find(|&l| !hidden_blank(l)) {
            Some(above) if !forward => {
                let end = if self.live_blank_line(above) {
                    rope.line_to_char(above)
                } else {
                    line_end(rope, above)
                };
                self.live_inline_visible(end, false).unwrap_or(end)
            }
            _ => {
                let content = start + hidden;
                self.live_inline_visible(content, true).unwrap_or(content)
            }
        }
    }

    /// 在已排版的正文、表格或 HTML 图片中跳过隐藏标记，避免方向键停留在不可见的源码中。
    /// 只使用当前版本的排版；输入后尚未重排时仍按原文移动，空白和代码块不受影响。
    fn live_inline_visible(&self, pos: usize, forward: bool) -> Option<usize> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let byte = rope.char_to_byte(pos.min(rope.len_chars()));
        let md = &self.preview.markdown;
        let parsed = md.parsed.as_ref()?;
        let laid = md.layout.as_ref()?;
        if md.checked != Some(doc.revision)
            || laid.source != md.parse_serial
            || laid.live.as_ref().is_some_and(|key| key.2 != doc.revision)
        {
            return None;
        }
        let leaf = parsed
            .leaves
            .iter()
            .find(|leaf| leaf.range.start <= byte && byte <= leaf.range.end)?;
        // HTML 图片的标签和 data URI 与图片一起隐藏，也应整张跨过。复用排版中的
        // 真实图片判定，普通 HTML、公式和代码块仍沿用各自的源码编辑语义。
        if !leaf.prose
            && !leaf.table
            && !self
                .live_leaf_at(byte)
                .is_some_and(|live| laid::leaf_has_image(parsed, &live))
        {
            return None;
        }
        let block = laid
            .ranges
            .iter()
            .rposition(|range| range.start <= byte && byte <= range.end)?;
        let base = laid.ranges[block].start;
        let mut nearest = None;
        let mut first = None;
        let mut previous = None;
        let text_boundaries = laid
            .spans(block..block + 1)
            .flat_map(|(.., span, _, text)| {
                let k = span
                    .char_at_source(text, byte.saturating_sub(base))
                    .unwrap_or(0);
                let start = span.source_of(text, k).map(|source| base + source);
                let end = start
                    .zip(text.chars().nth(k))
                    .map(|(start, ch)| start + ch.len_utf8());
                let next = (k < span.advances.len())
                    .then(|| span.source_of(text, k + 1))
                    .flatten()
                    .map(|source| base + source);
                [start, end, next].into_iter().flatten()
            });
        // HTML 图片标签可能同时出现在原始 HTML 文本 Span 中；其内部位置不是可见边界。
        let items = &laid.blocks[block].block;
        let image_ranges = items
            .image_items
            .iter()
            .filter_map(|&i| match &items.items[i as usize] {
                winc_typeset::Item::Image {
                    at: Some((_, start)),
                    source_end: Some(end),
                    ..
                } => Some((base + *start as usize, base + *end as usize)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let image_boundaries = image_ranges.iter().flat_map(|&(start, end)| [start, end]);
        let text_boundaries = text_boundaries.filter(|boundary| {
            !image_ranges
                .iter()
                .any(|&(start, end)| start < *boundary && *boundary < end)
        });
        // 图片两端是唯一可见的源码边界；方向键整张跨过图片写法。
        for boundary in text_boundaries.chain(image_boundaries) {
            if !leaf.range.contains(&boundary) && boundary != leaf.range.end {
                continue;
            }
            first = Some(first.map_or(boundary, |old: usize| old.min(boundary)));
            if boundary == byte {
                return Some(pos);
            }
            if boundary < byte {
                previous = Some(previous.map_or(boundary, |old: usize| old.max(boundary)));
            }
            if forward && boundary > byte {
                nearest = Some(nearest.map_or(boundary, |old: usize| old.min(boundary)));
            } else if !forward && boundary < byte {
                nearest = Some(nearest.map_or(boundary, |old: usize| old.max(boundary)));
            }
        }
        let target = nearest.or_else(|| {
            if forward {
                // 行内代码等叶子的范围不一定包含换行；越过闭标记时把行尾换行一起跨过。
                let end = leaf.range.end;
                let line = rope.byte_to_line(end);
                let line_end = rope.char_to_byte(line_end(rope, line));
                if end <= line_end
                    && rope
                        .byte_slice(end..line_end)
                        .chars()
                        .all(char::is_whitespace)
                {
                    return Some(rope.try_line_to_byte(line + 1).unwrap_or(end));
                }
                return Some(end);
            }
            // 从段首隐藏前缀向左仍按已有规则到上一非空行；文首停在首个可见字之前。
            let line = rope.byte_to_line(leaf.range.start);
            if leaf.prose
                && let Some(above) = (0..line)
                    .rev()
                    .find(|&line| !rope.line(line).chars().all(char::is_whitespace))
            {
                let end = line_end(rope, above);
                let visible = self.live_inline_visible(end, false).unwrap_or(end);
                return Some(rope.char_to_byte(visible));
            }
            first
        })?;
        // 正在输入的段首/行尾空白保留原文位置；只跳过含语法符号的隐藏片段。
        // 单字符闭标记可能刚被这一步越过：尾部没有后续可见字时，从最后的可见边界检查。
        let hidden_start = if forward && nearest.is_none() {
            previous.unwrap_or(byte)
        } else {
            byte
        };
        if rope
            .byte_slice(hidden_start.min(target)..byte.max(target))
            .chars()
            .all(char::is_whitespace)
        {
            return None;
        }
        Some(rope.byte_to_char(target.min(rope.len_bytes())))
    }

    /// 编辑区的命令移动光标之后调用：光标落在不显示的块标记中时移到可见位置。
    ///
    /// `before` 是移动之前光标的位置（字符偏移），据此判断移动方向。按词移动、移到行首等
    /// 命令按原文计算位置，结果可能落在列表记号或续行的缩进中。
    pub(in crate::app) fn live_settle_caret(&mut self, before: usize) {
        if !self.markdown_live() {
            return;
        }
        self.parse_markdown_inline();
        let Some(doc) = self.editor.active() else {
            return;
        };
        let sel = doc.selection;
        if sel.head == before || !doc.extra_selections().is_empty() {
            return;
        }
        let head = self.live_visible(sel.head, sel.head > before);
        if head == sel.head {
            return;
        }
        if let Some(doc) = self.editor.active_mut() {
            let anchor = if sel.is_empty() { head } else { sel.anchor };
            doc.selection = winc_core::Selection::new(anchor, head);
        }
        self.request_redraw();
    }

    /// 将光标移到所在显示行的开头或末尾（`end`），按住 ⇧ 时扩展选区。
    ///
    /// 正文按预览中折行后的行计算，一段原文折成多行时不会移到整段的开头、末尾。光标位于
    /// 代码块、公式等按原文显示的块中时返回 `false`，按编辑区的方式处理。
    pub(super) fn live_line_edge(&mut self, end: bool) -> bool {
        if self.live_leaf().is_none_or(|l| !l.prose && !l.table) {
            return false;
        }
        let extend = self.pointer.modifiers.shift_key();
        let Some(source) = self.live_caret_source() else {
            return false;
        };
        let Some(laid) = self.preview.markdown.layout.as_ref() else {
            return false;
        };
        // 整行选区的真实终点可能是未显示的分隔空行；只有该位置没有几何时才回退。
        let point = laid.caret_point(source).or_else(|| {
            self.live_layout_source()
                .and_then(|source| laid.caret_point(source))
        });
        let Some((_, y, h)) = point else {
            return false;
        };
        // 横坐标取内容一栏之外：命中的是该行最左、最右的字缝。
        let x = if end {
            laid.left + laid.width() + self.preview.markdown.area.w
        } else {
            laid.left - self.preview.markdown.area.w
        };
        let sy = self.preview.markdown.area.y - self.preview.markdown.scroll() + y + h / 2.0;
        let Some(found) = crate::app::preview::markdown::laid::source_at_natural(self, x, sy)
        else {
            return false;
        };
        // 折行处的位置按下一行的开头定位：纵坐标与当前行不同时，光标应画在本行的末尾。
        laid.set_upstream(None);
        let wrapped = end
            && laid
                .caret_point(found)
                .is_some_and(|(_, fy, _)| (fy - y).abs() >= 0.5);
        if wrapped {
            laid.set_upstream(Some(found));
        }
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let pos = rope.byte_to_char(found.min(rope.len_bytes()));
        let revision = doc.revision;
        doc.goal_cell = None;
        doc.collapse_selections();
        let anchor = if extend { doc.selection.anchor } else { pos };
        doc.selection = winc_core::Selection::new(anchor, pos);
        self.preview.markdown.line_end = wrapped.then_some((pos, revision));
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 原文位置 `source` 位于折行处时，判断窗口纵坐标 `y` 是否更接近上一显示行，并让排版结果
    /// 按该结论定位光标（见 `Laid::set_upstream`）。
    ///
    /// 折行处的位置同时是上一行的末尾和下一行的开头：在上一行的右端点击、从上方按 ↓ 移到
    /// 行尾时，光标应留在上一行。
    pub(super) fn live_row_affinity(&self, source: usize, y: f32) -> bool {
        let Some(laid) = self.preview.markdown.layout.as_ref() else {
            return false;
        };
        let md = &self.preview.markdown;
        let origin = md.area.y - md.scroll();
        let shift = laid
            .sticky_header(md.area, md.scroll(), md.motion.as_ref())
            .filter(|head| (head.rect.y..head.rect.bottom()).contains(&y))
            .and_then(|head| {
                laid.caret_point(source)
                    .map(|point| head.caret_shift(point, laid.left, origin))
            })
            .unwrap_or(0.0);
        let y = y - shift - origin;
        let far = |p: Option<(f32, f32, f32)>| p.map(|(_, top, h)| (top + h / 2.0 - y).abs());
        laid.set_upstream(None);
        let below = laid.caret_point(source);
        laid.set_upstream(Some(source));
        let above = laid.caret_point(source);
        let upstream = match (far(above), far(below)) {
            (Some(a), Some(b)) => a + 0.5 < b,
            _ => false,
        };
        if !upstream {
            laid.set_upstream(None);
        }
        upstream
    }

    /// 可编辑的预览中光标应画在上一显示行末尾时，返回光标的原文位置（字节偏移），见
    /// `MarkdownPreview::line_end`。
    pub(crate) fn live_upstream(&self) -> Option<usize> {
        let doc = self.editor.active()?;
        let (pos, revision) = self.preview.markdown.line_end?;
        (doc.selection.head == pos && doc.revision == revision)
            .then(|| self.live_caret_source())
            .flatten()
    }

    /// 将光标向下（`down`）或向上移动一个显示行，或 `by` 逻辑像素；移出第一行、最后一行时
    /// 移到文档的开头、末尾。
    pub(super) fn live_vertical(&mut self, down: bool, by: Option<f32>) {
        let extend = self.pointer.modifiers.shift_key();
        let Some(source) = self.live_caret_source() else {
            return;
        };
        let Some(laid) = self.preview.markdown.layout.as_ref() else {
            return;
        };
        // 整行选区的真实终点可能是未显示的分隔空行；只有该位置没有几何时才回退。
        let point = laid.caret_point(source).or_else(|| {
            self.live_layout_source()
                .and_then(|source| laid.caret_point(source))
        });
        let Some((x, y, h)) = point else {
            return;
        };
        let head = self.editor.active().map_or(0, |d| d.selection.head);
        let goal = match self.preview.markdown.goal {
            Some((goal, at)) if at == head => goal,
            _ => x,
        };
        let step = by.unwrap_or(h);
        let sign = if down { 1.0 } else { -1.0 };
        let image_row = by.is_none().then(|| laid.image_row(source)).flatten();
        let height = laid.height();
        let screen = |laid: &crate::app::preview::markdown::laid::Laid, v: f32| {
            (
                laid.left + goal,
                self.preview.markdown.area.y - self.preview.markdown.scroll() + v,
            )
        };
        // 块间留白高于一行时，下一行的目标位置落在留白中，取到的最近一行仍是原来的行；
        // 因此每次再前进半行，直到到达其他行或超出内容范围。
        // 图片两端属于同一显示行；从整张图片外开始查找，避免按半行遍历高图。
        let mut target = image_row.map_or(y + h / 2.0 + sign * step, |(top, bottom)| {
            if down {
                bottom + h / 2.0
            } else {
                top - h / 2.0
            }
        });
        let mut moved = None;
        let mut upstream = false;
        while (0.0..=height).contains(&target) {
            let (sx, sy) = screen(laid, target);
            let found = crate::app::preview::markdown::laid::source_at_natural(self, sx, sy);
            moved = found.filter(|&s| {
                upstream = self.live_row_affinity(s, sy);
                if image_row.is_some() && laid.image_row(s) == image_row {
                    return false;
                }
                let point = self
                    .preview
                    .markdown
                    .layout
                    .as_ref()
                    .and_then(|l| l.caret_point(s));
                point.is_none_or(|(_, py, _)| (py - y).abs() >= 0.5)
            });
            if moved.is_some() || by.is_some() {
                break;
            }
            target += sign * h / 2.0;
        }
        // 文档以代码块、表格、分隔线等结束：再向下时在其后另起一段，光标有处可去。
        if moved.is_none() && down && !extend && self.live_append_paragraph() {
            return;
        }
        // 仍在原来的行上（已是第一行或最后一行）时，移到文档的开头或末尾。
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let pos = match moved {
            Some(s) => rope.byte_to_char(s.min(rope.len_bytes())),
            None if down => rope.len_chars(),
            None => 0,
        };
        doc.goal_cell = None;
        doc.collapse_selections();
        let anchor = if extend { doc.selection.anchor } else { pos };
        doc.selection = winc_core::Selection::new(anchor, pos);
        let revision = doc.revision;
        self.preview.markdown.line_end = (moved.is_some() && upstream).then_some((pos, revision));
        self.preview.markdown.goal = Some((goal, pos));
        self.preview.markdown.selection = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
    }

    /// 处理可编辑预览上的鼠标按下：将文档的光标放到点中的字上；双击选中一个词，三击选中
    /// 原文的一行，按住 ⇧ 时将选区扩展到该处。
    pub(super) fn click_live(&mut self, x: f32, y: f32) {
        // 按下之前的光标位置：未开始编辑时为 `None`，按住鼠标期间整篇按排版显示。
        let editing = self.editor.active().map(|d| d.id) == self.preview.markdown.editing;
        let rendered_table = self.live_table_selection_keeps_layout()
            && self.live_layout_leaf().is_some_and(|leaf| leaf.table);
        let before = self
            .live_caret_source()
            .filter(|_| editing && !rendered_table);
        let layout_before = self
            .live_layout_leaf()
            .map(|leaf| leaf.at)
            .filter(|_| editing && !rendered_table);
        self.ime.preedit.clear();
        self.preview.markdown.selection = None;
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.request_redraw();
        let Some(source) = crate::app::preview::markdown::laid::source_at(self, x, y) else {
            // 没有可定位的文字（空文档）：仍然进入编辑，显示光标。
            self.start_live_editing();
            return;
        };
        let count = self.click_count(x, y);
        let shift = self.pointer.modifiers.shift_key();
        let upstream = count == 1 && self.live_row_affinity(source, y);
        let Some(line_span) = self.live_line_span(source) else {
            return;
        };
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let pos = rope.byte_to_char(source.min(rope.len_bytes()));
        self.preview.markdown.line_end = upstream.then_some((pos, doc.revision));
        self.preview.markdown.clicked = Some(source);
        doc.goal_cell = None;
        doc.record_cursors();
        doc.collapse_selections();
        let (origin, mode) = match count {
            2 => (
                winc_core::movement::word_at(doc.text(), pos),
                LiveDragMode::Word,
            ),
            3 => (line_span, LiveDragMode::Line),
            _ if shift => (
                (doc.selection.anchor, doc.selection.anchor),
                LiveDragMode::Character,
            ),
            _ => ((pos, pos), LiveDragMode::Character),
        };
        doc.selection = if mode == LiveDragMode::Character {
            winc_core::Selection::new(origin.0, pos)
        } else {
            winc_core::Selection::new(origin.0, origin.1)
        };
        self.preview.markdown.live_drag = Some(LiveDrag {
            origin,
            mode,
            before,
            layout_before,
        });
        self.pointer.drag = crate::app::Drag::MarkdownText;
        self.start_live_editing();
        self.reset_blink();
    }

    /// 一行可见正文的原文范围（字符偏移），保留行尾换行，跳过列表或引用的隐藏标记。
    fn live_line_span(&self, source: usize) -> Option<(usize, usize)> {
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        let line = rope.byte_to_line(source.min(rope.len_bytes()));
        let span = doc.text().line_span(line);
        let hidden = self.live_hidden_prefix(line);
        Some((span.start + hidden.min(span.end - span.start), span.end))
    }

    /// 处理可编辑预览上的拖动选择：选区从按下处延伸到鼠标下方的字。
    pub(super) fn drag_live(&mut self, x: f32, y: f32) {
        let Some(drag) = self.preview.markdown.live_drag else {
            return;
        };
        let origin = drag.origin;
        let Some(source) = crate::app::preview::markdown::laid::source_at(self, x, y) else {
            return;
        };
        let upstream = drag.mode == LiveDragMode::Character && self.live_row_affinity(source, y);
        let line_span = (drag.mode == LiveDragMode::Line)
            .then(|| self.live_line_span(source))
            .flatten();
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let pos = rope.byte_to_char(source.min(rope.len_bytes()));
        self.preview.markdown.line_end = upstream.then_some((pos, doc.revision));
        doc.selection = match drag.mode {
            LiveDragMode::Character => winc_core::Selection::new(origin.0, pos),
            LiveDragMode::Word if pos < origin.0 => {
                winc_core::Selection::new(origin.1, winc_core::movement::word_at(doc.text(), pos).0)
            }
            LiveDragMode::Word => {
                winc_core::Selection::new(origin.0, winc_core::movement::word_at(doc.text(), pos).1)
            }
            LiveDragMode::Line => {
                let Some((start, end)) = line_span else {
                    return;
                };
                if end <= origin.0 {
                    winc_core::Selection::new(origin.1, start)
                } else if start >= origin.1 {
                    winc_core::Selection::new(origin.0, end)
                } else {
                    winc_core::Selection::new(origin.0, origin.1)
                }
            }
        };
        self.reset_blink();
    }

    /// 可编辑的预览在本帧是否将光标所在的块显示为原文。
    ///
    /// 在预览上点击、移动光标或输入之后才显示原文；刚打开、仅阅读时整篇均按排版显示，
    /// 不会有某一块突然切换为原文。排版之前调用。
    pub(crate) fn live_editing(&mut self) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let (Some(source), Some(doc)) = (self.live_caret_source(), self.editor.active()) else {
            return false;
        };
        let now = (doc.id, source, doc.revision);
        let md = &mut self.preview.markdown;
        if md.align == Some((doc.id, ModeAlignment::Caret))
            || md.followed.is_some_and(|f| f.0 == doc.id && f != now)
        {
            md.editing = Some(doc.id);
        }
        md.editing == Some(doc.id)
    }

    /// 可编辑的预览中是否显示文字光标：在当前文档的预览上点击、移动光标或输入之后显示
    /// （见 [`App::live_editing`]）。
    pub(crate) fn live_caret_shown(&self) -> bool {
        let id = self.editor.active().map(|d| d.id);
        id.is_some() && self.preview.markdown.editing == id
    }

    /// 在可编辑的预览中开始编辑（点击、移动光标、组字）：光标所在的块显示原文。
    pub(in crate::app) fn start_live_editing(&mut self) {
        self.preview.markdown.scoped_selection = None;
        self.preview.markdown.cancel_place();
        self.preview.markdown.editing = self.editor.active().map(|d| d.id);
    }

    /// 普通插行后清除旧的水平移动目标，并在可编辑预览中显示新行光标。
    pub(in crate::app) fn finish_live_line_insertion(&mut self) {
        if self.markdown_live() {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
    }

    /// 记下可编辑预览中的查找跳转，排版后按匹配的真实位置居中；其他视图返回 `false`。
    ///
    /// 查询自动选中首个结果、回车再次命中同一个结果都必须重新定位，不能依赖光标位置变化。
    pub(in crate::app) fn reveal_live_find_match(&mut self, start: usize, end: usize) -> bool {
        if !self.markdown_live() {
            return false;
        }
        self.preview.markdown.cancel_place();
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let md = &mut self.preview.markdown;
        md.cancel_caret_alignment();
        md.pending_find = Some((doc.id, doc.revision, (start, end)));
        md.editing = Some(doc.id);
        md.line_end = None;
        if let Some(trace) = self.bars.find.trace() {
            trace.event(
                "live_queued",
                format_args!(
                    "document={} revision={} start={start} end={end}",
                    doc.id.0, doc.revision
                ),
            );
        }
        self.request_redraw();
        true
    }

    /// 关闭查找或更新查询时取消旧的排版后跳转，避免过期结果在下一帧重新定位。
    pub(in crate::app) fn cancel_live_find_match(&mut self) {
        self.preview.markdown.pending_find = None;
    }

    /// 当前可编辑预览是否仍在等待定位。
    pub(in crate::app) fn live_find_waiting(&self) -> bool {
        self.preview.markdown.pending_find.is_some()
    }

    /// 排版、首次对齐和阅读位置恢复之后，消费一次查找跳转；后续手动滚动不再被光标拉回。
    pub(crate) fn apply_live_find_match(&mut self) {
        let Some((id, revision, (start, end))) = self.preview.markdown.pending_find else {
            return;
        };
        let live = self.markdown_live();
        let active = self.editor.active();
        let Some(doc) = active.filter(|doc| {
            live && doc.id == id
                && doc.revision == revision
                && (doc.selection.from(), doc.selection.to()) == (start, end)
        }) else {
            if let Some(trace) = self.bars.find.trace() {
                trace.event(
                    "live_cancelled",
                    format_args!(
                        "live={live} expected=({},{revision},{start},{end}) actual={:?}",
                        id.0,
                        active.map(|doc| (
                            doc.id.0,
                            doc.revision,
                            doc.selection.from(),
                            doc.selection.to()
                        )),
                    ),
                );
            }
            self.preview.markdown.pending_find = None;
            return;
        };
        let Some(rope) = doc.text().rope() else {
            if let Some(trace) = self.bars.find.trace() {
                trace.event("live_cancelled", format_args!("reason=no_source_rope"));
            }
            self.preview.markdown.pending_find = None;
            return;
        };
        let byte = |pos: usize| rope.char_to_byte(pos.min(rope.len_chars()));
        let (first, last, head) = (
            byte(start),
            byte(end.saturating_sub(1).max(start)),
            byte(end),
        );
        let layout_head = self.live_layout_source().unwrap_or(head);
        let md = &mut self.preview.markdown;
        // 后台解析尚未追上当前文档时保留请求，避免按旧排版的位置跳转。
        if md.doc != Some(id) || md.checked != Some(revision) {
            if let Some(trace) = self.bars.find.trace() {
                trace.waiting(
                    "live_wait_parse",
                    format_args!(
                        "expected=({},{revision}) actual=({:?},{:?})",
                        id.0,
                        md.doc.map(|id| id.0),
                        md.checked
                    ),
                );
            }
            return;
        }
        let scroll = md.scroll();
        let Some(laid) = md.layout.as_mut() else {
            if let Some(trace) = self.bars.find.trace() {
                trace.waiting("live_wait_layout", format_args!("layout_present=false"));
            }
            return;
        };
        // 表格可能被用户横向滚离匹配；缓存记录的是上一次的光标，显式跳转需要重新计算。
        laid.followed = None;
        laid.caret.set(None);
        laid.follow_caret(layout_head);
        laid.follow_caret(first);
        // 太长的匹配优先显示开头，后续常规光标跟随不再把它滚到末尾。
        laid.followed = Some(layout_head);
        let point = laid.caret_point(first);
        if let Some(trace) = self.bars.find.trace() {
            let block = laid
                .ranges
                .iter()
                .rposition(|range| range.start <= first && first <= range.end);
            let layout_state = block.and_then(|i| {
                let entry = laid.blocks.get(i)?;
                Some((
                    laid.resolved(i),
                    laid.stale.get(i).copied().unwrap_or(false),
                    entry.block.is_shed(),
                    entry.block.items.len(),
                ))
            });
            trace.event(
                "live_coordinates",
                format_args!(
                    "start_byte={first} last_byte={last} head_byte={head} layout_head={layout_head} parse_serial={} block={block:?} block_resolved_stale_shed_items={layout_state:?} incomplete={} point={point:?}",
                    md.parse_serial,
                    laid.incomplete(),
                ),
            );
        }
        let Some((_, y, h)) = point else {
            if let Some(trace) = self.bars.find.trace() {
                trace.event("live_dropped", format_args!("reason=no_coordinates"));
            }
            md.pending_find = None;
            return;
        };
        let bottom = laid.caret_point(last).map_or(y + h, |(_, y, h)| y + h);
        let bar = self.layout.search;
        let covered = if bar.h > 0.0 && bar.x < md.area.right() && bar.right() > md.area.x {
            (bar.bottom() - md.area.y + 8.0).clamp(0.0, md.area.h)
        } else {
            0.0
        };
        let sticky = laid
            .sticky_header(md.area, scroll, None)
            .map_or(0.0, |header| header.rect.h);
        let top = covered.max(sticky);
        let available = (md.area.h - top).max(h);
        // 跨行匹配能放下一屏时整体居中，太长时居中开头所在行。
        let height = if bottom - y <= available {
            bottom - y
        } else {
            h
        };
        let to = y + height / 2.0 - top - available / 2.0;
        md.pending_find = None;
        md.followed = Some((id, head, revision));
        md.motion = None;
        self.glide_pane_to(ScrollTarget::Markdown, to);
        if let Some(trace) = self.bars.find.trace() {
            let md = &self.preview.markdown;
            trace.event(
                "live_scroll",
                format_args!(
                    "from={scroll:.2} requested={to:.2} applied={:.2} max={:.2} covered={covered:.2} sticky={sticky:.2} match_top={y:.2} match_bottom={bottom:.2}",
                    md.scroll(),
                    md.max_scroll(),
                ),
            );
        }
    }

    /// 可编辑的预览中光标位置改变（输入、点击、移动、查找）后，滚动使光标可见并与边缘保留
    /// 一行的距离；光标未移动、仅滚动时不处理。
    ///
    /// 排版完成之后、绘制之前调用。
    pub(crate) fn follow_live_caret(&mut self, keep_scroll: bool) {
        let source = self
            .markdown_live()
            .then(|| self.live_caret_source())
            .flatten();
        let (Some(source), Some(doc)) = (source, self.editor.active()) else {
            self.preview.markdown.followed = None;
            return;
        };
        let now = (doc.id, source, doc.revision);
        let moved = self
            .preview
            .markdown
            .followed
            .is_some_and(|f| f.0 == doc.id && f != now);
        self.preview.markdown.followed = Some(now);
        if !moved
            || keep_scroll
            || self.preview.markdown.editing != Some(doc.id)
            || self.preview.markdown.pending_find.is_some()
        {
            return;
        }
        let Some(laid) = self.preview.markdown.layout.as_ref() else {
            return;
        };
        let Some(point @ (_, y, h)) = self
            .live_layout_source()
            .and_then(|source| laid.caret_point(source))
        else {
            return;
        };
        // 点击或编辑吸顶表头时，光标已在可见的副本中，不跳回表格的自然起点。
        let md = &self.preview.markdown;
        let origin = md.area.y - md.scroll();
        if let Some(head) = laid.sticky_header(md.area, md.scroll(), md.motion.as_ref()) {
            let shift = head.caret_shift(point, laid.left, origin);
            if shift > 0.0
                && origin + y + shift >= head.rect.y
                && origin + y + h + shift <= head.rect.bottom()
            {
                return;
            }
        }
        if self.markdown_typewriter() && self.scroll.keyed {
            // 打字机模式：平滑地滚到光标所在的行停在中间。
            let view = self.preview.markdown.area.h;
            let to = (y + h / 2.0 - view / 2.0).max(0.0);
            let before = self.preview.markdown.scroll();
            if (to - before).abs() >= 1.0 {
                // 每换一行都平滑滚动，不论距离远近。
                self.set_pane_scroll(ScrollTarget::Markdown, to);
                let min = crate::app::scroll::editor::TYPEWRITER_MIN as f32;
                self.glide_pane_over(ScrollTarget::Markdown, before, min);
            }
            return;
        }
        // 用键盘移动时离边缘留一行，点击时只在被挡住时滚动。
        let keyed = self.scroll.keyed;
        let covered = laid
            .sticky_header(md.area, md.scroll(), md.motion.as_ref())
            .map_or(0.0, |head| head.rect.bottom() - md.area.y);
        let (scroll, view) = (md.scroll(), md.area.h);
        let margin = if keyed { h.min(view / 4.0) } else { 0.0 };
        let to = if y - margin < scroll + covered {
            y - margin - covered
        } else if y + h + margin > scroll + view {
            y + h + margin - view
        } else {
            return;
        };
        if keyed {
            self.glide_pane_to(ScrollTarget::Markdown, to);
        } else {
            self.preview.markdown.scroll_to(to);
        }
    }
}
