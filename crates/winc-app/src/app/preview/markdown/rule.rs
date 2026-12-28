//! 分隔线的结构选择、删除与回车：维护真实空段、父容器、CRLF 和撤销选区。

use super::line_end;
use super::*;
use std::ops::Range;
use winc_preview::markdown::Block;

impl App {
    /// 当前源码行上的真实分隔线标记，排除换行以及引用、列表等外围标记。
    pub(super) fn markdown_rule_at(&self, source: usize) -> Option<Range<usize>> {
        if !self.markdown_live() {
            return None;
        }
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        if !doc.edits_text()
            || doc.readonly_reason().is_some()
            || md.doc != Some(doc.id)
            || md.checked != Some(doc.revision)
        {
            return None;
        }
        let rope = doc.text().rope()?;
        let line = rope.byte_to_line(source.min(rope.len_bytes()));
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end(rope, line));
        let parsed = md.parsed.as_ref()?;
        let at = parsed
            .blocks
            .iter()
            .zip(&parsed.ranges)
            .filter(|(_, range)| range.start <= end && start <= range.end)
            .find_map(|(block, range)| rule_source(block, range.start, start..end))?;
        Some(at..end)
    }

    /// 精确选中的分隔线由文档选区推导，不另存会随编辑失效的节点状态。
    pub(crate) fn selected_markdown_rule(&self) -> Option<Range<usize>> {
        let doc = self.editor.active()?;
        if doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let from = rope.char_to_byte(doc.selection.from().min(rope.len_chars()));
        let to = rope.char_to_byte(doc.selection.to().min(rope.len_chars()));
        if rope.byte_to_line(from) != rope.byte_to_line(to) {
            return None;
        }
        let rule = self.markdown_rule_at(from)?;
        (rule == (from..to)).then_some(rule)
    }

    /// 鼠标点击或普通上下键进入分隔线时，选择整个结构节点。
    pub(super) fn select_markdown_rule_at(&mut self, source: usize) -> bool {
        let Some(rule) = self.markdown_rule_at(source) else {
            return false;
        };
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let selected =
            winc_core::Selection::new(rope.byte_to_char(rule.start), rope.byte_to_char(rule.end));
        doc.goal_cell = None;
        doc.record_cursors();
        doc.collapse_selections();
        doc.selection = selected;
        self.preview.markdown.clicked = Some(rule.start);
        self.preview.markdown.live_drag = None;
        self.preview.markdown.selection = None;
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.caret_hidden();
        self.ime.cursor = None;
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 退格先选中相邻结构节点，下一次才删除；显式空段、正文中间和多选仍走原来的编辑路径。
    pub(super) fn live_rule_backspace(&mut self, select_previous: bool) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.edits_text()
            || doc.readonly_reason().is_some()
            || !doc.extra_selections().is_empty()
        {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let empty = doc.selection.is_empty();
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let possible = if empty {
            if !select_previous
                || self.pointer.modifiers.shift_key()
                || self.pointer.modifiers.alt_key()
            {
                return false;
            }
            let start = rope.line_to_byte(rope.byte_to_line(caret));
            rope.byte_slice(start..caret).chars().all(|c| {
                c.is_whitespace()
                    || c.is_ascii_digit()
                    || matches!(c, '>' | '.' | ')' | '-' | '*' | '_')
            })
        } else {
            let from = rope.char_to_byte(doc.selection.from().min(rope.len_chars()));
            let to = rope.char_to_byte(doc.selection.to().min(rope.len_chars()));
            rope.byte_to_line(from) == rope.byte_to_line(to)
                && rope
                    .byte_slice(from..to)
                    .chars()
                    .all(|c| c.is_whitespace() || matches!(c, '-' | '*' | '_'))
        };
        if !possible {
            return empty
                && self
                    .live_leaf()
                    .is_some_and(|leaf| !leaf.prose && !leaf.table)
                && self.select_markdown_rule_at(caret);
        }
        if empty {
            let line = rope.byte_to_line(caret);
            if !rule_marker_line(rope, line) {
                let Some(mut above) = line.checked_sub(1) else {
                    return false;
                };
                if rule_separator_line(rope, above) {
                    let Some(previous) = above.checked_sub(1) else {
                        return false;
                    };
                    above = previous;
                }
                if !rule_marker_line(rope, above) {
                    return false;
                }
            }
        }
        // 连续退格和撤销可以先于重绘；只在可能的节点/段首边界上同步当前 AST。
        if !self.refresh_live_parse(true) {
            return false;
        }
        if self.live_rule_delete() {
            return true;
        }
        if !empty {
            return false;
        }
        let Some(parsed) = self.preview.markdown.parsed.as_ref() else {
            return false;
        };
        let leaf = parsed
            .leaves
            .partition_point(|leaf| leaf.range.start <= caret)
            .checked_sub(1)
            .and_then(|i| parsed.leaves.get(i));
        if leaf.is_some_and(|leaf| caret < leaf.range.end && (leaf.code || leaf.table || leaf.html))
        {
            return false;
        }
        if self.select_markdown_rule_at(caret) {
            return true;
        }
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return false;
        };
        let line = rope.byte_to_line(caret);
        let start = rope.line_to_byte(line);
        let text = source_line(rope, line);
        if winc_preview::markdown::enter::has_list_marker(&text) {
            return false;
        }
        let depth = quote_depth(&text);
        let blank = rule_blank_line(rope, line, depth);
        if !blank && self.live_leaf().is_some_and(|leaf| !leaf.prose) {
            return false;
        }
        let mut above = line;
        let mut gaps = 0;
        while above > 0 {
            above -= 1;
            if !rule_blank_line(rope, above, depth) {
                break;
            }
            if gaps == 1
                || self.rule_empty_line(above)
                || quote_depth(&source_line(rope, above)) < depth
            {
                return false;
            }
            gaps += 1;
        }
        if above == line || rule_blank_line(rope, above, depth) {
            return false;
        }
        let Some(rule) = self.markdown_rule_at(rope.char_to_byte(line_end(rope, above))) else {
            return false;
        };
        let above_text = source_line(rope, above);
        let prefix = &above_text[..rule.start - rope.line_to_byte(above)];
        if prefix.bytes().filter(|&b| b == b'>').count() != depth {
            return false;
        }
        let Some(parsed) = self.preview.markdown.parsed.as_ref() else {
            return false;
        };
        let current_root = rule_root_at(&parsed.ranges, caret, rope.len_bytes());
        let rule_root = rule_root_at(&parsed.ranges, rule.start, rope.len_bytes());
        let container = |root: Option<usize>| {
            root.and_then(|i| parsed.blocks.get(i))
                .is_some_and(|block| {
                    matches!(
                        block,
                        Block::Quote(..)
                            | Block::List(..)
                            | Block::Footnote(..)
                            | Block::Details { .. }
                    )
                })
        };
        let in_container = container(current_root) || container(rule_root);
        let quote = quote_prefix_end(&text);
        let (_, indent) = winc_preview::markdown::enter::margins(&text);
        let above_quote = prefix.rfind('>').map_or(0, |at| {
            at + 1
                + usize::from(
                    prefix
                        .as_bytes()
                        .get(at + 1)
                        .is_some_and(|b| matches!(b, b' ' | b'\t')),
                )
        });
        let continuation = if rule_root
            .and_then(|i| parsed.blocks.get(i))
            .is_some_and(|block| matches!(block, Block::Footnote(..)))
            && !rule_prefix_is_container(prefix)
        {
            4
        } else {
            prefix.len().saturating_sub(above_quote)
        };
        if in_container
            && current_root != rule_root
            && (current_root.is_some() || !blank || indent != continuation)
        {
            return false;
        }
        let hidden = self.live_hidden_prefix(line);
        let mut visible = rope.char_to_byte(rope.line_to_char(line) + hidden);
        if blank {
            // 空容器行没有正文叶子；不能把额外输入的空格也误当作隐藏前缀。
            visible = start
                + if in_container {
                    (quote + continuation).min(text.len())
                } else {
                    0
                };
        }
        if caret != start && caret != visible {
            return false;
        }
        self.select_markdown_rule_at(rule.start)
    }

    /// 删除节点及其不可见分隔，保留真实空段和父容器；光标落到相邻真实行首。
    pub(super) fn live_rule_delete(&mut self) -> bool {
        let Some(rule) = self.selected_markdown_rule() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let Some(parsed) = self.preview.markdown.parsed.as_ref() else {
            return false;
        };
        let line = rope.byte_to_line(rule.start);
        let start = rope.line_to_byte(line);
        let text = source_line(rope, line);
        let prefix = &text[..rule.start - start];
        let root = rule_root_at(&parsed.ranges, rule.start, rope.len_bytes());
        let separator = |line| {
            if !rule_separator_line(rope, line) {
                return false;
            }
            let row = source_line(rope, line);
            !row.contains('>')
                || rule_root_at(
                    &parsed.ranges,
                    rope.line_to_byte(line) + quote_prefix_end(&row),
                    rope.len_bytes(),
                ) == root
        };
        let previous = (0..line)
            .rev()
            .find(|&line| !separator(line) || self.rule_empty_line(line));
        let following = (line + 1..rope.len_lines())
            .find(|&line| !separator(line) || self.rule_empty_line(line));
        let visible = |line| self.live_visible(rope.line_to_char(line), true);
        let root_of_line = |line| {
            rule_root_at(
                &parsed.ranges,
                rope.char_to_byte(visible(line)),
                rope.len_bytes(),
            )
        };
        let next_keeps_item = following.is_some_and(|next| {
            root_of_line(next) == root
                && !winc_preview::markdown::enter::has_list_marker(&source_line(rope, next))
                && (self.rule_empty_line(next)
                    || rope.char_to_byte(rope.line_to_char(next) + self.live_hidden_prefix(next))
                        - rope.line_to_byte(next)
                        >= prefix.len())
        });
        // 列表项和命名定义行仍有子节点时，保留其头部；清空标记不会把容器头变成普通空行。
        let keep_header = !rule_prefix_is_container(prefix)
            || (winc_preview::markdown::enter::has_list_marker(prefix) && next_keeps_item);
        let end_of_line = |line| {
            rope.try_line_to_byte(line + 1)
                .unwrap_or_else(|_| rope.len_bytes())
        };
        let mut remove = rule.clone();
        let mut inserted = String::new();
        if !keep_header {
            remove.start = previous.map_or(0, |before| {
                if following.is_none() && self.rule_empty_line(before) {
                    rope.char_to_byte(line_end(rope, before))
                } else {
                    end_of_line(before)
                }
            });
            remove.end = following.map_or(rope.len_bytes(), |after| rope.line_to_byte(after));
            if let Some((before, after)) = previous.zip(following)
                && !self.rule_empty_line(before)
            {
                let before_text = source_line(rope, before);
                let after_text = source_line(rope, after);
                let same_root =
                    root_of_line(before).is_some() && root_of_line(before) == root_of_line(after);
                let list_boundary = same_root
                    && winc_preview::markdown::enter::has_list_marker(prefix)
                    && winc_preview::markdown::enter::has_list_marker(&after_text)
                    && winc_preview::markdown::enter::same_list(
                        &after_text,
                        [text.as_str()].into_iter(),
                    );
                let had_separator =
                    (before + 1..after).any(|row| row != line && rule_separator_line(rope, row));
                if !list_boundary || had_separator {
                    let prefix_depth = prefix.bytes().filter(|&b| b == b'>').count();
                    let depth_of_line = |line, row: &str| {
                        let start = rope.line_to_byte(line);
                        let end = rope
                            .char_to_byte(visible(line))
                            .saturating_sub(start)
                            .min(row.len());
                        quote_depth(row).max(row[..end].bytes().filter(|&b| b == b'>').count())
                    };
                    let mut depth = if same_root {
                        prefix_depth
                            .min(depth_of_line(before, &before_text))
                            .min(depth_of_line(after, &after_text))
                    } else {
                        0
                    };
                    for row in before + 1..after {
                        if row != line && rule_separator_line(rope, row) {
                            depth = depth.min(quote_depth(&source_line(rope, row)));
                        }
                    }
                    inserted = quote_gap(prefix, depth);
                    inserted.push_str(doc.line_ending.as_str());
                }
            }
        }
        // 受保护但没有文字的其它容器不是输入行；跳到实际可编辑内容，避免为光标造一行。
        let target_line = following
            .and_then(|first| {
                (first..rope.len_lines())
                    .find(|&line| !rule_separator_line(rope, line) || self.rule_empty_line(line))
            })
            .or_else(|| {
                previous.and_then(|last| {
                    (0..=last).rev().find(|&line| {
                        !rule_separator_line(rope, line) || self.rule_empty_line(line)
                    })
                })
            });
        let target = target_line.map_or_else(
            || {
                if keep_header {
                    rope.byte_to_char(rule.start)
                } else {
                    0
                }
            },
            visible,
        );
        let from = rope.byte_to_char(remove.start);
        let to = rope.byte_to_char(remove.end);
        let added = inserted.chars().count();
        let after = winc_core::Selection::point(if target >= to {
            target - (to - from) + added
        } else if target >= from {
            from + added
        } else {
            target
        });
        if self.apply_live_edit(remove, inserted, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }

    /// 空段落的源码锚点可以位于引用前缀之后，不能只比较物理行起点。
    fn rule_empty_line(&self, line: usize) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let Some(parsed) = self.preview.markdown.parsed.as_ref() else {
            return false;
        };
        if self.preview.markdown.checked != Some(doc.revision) || line >= rope.len_lines() {
            return false;
        }
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end(rope, line));
        let i = parsed
            .leaves
            .partition_point(|leaf| leaf.range.start < start);
        parsed.leaves[i..]
            .iter()
            .take_while(|leaf| leaf.range.start <= end)
            .any(|leaf| leaf.prose && leaf.range.is_empty())
    }

    /// 分隔线后的第一个空行只是排版分隔；一次回车直接进入可编辑的下一段，保留整条分隔线。
    pub(super) fn live_append_after_rule(&mut self) -> bool {
        if !self.markdown_live() || !self.parse_markdown_inline() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let selected_rule = self.selected_markdown_rule();
        if (!doc.selection.is_empty() && selected_rule.is_none())
            || !doc.extra_selections().is_empty()
        {
            return false;
        }
        let md = &self.preview.markdown;
        // 按解析类型判定，Setext 标题下划线和围栏代码内的 --- 不能当成分隔线。
        if md.checked != Some(doc.revision) {
            return false;
        }
        let Some(live) = self.live_leaf().filter(|live| !live.prose && !live.table) else {
            return false;
        };
        let (Some(rope), Some(parsed)) = (doc.text().rope(), md.parsed.as_ref()) else {
            return false;
        };
        // 嵌套引用和列表继续使用各自的回车规则；这里只处理独立的顶层分隔线。
        let Some(winc_preview::markdown::Block::Rule(Some(at))) = parsed.blocks.get(live.block)
        else {
            return false;
        };
        let head = selected_rule.as_ref().map_or_else(
            || doc.selection.head.min(rope.len_chars()),
            |rule| rope.byte_to_char(rule.end),
        );
        let line = rope.char_to_line(head);
        let line_end = line_end(rope, line);
        // 行内按回车仍拆开原文；只有行尾才保留完整分隔线并进入下一段。
        if head != line_end {
            return false;
        }
        let start = rope.line_to_byte(line);
        let end = rope.char_to_byte(line_end);
        let at = parsed.ranges[live.block].start + at;
        if !(start..end).contains(&at) {
            return false;
        }
        // 下方已有空行时复用行尾的完整换行；后面紧跟正文则留出独立空段，不移入后文。
        let reuse = end < rope.len_bytes()
            && line + 1 < rope.len_lines()
            && crate::app::preview::line_text(rope, line + 1)
                .trim()
                .is_empty();
        let ending = doc.line_ending.as_str();
        let inserted = ending.repeat(if reuse { 1 } else { 2 });
        let after =
            winc_core::Selection::point(rope.byte_to_char(end) + ending.chars().count() * 2);
        if self.apply_live_edit(end..end, inserted, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}

fn source_line(rope: &ropey::Rope, line: usize) -> String {
    let mut text = rope.line(line).to_string();
    text.truncate(text.trim_end_matches(['\r', '\n']).len());
    text
}

fn rule_prefix_is_container(prefix: &str) -> bool {
    prefix.chars().all(|c| {
        c.is_whitespace() || c.is_ascii_digit() || matches!(c, '>' | '.' | ')' | '-' | '+' | '*')
    })
}

fn quote_depth(line: &str) -> usize {
    line[..quote_prefix_end(line)]
        .bytes()
        .filter(|&b| b == b'>')
        .count()
}

/// 引用标记之后只消耗一个可选空格，保留用户额外输入的空白。
fn quote_prefix_end(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut cursor = 0;
    let mut end = 0;
    loop {
        while bytes.get(cursor).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b'>') {
            return end;
        }
        cursor += 1;
        if bytes.get(cursor).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            cursor += 1;
        }
        end = cursor;
    }
}

/// 补一个同层引用空行；列表头只保留缩进，不能重新生成列表项。
fn quote_gap(prefix: &str, depth: usize) -> String {
    let Some(at) = depth.checked_sub(1).and_then(|n| {
        prefix
            .char_indices()
            .filter(|&(_, c)| c == '>')
            .nth(n)
            .map(|(at, _)| at)
    }) else {
        return String::new();
    };
    let end = at
        + 1
        + usize::from(
            prefix
                .as_bytes()
                .get(at + 1)
                .is_some_and(|b| matches!(b, b' ' | b'\t')),
        );
    prefix[..end]
        .chars()
        .map(|c| {
            if c.is_whitespace() || c == '>' {
                c
            } else {
                ' '
            }
        })
        .collect()
}

fn rule_root_at(ranges: &[Range<usize>], source: usize, len: usize) -> Option<usize> {
    ranges
        .iter()
        .rposition(|range| range.start <= source && source < range.end.max(range.start + 1))
        .or_else(|| {
            (source == len)
                .then(|| {
                    ranges
                        .iter()
                        .rposition(|range| range.start <= source && source <= range.end)
                })
                .flatten()
        })
}

fn rule_separator_line(rope: &ropey::Rope, line: usize) -> bool {
    source_line(rope, line)
        .chars()
        .all(|c| c.is_whitespace() || c == '>')
}

/// 只作解析前的廉价筛选，最终仍由 AST 区分分隔线、Setext、代码和容器。
fn rule_marker_line(rope: &ropey::Rope, line: usize) -> bool {
    use winc_preview::markdown::cells;

    let row = source_line(rope, line);
    let row = row.trim_end();
    // GFM 允许表格分隔行省略末尾管道，它的末尾也可能是三个连字符。
    if row.contains('|') && cells::is_delimiter(cells::unquote(row)) {
        return false;
    }
    let Some(marker) = row
        .bytes()
        .next_back()
        .filter(|b| matches!(b, b'-' | b'*' | b'_'))
    else {
        return false;
    };
    row.bytes()
        .rev()
        .take_while(|&b| b == marker || matches!(b, b' ' | b'\t'))
        .filter(|&b| b == marker)
        .count()
        >= 3
}

fn rule_blank_line(rope: &ropey::Rope, line: usize, depth: usize) -> bool {
    let text = source_line(rope, line);
    if text.trim().is_empty() {
        return true;
    }
    let (quote, indent) = winc_preview::markdown::enter::margins(&text);
    quote_depth(&text) == depth
        && !winc_preview::markdown::enter::has_list_marker(&text)
        && text[quote + indent..].trim().is_empty()
}

fn rule_source(block: &Block, base: usize, line: Range<usize>) -> Option<usize> {
    match block {
        Block::Rule(Some(at)) => base.checked_add(*at).filter(|at| line.contains(at)),
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) | Block::Details { blocks, .. } => {
            blocks
                .iter()
                .find_map(|block| rule_source(block, base, line.clone()))
        }
        Block::List(_, items) => items
            .iter()
            .flat_map(|item| &item.blocks)
            .find_map(|block| rule_source(block, base, line.clone())),
        _ => None,
    }
}
