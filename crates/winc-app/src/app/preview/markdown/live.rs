//! Markdown 预览中的实时编辑：按键、回车、退格、列表缩进、围栏代码块和表格工具。
//!
//! 编辑落在源文档上，预览随之重新解析；光标的定位与移动在 `live_caret` 中。

use super::line_end;
use super::writing::lines_above;
use super::*;

mod fence_format;
mod image_delete;
mod inline_format;
mod replace;
mod rule_complete;

/// 可编辑预览中光标位于块间空行上时，需要在前后补齐的分隔空行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct LiveGaps {
    /// 是否在当前行之前补一个换行。
    pub leading: bool,
    /// 是否在当前行之后补一个换行。
    pub trailing: bool,
}

impl LiveGaps {
    /// 用前后分隔空行包裹 `text`，并按前补空行平移字节选区 `select`。
    pub(in crate::app) fn pad(
        self,
        text: &str,
        select: std::ops::Range<usize>,
    ) -> (String, std::ops::Range<usize>) {
        let lead = if self.leading { "\n" } else { "" };
        let trail = if self.trailing { "\n" } else { "" };
        (
            format!("{lead}{text}{trail}"),
            select.start + lead.len()..select.end + lead.len(),
        )
    }
}

impl App {
    /// 可编辑的预览中 ↑↓ 按显示行移动光标（加 ⇧ 扩展选区），`PageUp` / `PageDown` 移动一屏；
    /// 正文里的回车、⇧ 回车见 [`App::live_enter`]。
    ///
    /// 其余的键返回 `false`，交给编辑区按普通编辑处理（输入、删除、←→、⌘↑↓ 等都作用于文档）。
    pub(super) fn live_key(&mut self, key: &Key, cmd: bool, area: cpui_render::Rect) -> bool {
        self.preview.markdown.cancel_place();
        self.parse_markdown_inline();
        // 连续按键可能先于下一帧；逐次累计未变前缀，不让短期编辑日志丢失表格的原位置。
        self.markdown_drift();
        // Windows 上以左 `Ctrl`+`Alt` 输入字符时 `cmd` 已为假，这时的 `Alt` 属于字符输入（见 `App::types_altgr`）。
        let alt = self.pointer.modifiers.alt_key()
            && !(cfg!(windows) && !cmd && self.pointer.modifiers.control_key());
        // 多光标编辑只走整组事务，不能由单光标的表格、列表或分隔线命令接管。
        if self.editor.active().is_some_and(|doc| doc.has_cursors()) {
            return !cmd && !alt && self.live_cursor_key(key, area.h);
        }
        // 刚打开预览尚未点击或输入进入编辑态时，方向键、翻页键与 Home/End 直接按当前视口滚动，
        // 不显示光标也不展开 Markdown 源码。
        if !self.live_editing()
            && !self.pointer.modifiers.shift_key()
            && !alt
            && self.scroll_markdown_key(key, cmd, area, false)
        {
            return true;
        }
        // macOS 上 ⌘← / ⌘→ 与 Home / End 相同，移到显示行的开头、末尾。
        if cfg!(target_os = "macos") && cmd && !self.pointer.modifiers.alt_key() {
            match key {
                Key::Named(NamedKey::ArrowLeft) => return self.live_line_edge(false),
                Key::Named(NamedKey::ArrowRight) => return self.live_line_edge(true),
                _ => {}
            }
        }
        // 代码块、公式中 ⌘↩ 在块之后另起一段。
        if cmd
            && !self.pointer.modifiers.alt_key()
            && !self.pointer.modifiers.shift_key()
            && *key == Key::Named(NamedKey::Enter)
            && self.live_leave_fenced()
        {
            return true;
        }
        // 任务项中 ⌘↩ 勾选或取消勾选。
        if cmd
            && !self.pointer.modifiers.alt_key()
            && !self.pointer.modifiers.shift_key()
            && *key == Key::Named(NamedKey::Enter)
            && self.live_toggle_tasks()
        {
            return true;
        }
        if self.live_table_key(key, cmd) {
            return true;
        }
        if cmd || alt {
            return false;
        }
        use winc_preview::markdown::cells::Step;
        let shift = self.pointer.modifiers.shift_key();
        match key {
            Key::Named(NamedKey::Tab) => {
                return self.live_table_step(if shift { Step::Previous } else { Step::Next })
                    || self.shift_list(shift, false);
            }
            Key::Named(NamedKey::Enter) if !shift && self.live_table_step(Step::Down) => {
                return true;
            }
            // 分隔线那一行上按回车：按 `/` 菜单的「分隔线」在其下另起一段。
            Key::Named(NamedKey::Enter) => return self.live_enter(shift, false),
            Key::Named(NamedKey::Backspace) => return self.live_backspace(),
            Key::Named(NamedKey::Delete) => return self.live_delete(),
            Key::Named(NamedKey::Home) => return self.live_line_edge(false),
            Key::Named(NamedKey::End) => return self.live_line_edge(true),
            Key::Named(NamedKey::ArrowLeft) => return self.live_horizontal(false),
            Key::Named(NamedKey::ArrowRight) => return self.live_horizontal(true),
            Key::Named(NamedKey::Space) if self.live_space(shift) => return true,
            Key::Character(c) if c == " " && self.live_space(shift) => return true,
            Key::Character(c) if (c == "`" || c == "~") && self.live_fence_char(c) => {
                return true;
            }
            _ => {}
        }
        let page = (area.h * 0.9).max(self.fonts.line_height);
        let (down, by) = match key {
            Key::Named(NamedKey::ArrowUp) => (false, None),
            Key::Named(NamedKey::ArrowDown) => (true, None),
            Key::Named(NamedKey::PageUp) => (false, Some(page)),
            Key::Named(NamedKey::PageDown) => (true, Some(page)),
            _ => return false,
        };
        self.live_vertical(down, by)
    }

    /// 命令回车是否有 Markdown 专用含义，供通用插行快捷键让出给原有的按键处理。
    pub(in crate::app) fn live_command_enter_available(&self) -> bool {
        if !self.markdown_live() || self.editor.active().is_some_and(|doc| doc.has_cursors()) {
            return false;
        }
        if self.live_fenced().is_some_and(|fenced| fenced.closed) {
            return true;
        }
        let Some((first, last, _)) = self.selected_lines() else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return false;
        };
        (first..=last).any(|line| {
            winc_preview::markdown::enter::task_box(&crate::app::preview::line_text(rope, line))
                .is_some()
        })
    }

    /// 切换选中的各行（没有选区时是光标所在的一行）中任务项的勾选框：有未勾选的项时全部
    /// 勾选，否则全部取消，一次撤销即可恢复。其中没有任务项时返回 `false`。
    fn live_toggle_tasks(&mut self) -> bool {
        let Some((first, last, _)) = self.selected_lines() else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        let boxes: Vec<(usize, bool)> = (first..=last)
            .filter_map(|l| {
                let line = crate::app::preview::line_text(rope, l);
                let (at, checked) = winc_preview::markdown::enter::task_box(&line)?;
                Some((rope.line_to_byte(l) + at, checked))
            })
            .collect();
        if boxes.is_empty() {
            return false;
        }
        let check = boxes.iter().any(|&(_, checked)| !checked);
        if let Some(doc) = self.editor.active_mut() {
            doc.begin_undo_group();
        }
        for (at, checked) in boxes {
            if checked != check {
                self.toggle_markdown_task(at, false);
            }
        }
        if let Some(doc) = self.editor.active_mut() {
            doc.end_undo_group();
        }
        true
    }

    /// 执行表格工具栏或右键菜单「表格」中的操作 `op`。
    ///
    /// `op` 可用的值见 `view::preview::markdown` 的 `table_tools`。修改规则见
    /// `winc_preview::markdown::cells::change`，`delete` 删除整张表，一次撤销即可恢复。
    /// 光标不在表格中、或操作无效（删除表头、删除最后一列）时返回 `false`。
    pub(crate) fn live_table_tool(&mut self, op: &str) -> bool {
        use winc_preview::markdown::Align;
        use winc_preview::markdown::cells::{self, Change};
        if self.editor.active().is_some_and(|doc| doc.has_cursors()) {
            return false;
        }
        let Some(live) = self.live_leaf().filter(|l| l.table) else {
            return false;
        };
        let Some(caret) = self.live_caret_source() else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        let leaf = live.leaf.start..live.leaf.end.min(rope.len_bytes());
        let text = rope.byte_slice(leaf.clone()).to_string();
        let change = match op {
            "row-above" => Change::RowAbove,
            "row" => Change::RowBelow,
            "column-left" => Change::ColumnLeft,
            "column" => Change::ColumnRight,
            "delete-row" => Change::DeleteRow,
            "delete-column" => Change::DeleteColumn,
            "left" => Change::Align(Align::Left),
            "center" => Change::Align(Align::Center),
            "right" => Change::Align(Align::Right),
            "none" => Change::Align(Align::None),
            "delete" => {
                let rest = replace::after_table_removal(rope, &leaf, &text);
                return self.replace_live_text(leaf.start, &text, rest, leaf.start);
            }
            _ => return false,
        };
        let Some((new, at)) = cells::change(&text, caret.saturating_sub(leaf.start), change) else {
            return false;
        };
        self.replace_live_text(leaf.start, &text, &new, leaf.start + at)
    }

    /// 预览结构修改使用真正的用户选区记录撤销历史，而不是替换片段的临时选区。
    pub(super) fn apply_live_edit(
        &mut self,
        range: std::ops::Range<usize>,
        inserted: String,
        after: winc_core::Selection,
    ) -> bool {
        let collapse = (!range.is_empty() && inserted.chars().all(char::is_whitespace))
            .then(|| self.live_collapsible_line())
            .flatten();
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        if !doc.edits_text() {
            return false;
        }
        let lines_before = doc.text().line_count();
        let revision = doc.revision;
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let range =
            winc_core::Selection::new(rope.byte_to_char(range.start), rope.byte_to_char(range.end));
        let before = doc.selection;
        // 仍按实际要替换的范围执行只读/大选区检查；校验后立即恢复用户的选区。
        doc.selection = range;
        let blocked = doc.edit_blocked(&winc_editor::Command::Insert(String::new()));
        doc.selection = before;
        if let Some(reason) = blocked {
            self.flash(reason);
            return false;
        }
        let mut transaction = winc_core::edit::replace_selection(
            doc.text(),
            range,
            &inserted,
            winc_core::EditKind::Other,
        );
        transaction.before = before;
        transaction.after = after;
        doc.collapse_selections();
        doc.goal_cell = None;
        doc.apply(transaction);
        let lines_changed = doc.text().line_count() != lines_before;
        let collapsed = collapse.is_some_and(|line| self.live_collapse_emptied_gap(line));
        // 沿用普通编辑的收尾：行数变化时刷新行号和外层有序列表，解析仍走正常版本检查。
        if lines_changed || collapsed {
            self.relayout();
            self.renumber_markdown_lists(revision);
        }
        self.ensure_caret_visible();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 在视觉边界输入时保留实际的旧光标，供撤销回到输入前的位置。
    fn apply_live_boundary_edit(
        &mut self,
        range: std::ops::Range<usize>,
        inserted: String,
        caret: usize,
    ) {
        if self.apply_live_edit(range, inserted, winc_core::Selection::point(caret)) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
    }

    /// 输入空格完成顶层列表记号时去掉行首缩进。`replaced` 是简写转换在光标前消耗的字节数。
    pub(in crate::app) fn live_complete_list_marker(
        &mut self,
        input: &str,
        replaced: usize,
    ) -> bool {
        use winc_preview::markdown::enter;

        if !input.ends_with(' ')
            || input.len() > 11
            || !self.markdown_live()
            || !self.preedit_at(Focus::Editor).is_empty()
        {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.selection.is_empty() || doc.has_cursors() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let line = rope.byte_to_line(caret);
        let first = rope.line_to_char(line);
        let start = rope.line_to_byte(line);
        let Some(prefix_end) = caret.checked_sub(replaced).filter(|&end| end >= start) else {
            return false;
        };
        if prefix_end == start || prefix_end - start + input.len() > 14 || rope.byte(start) != b' '
        {
            return false;
        }
        let before = rope.byte_slice(start..prefix_end).to_string();
        let Some(candidate) = enter::indented_list_marker(&before, input) else {
            return false;
        };
        let end = rope.char_to_byte(line_end(rope, line));
        if caret > end || !rope.byte_slice(caret..end).bytes().all(|b| b == b' ') {
            return false;
        }
        if !self.parse_markdown_inline() {
            return false;
        }
        let Some(parsed) = &self.preview.markdown.parsed else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return false;
        };
        let i = parsed.lines.partition_point(|&l| l <= line);
        let block = (0..i).rev().find(|&i| !parsed.ranges[i].is_empty());
        let context = block.map_or(0, |i| rope.line_to_byte(parsed.lines[i]));
        let mut source = rope.byte_slice(context..start).to_string();
        source.push_str(&candidate);
        // 公式、元数据等需要保留闭标记，才能正确识别所在的块。
        if let Some(i) = block {
            source.extend(rope.byte_slice(end..parsed.ranges[i].end.max(end)).chunks());
        }
        if !enter::top_level_list_item(&source, start - context, context == 0) {
            return false;
        }
        let text = candidate.trim_start_matches(' ').to_owned();
        let after = first + text.len();
        self.apply_live_boundary_edit(start..end, text, after);
        true
    }

    /// 返回光标位于表格中时右键菜单的「表格」子菜单；不在表格中时为 `None`。
    pub(in crate::app) fn live_table_menu(
        &self,
    ) -> Option<Vec<crate::app::input::context_menu::MenuEntry>> {
        use crate::app::input::context_menu::{MenuCommand, MenuEntry};
        self.live_leaf().filter(|l| l.table)?;
        let item = |op| MenuEntry::Item(MenuCommand::Table(op), true);
        Some(vec![
            item("row-above"),
            item("row"),
            item("column-left"),
            item("column"),
            MenuEntry::Separator,
            item("left"),
            item("center"),
            item("right"),
            MenuEntry::Separator,
            item("delete-row"),
            item("delete-column"),
            item("delete"),
        ])
    }

    /// 光标在表格的单元格中时，按 Tab、⇧Tab、回车切换单元格（见 `winc_preview::markdown::cells`）。
    ///
    /// 选中目标单元格的内容，随后的输入将替换该内容；在最后一行继续向下时新增一行。不在表格
    /// 中、或位于表头下方的分隔行时返回 `false`，交给编辑区处理（缩进、换行）。
    pub(super) fn live_table_step(&mut self, step: winc_preview::markdown::cells::Step) -> bool {
        use winc_preview::markdown::cells;
        let Some(live) = self.live_leaf().filter(|l| l.table) else {
            return false;
        };
        let Some(caret) = self.live_caret_source() else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        if !(live.leaf.start..=live.leaf.end).contains(&caret) {
            return false;
        }
        let text = rope.byte_slice(live.leaf.clone()).to_string();
        let Some(target) = cells::step(&text, caret - live.leaf.start, step) else {
            return false;
        };
        let select = target.select;
        if let Some((at, row)) = target.insert {
            let Some(doc) = self.editor.active() else {
                return false;
            };
            let Some(rope) = doc.text().rope() else {
                return false;
            };
            let mut insert = live.leaf.start + at;
            // cells 按 LF 切行；原文为 CRLF 时，在整对换行符之前插入新行。
            if insert > 0
                && insert < rope.len_bytes()
                && rope.byte(insert - 1) == b'\r'
                && rope.byte(insert) == b'\n'
            {
                insert -= 1;
            }
            let pos = rope.byte_to_char(insert);
            let ending = doc.line_ending.as_str();
            let inserted = row.replace('\n', ending);
            let char_at =
                |byte: usize| pos + row[..byte - at].replace('\n', ending).chars().count();
            let after = winc_core::Selection::new(char_at(select.start), char_at(select.end));
            // 行尾 | 后的内部插入点不属于任何单元格；Undo/Redo 应恢复原选区/目标单元格。
            if !self.apply_live_edit(insert..insert, inserted, after) {
                return true;
            }
        } else if let Some(doc) = self.editor.active_mut()
            && let Some(rope) = doc.text().rope()
        {
            let char_at = |b: usize| rope.byte_to_char((live.leaf.start + b).min(rope.len_bytes()));
            let (a, b) = (char_at(select.start), char_at(select.end));
            doc.goal_cell = None;
            doc.collapse_selections();
            doc.selection = winc_core::Selection::new(a, b);
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 键入文字 `text`（普通字符和输入法提交）。
    ///
    /// 在可编辑预览中块与块之间的空行上输入时，先补上分隔的空行（见 [`Self::live_gaps`]），使
    /// 输入成为独立的一段；补行与这次输入是同一个撤销单元。其余情况与 `Command::Insert` 相同。
    pub(in crate::app) fn insert_typed_text(&mut self, text: String) {
        let Some(gaps) = self.live_gaps(&text) else {
            self.run(winc_editor::Command::Insert(text));
            return;
        };
        self.with_live_gaps(gaps, |app| {
            app.run(winc_editor::Command::Insert(text));
        });
    }

    /// 在可编辑预览的当前空行前后按 `gaps` 补齐分隔空行后执行 `edit`，两者合并为同一个
    /// 撤销单元；文档不可用时直接返回。
    pub(in crate::app) fn with_live_gaps(&mut self, gaps: LiveGaps, edit: impl FnOnce(&mut Self)) {
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let head = doc.selection.head;
        let line = rope.char_to_line(head);
        let start = rope.line_to_byte(line);
        let blank = crate::app::preview::line_text(rope, line);
        let end = start + blank.len();
        let ending = doc.line_ending.as_str();
        // 保留整行空白及光标在空白中的位置；补行使用文档的行尾风格。
        let (padded, _) = gaps.pad(&blank, 0..0);
        let padded = padded.replace('\n', ending);
        let caret = head + usize::from(gaps.leading) * ending.chars().count();
        doc.history.begin_group();
        // 以真实光标记录第一笔事务，避免撤销到用于整行替换的临时选区。
        if self.apply_live_edit(start..end, padded, winc_core::Selection::point(caret)) {
            edit(self);
        }
        if let Some(doc) = self.editor.active_mut() {
            doc.history.end_group();
        }
    }

    /// 在可编辑预览的光标处键入 `text` 前要在这一行前后补的空行；不用补时为 `None`。
    ///
    /// Markdown 的段落之间要有空行：在块与块之间的空行上输入时，上一行有文字则新字与它连成
    /// 一段，下一行有文字则与它连成一段，因此在对应的一侧补一行。只处理单个光标、光标所在行只有
    /// 空白、输入的不只是空白的情况；代码块、公式等按原文显示的块里的空行是内容的一部分，
    /// ⇧ 回车留下的段内空行属于这一段（见 [`soft_break`]），都不补。只读光标所在行和上下各一行。
    fn live_gaps(&self, text: &str) -> Option<LiveGaps> {
        if text.contains(['\n', '\r']) || text.chars().all(char::is_whitespace) {
            return None;
        }
        self.live_blank_gaps()
    }

    /// 可编辑预览中光标停在正文空行上且无选区时，返回这一行前后是否紧邻非空行；
    /// 不在正文空行上或属于 ⇧ 回车段内换行时为 `None`。
    pub(in crate::app) fn live_blank_gaps(&self) -> Option<LiveGaps> {
        if !self.markdown_live() {
            return None;
        }
        let doc = self.editor.active()?;
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        if !line_is_blank(rope, line)
            || self.live_leaf().is_some_and(|l| !l.prose)
            || soft_break(doc, rope, head)
        {
            return None;
        }
        let leading = line > 0 && !line_is_blank(rope, line - 1);
        let trailing = line + 1 < rope.len_lines() && !line_is_blank(rope, line + 1);
        (leading || trailing).then_some(LiveGaps { leading, trailing })
    }

    /// 可编辑预览中即将执行删除前，若光标（或单行选区）位于独立的一行正文且其后有空行，
    /// 返回该行行号；删除使该行变空后由 [`Self::live_collapse_emptied_gap`] 收回紧随其后的一条
    /// 分隔空行，避免预览中凭空多出一个空段落。
    pub(in crate::app) fn live_collapsible_line(&self) -> Option<usize> {
        if !self.markdown_live() || self.live_leaf().is_some_and(|l| !l.prose) {
            return None;
        }
        let doc = self.editor.active()?;
        if !doc.extra_selections().is_empty() {
            return None;
        }
        let rope = doc.text().rope()?;
        let chars = rope.len_chars();
        let line = rope.char_to_line(doc.selection.from().min(chars));
        if rope.char_to_line(doc.selection.to().min(chars)) != line {
            return None;
        }
        if line_is_blank(rope, line) || !isolated_before_blank(rope, line) {
            return None;
        }
        Some(line)
    }

    /// 删除使原本独立的第 `line` 行变空后，收回紧随其后的一条分隔空行并并入同一次撤销；返回
    /// 是否收回了空行。
    ///
    /// 与 [`Self::insert_typed_text`] 补齐分隔空行互为逆操作：删空一段后预览保持原来的一个
    /// 空段落占位而不把后文下推，再次退格即可干净回到上一段末尾，不残留多余空块。
    pub(in crate::app) fn live_collapse_emptied_gap(&mut self, line: usize) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let head = doc.selection.head.min(rope.len_chars());
        if line >= rope.len_lines()
            || rope.char_to_line(head) != line
            || !line_is_blank(rope, line)
            || !isolated_before_blank(rope, line)
        {
            return false;
        }
        let (start, end) = if line + 2 < rope.len_lines() {
            (rope.line_to_char(line + 1), rope.line_to_char(line + 2))
        } else {
            (rope.line_end(line), rope.len_chars())
        };
        if start >= end {
            return false;
        }
        let removed = rope.slice(start..end).to_string();
        let before = doc.selection;
        let transaction = winc_core::Transaction::new(
            vec![winc_core::Change {
                start,
                removed,
                inserted: String::new(),
            }],
            before,
            before,
            winc_core::EditKind::Other,
        );
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        doc.amend(transaction);
        doc.history.seal();
        true
    }

    /// 处理正文（段落、标题、块之间的空行）中的回车：另起一段、列表续一项、空项退出一层；
    /// 按住 ⇧ 时段内换行（见 `winc_preview::markdown::enter`）。
    ///
    /// 光标在代码块、公式、表格、HTML 块中时返回 `false`，按编辑区的方式换行并保持缩进。
    /// 有选区时先替换选区：光标之前的文字截至选区开头，之后的文字从选区末尾算起。在空的引用
    /// 段落上退出引用时，上一行留下的空引用行一并去掉。
    ///
    /// `source` 为真时是源代码中的回车（规则见 `winc_preview::markdown::enter::source`）：不在
    /// 列表项或引用中时返回 `false`，由调用方按普通方式换行。
    fn live_enter(&mut self, shift: bool, source: bool) -> bool {
        use winc_preview::markdown::enter;
        if !source && !shift && (self.live_append_after_rule() || self.live_fence(None)) {
            return true;
        }
        if !source
            && let Some(rule) = self.selected_markdown_rule()
            && let Some(doc) = self.editor.active_mut()
            && let Some(rope) = doc.text().rope()
        {
            // 嵌套节点及段内回车沿用原来的插行规则，但不能用换行替换整条分隔线。
            doc.selection = winc_core::Selection::point(rope.byte_to_char(rule.end));
        }
        if !source && self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if source && !doc.extra_selections().is_empty() {
            return false;
        }
        let chars = rope.len_chars();
        let (from, to) = (
            doc.selection.from().min(chars),
            doc.selection.to().min(chars),
        );
        let (from, to) = (rope.char_to_byte(from), rope.char_to_byte(to));
        let line_of = |at: usize| rope.byte_to_line(at);
        let line_text = |line: usize| {
            let text = rope.line(line).to_string();
            text.trim_end_matches(['\n', '\r']).to_owned()
        };
        let single = !source && from == to && doc.extra_selections().is_empty();
        let start = rope.line_to_byte(line_of(from));
        let prefix_at = |at| self.live_format_edge(at, false).unwrap_or(at);
        if single
            && let Some(prefix) = enter::heading_prefix(&line_text(line_of(from)))
            && (from <= start + prefix || prefix_at(from) == start + prefix)
        {
            // 标题行首的点击可能落在 # 之前、之后或标题首个行内标记之后。整行下移。
            let ending = doc.line_ending.as_str();
            let caret = rope.byte_to_char(from) + ending.chars().count();
            self.apply_live_boundary_edit(start..start, ending.to_owned(), caret);
            return true;
        }
        let opening = single.then(|| self.live_format_edge(from, false)).flatten();
        let closing = single.then(|| self.live_format_edge(from, true)).flatten();
        let moved = closing.is_some_and(|at| at != from);
        let (from, to) = if let Some(opening) = opening.filter(|&at| at != from) {
            (opening, opening)
        } else {
            (closing.unwrap_or(from), closing.unwrap_or(to))
        };
        let before = rope.byte_slice(start..from).to_string();
        let to_line = rope.byte_to_line(to);
        let rest = line_text(to_line);
        let after = &rest[(to - rope.line_to_byte(to_line)).min(rest.len())..];
        let first = line_of(from);
        let prev = (first > 0).then(|| line_text(first - 1));
        let mut edit = if shift {
            // 严格换行模式中，预览的段内换行写成硬换行。
            let hard = !source && self.config.markdown_strict_breaks == Some(true);
            enter::Edit {
                before: 0,
                after: 0,
                text: enter::line_break(&before, hard),
            }
        } else {
            let next = (to_line + 1 < rope.len_lines()).then(|| line_text(to_line + 1));
            let above = lines_above(rope, first);
            let edit = if source {
                enter::source(&before, after, next.as_deref(), above)
            } else {
                Some(enter::enter(&before, after, next.as_deref(), above))
            };
            let Some(edit) = edit else {
                return false;
            };
            edit
        };
        // 文件尾已经结束行内格式，空白新行只需一个换行。列表和引用继续各自的规则。
        let format_at_eof = closing.is_some() && to == rope.len_bytes() && edit.text == "\n\n";
        if format_at_eof {
            edit.text.pop();
        }
        // 退出引用时连同上一行的空引用行一起替换。
        let gap = !shift
            && edit.before == before.len()
            && first > 0
            && enter::quote_gap(&before, after, prev.as_deref());
        let a = if gap {
            rope.line_to_byte(first - 1)
        } else {
            from - edit.before
        };
        let mut b = (to + edit.after).min(rope.len_bytes());
        if edit.after > 0 && rope.get_byte(b - 1) == Some(b'\r') && rope.get_byte(b) == Some(b'\n')
        {
            b += 1;
        }
        // 有序列表中续出一项：其后同一层各项的序号顺延，与新增的一项在同一次修改中完成，
        // 撤销一步即可恢复。
        let item = edit.text.rsplit('\n').next().unwrap_or_default();
        let below = (to_line + 1..rope.len_lines()).map(line_text);
        let changes = if shift || !edit.text.contains('\n') {
            Vec::new()
        } else {
            enter::renumber(item, below)
        };
        let boundary = moved || format_at_eof;
        let mut text = if boundary {
            edit.text.replace('\n', doc.line_ending.as_str())
        } else {
            edit.text.clone()
        };
        let inserted_caret = rope.byte_to_char(a) + text.chars().count();
        let mut end = b;
        for (i, range, replacement) in changes {
            let start = rope.line_to_byte(to_line + 1 + i);
            text.push_str(&rope.byte_slice(end..start + range.start).to_string());
            text.push_str(&replacement);
            end = start + range.end;
        }
        if boundary {
            self.apply_live_boundary_edit(a..end, text, inserted_caret);
            return true;
        }
        let (a, b) = (rope.byte_to_char(a), rope.byte_to_char(end));
        // 光标停在新增的一项之后；换行符在插入时按文档的行尾风格转换，长度随之变化。
        let caret = (text.len() > edit.text.len()).then(|| {
            let ending = doc.line_ending.as_str().chars().count();
            let breaks = edit.text.matches('\n').count();
            a + edit.text.chars().count() + breaks * (ending - 1)
        });
        self.run_in_range(
            winc_core::Selection::new(a, b),
            winc_editor::Command::Insert(text),
            |doc| {
                if let Some(caret) = caret {
                    doc.selection = winc_core::Selection::point(caret);
                }
            },
        );
        self.preview.markdown.goal = None;
        if source {
            self.ensure_caret_visible();
        } else {
            self.start_live_editing();
        }
        true
    }

    /// 在源代码中按回车：Markdown 文件开着写作快捷键、光标不在代码块或公式块中时，列表项和
    /// 引用续写记号（见 [`Self::live_enter`]）；返回是否已处理。
    pub(in crate::app) fn source_markdown_enter(&mut self) -> bool {
        self.source_markdown_keys() && self.live_enter(false, true)
    }

    /// 在源代码中按 Tab 或 ⇧Tab：条件同 [`Self::source_markdown_enter`]，调整列表项的层级。
    pub(in crate::app) fn source_markdown_list_shift(&mut self, outdent: bool) -> bool {
        self.source_markdown_keys() && self.shift_list(outdent, true)
    }

    /// 按 Tab、⇧Tab 调整列表项的层级：缩进为上一项的子项，或退出一层。
    ///
    /// 规则见 `winc_preview::markdown::enter::shift`，光标和选区随该行移动，子项和续行随该项
    /// 移动。不是列表项、有多个光标或选区跨行时返回 `false`，交给编辑区按普通缩进处理。
    fn shift_list(&mut self, outdent: bool, source: bool) -> bool {
        use winc_preview::markdown::enter::{ListShift, margins, shift};

        if !source && self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let chars = rope.len_chars();
        let sel = doc.selection;
        let line = rope.char_to_line(sel.head.min(chars));
        if !doc.extra_selections().is_empty() || rope.char_to_line(sel.anchor.min(chars)) != line {
            return false;
        }
        let line_text = |l: usize| {
            let text = rope.line(l).to_string();
            text.trim_end_matches(['\n', '\r']).to_owned()
        };
        let above: Vec<String> = (line.saturating_sub(200)..line)
            .rev()
            .map(line_text)
            .collect();
        let text = line_text(line);
        let Some(ListShift {
            range,
            text: indent,
            parent,
        }) = shift(&text, above.iter().map(String::as_str), outdent)
        else {
            return false;
        };
        if source && self.preview.markdown.inside_fence(doc, rope, line) {
            return false;
        }
        if text[range.clone()] == indent {
            return true;
        }
        // 子项和续行（缩进多于该项的各行）随该项移动同样的宽度，层级关系不变。
        let (quote, old) = margins(&text);
        let new = indent.len() - indent.trim_start_matches([' ', '\t']).len();
        // 用调整后的子项判断 CommonMark 是否需要父子项间的空行。
        let mut prefix = String::new();
        if let Some(parent) = parent {
            let parent_text = line_text(parent);
            let ordered = parent_text
                .trim_start_matches([' ', '\t'])
                .split_once('.')
                .is_some_and(|(number, _)| {
                    !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
                });
            let child = format!("{}{indent}{}", &text[..range.start], &text[range.end..]);
            if !ordered
                && let Some(gap) = self.live_nested_list_gap(rope, line, line - parent, &child)
            {
                prefix.push_str(gap);
                prefix.push_str(doc.line_ending.as_str());
            }
        }
        let mut changes = vec![winc_core::Change {
            start: rope.line_to_char(line) + range.start,
            removed: text[range].to_owned(),
            inserted: indent,
        }];
        if new != old {
            for l in line + 1..rope.len_lines() {
                let child = std::borrow::Cow::<str>::from(rope.line(l));
                if child.trim().is_empty() {
                    continue;
                }
                let (q, i) = margins(&child);
                if q != quote || i <= old {
                    break;
                }
                changes.push(winc_core::Change {
                    start: rope.line_to_char(l) + q,
                    removed: child[q..q + old.saturating_sub(new)].to_owned(),
                    inserted: " ".repeat(new.saturating_sub(old)),
                });
            }
        }
        if !prefix.is_empty() {
            changes.insert(
                0,
                winc_core::Change {
                    start: rope.line_to_char(line),
                    removed: String::new(),
                    inserted: prefix,
                },
            );
        }
        let mut applied = changes.clone();
        applied.reverse();
        let after = winc_core::edit::shift_selection(sel, &applied);
        changes.sort_by_key(|change| change.start);
        let start = changes[0].start;
        let end = changes
            .iter()
            .map(|change| change.start + change.removed.chars().count())
            .max()
            .unwrap_or(start);
        let mut inserted = String::new();
        let mut at = start;
        for change in changes {
            inserted.push_str(&rope.slice(at..change.start).to_string());
            inserted.push_str(&change.inserted);
            at = change.start + change.removed.chars().count();
        }
        inserted.push_str(&rope.slice(at..end).to_string());
        let bytes = rope.char_to_byte(start)..rope.char_to_byte(end);
        if !self.apply_live_edit(bytes, inserted, after) {
            return false;
        }
        self.preview.markdown.goal = None;
        if !source {
            self.start_live_editing();
        }
        true
    }

    /// 只检查父项所在块到子项行首的原文，空项是否需要补空行仍由 Markdown 解析器判定。
    fn live_nested_list_gap<'a>(
        &self,
        rope: &ropey::Rope,
        line: usize,
        parent: usize,
        child: &'a str,
    ) -> Option<&'a str> {
        let start = rope.line_to_byte(line);
        let parent_bytes = rope.line_to_byte(parent)..rope.line_to_byte(parent + 1);
        let md = &self.preview.markdown;
        let context = md
            .parsed
            .as_ref()
            .and_then(|parsed| {
                let drift = self.markdown_drift();
                let end = if self
                    .editor
                    .active()
                    .is_some_and(|doc| md.checked == Some(doc.revision))
                {
                    parsed.lines.partition_point(|&line| line <= parent)
                } else {
                    parsed.ranges.len()
                };
                parsed.ranges[..end].iter().rev().find_map(|range| {
                    let at = drift.moved_start(range.start);
                    (!range.is_empty()
                        && at < parent_bytes.end
                        && drift.moved(range.end) > parent_bytes.start)
                        .then(|| rope.line_to_byte(rope.byte_to_line(at)))
                })
            })
            .unwrap_or(0);
        winc_preview::markdown::enter::nested_list_gap(
            rope.byte_slice(context..start).to_string(),
            parent_bytes.start - context..parent_bytes.end - context,
            child,
        )
    }

    /// 处理正文中的删除键：移除光标前的一层块标记（列表记号、任务框、引用的 `>`、标题的 `#`）。
    ///
    /// 规则见 `winc_preview::markdown::enter::backspace`。光标位于块的开头时删到上一块的末尾，
    /// 两段正文合并为一段。有选区、有多个光标、位于代码块等块中、或光标前还有文字时返回
    /// `false`，按普通删除处理。
    pub(super) fn live_backspace(&mut self) -> bool {
        self.live_hidden_prefix_backspace()
            || self.live_rule_backspace(true)
            || self.live_image_backspace()
            || self.live_backspace_from(None)
    }

    /// 预览隐藏块标记时按可见边界处理退格。标题紧接正文时移除标题标记和分隔并合并正文，
    /// 标题位于文档开头或非正文块之后时保留标记并把光标移到当前行末。
    fn live_hidden_prefix_backspace(&mut self) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let line = rope.byte_to_line(caret);
        let start = rope.line_to_byte(line);
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches(['\n', '\r']);
        let heading = winc_preview::markdown::enter::heading_prefix(text)
            .filter(|&prefix| prefix <= text.len())
            .filter(|_| self.live_leaf().is_some_and(|leaf| leaf.prose));
        let heading_hidden = heading
            .map(|prefix| {
                rope.byte_to_char(start + prefix.min(text.len())) - rope.line_to_char(line)
            })
            .unwrap_or(0);
        let hidden = self.live_hidden_prefix(line).max(heading_hidden);
        let visible = rope.char_to_byte(rope.line_to_char(line) + hidden);
        if hidden == 0 || (caret != start && caret != visible) {
            return false;
        }
        let Some(above) = (0..line).rev().find(|&l| !line_is_blank(rope, l)) else {
            if heading.is_none() {
                return false;
            }
            let end = line_end(rope, line);
            if let Some(doc) = self.editor.active_mut() {
                doc.collapse_selections();
                doc.selection = winc_core::Selection::point(end);
            }
            self.preview.markdown.goal = None;
            self.start_live_editing();
            self.request_redraw();
            return true;
        };
        if let Some(prefix) = heading
            && self.live_prose_at(rope.char_to_byte(line_end(rope, above))) == Some(true)
        {
            let from = rope.char_to_byte(line_end(rope, above));
            let to = (start + prefix).min(rope.len_bytes());
            if to >= from {
                let after = winc_core::Selection::point(rope.byte_to_char(from));
                if self.apply_live_edit(from..to, String::new(), after) {
                    self.preview.markdown.goal = None;
                    self.preview.markdown.line_end = None;
                    self.start_live_editing();
                }
                return true;
            }
        }
        if heading.is_none()
            && (line == 0
                || !line_is_blank(rope, line - 1)
                || self.live_prose_at(rope.char_to_byte(line_end(rope, above))) != Some(false))
        {
            return false;
        }
        let end = line_end(rope, line);
        if let Some(doc) = self.editor.active_mut() {
            doc.collapse_selections();
            doc.selection = winc_core::Selection::point(end);
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.request_redraw();
        true
    }

    /// 普通及按词退格共用：删除最后的可见文字时同步去掉空格式，避免留下标记残片。
    pub(in crate::app) fn live_format_backspace(&mut self, word: bool) -> bool {
        use winc_preview::markdown::format::{HiddenMarks, is_mark};

        if self.live_rule_backspace(!word) || self.live_image_backspace() {
            return true;
        }
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.extra_selections().is_empty() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let selection = doc.selection;
        let mut to = selection.to().min(rope.len_chars());
        // 长期保存的选区可能落在 CRLF 中间。按可见行末计算，撤销仍记录真实的原光标。
        if selection.is_empty()
            && to > 0
            && to < rope.len_chars()
            && rope.char(to - 1) == '\r'
            && rope.char(to) == '\n'
        {
            to -= 1;
        }
        let from = if selection.is_empty() {
            if word {
                winc_core::movement::prev_word(doc.text(), to)
            } else {
                winc_core::movement::prev_grapheme(doc.text(), to)
            }
        } else {
            selection.from().min(rope.len_chars())
        };
        let (from, to) = (rope.char_to_byte(from), rope.char_to_byte(to));
        let mark = |at| at < rope.len_bytes() && is_mark(rope.byte(at));
        // 按词时格式符也可能在范围内部（下划线与字母同类，星号与标点同类）。
        // 普通正文退格不复制、不解析所在行。
        if !mark(to)
            && !from.checked_sub(1).is_some_and(mark)
            && !to.checked_sub(1).is_some_and(mark)
            && !(word && selection.is_empty() && rope.byte_slice(from..to).bytes().any(is_mark))
        {
            return false;
        }
        if !self.parse_markdown_inline() {
            return false;
        }
        let Some(bounds) = self.live_inline_edit_bounds(to) else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let start = bounds.start;
        let line_start = rope.line_to_byte(rope.byte_to_line(to));
        if !(start..=bounds.end).contains(&to) || (!selection.is_empty() && from < start) {
            return false;
        }
        let original = from..to;
        let text = rope.byte_slice(bounds).to_string();
        let mut to = to - start;
        let marks = HiddenMarks::new(&text);
        let mut skipped = Vec::new();
        if selection.is_empty() {
            loop {
                if word {
                    // 空白和隐藏标记可以交替出现，例如粗体与下一段高亮之间的空格。
                    to = text[..to].trim_end().len();
                }
                let Some(before) = marks.before(to) else {
                    break;
                };
                skipped.push(start + before..start + to);
                to = before;
                if !word {
                    break;
                }
            }
        }
        // 没有越过隐藏标记时沿用原范围，保留通用编辑器删除尾部空白的语义。
        let (from, to) = if skipped.is_empty() {
            (original.start, original.end)
        } else {
            let at = rope.byte_to_char(start + to);
            let from = if word {
                winc_core::movement::prev_word(doc.text(), at)
            } else {
                winc_core::movement::prev_grapheme(doc.text(), at)
            };
            (rope.char_to_byte(from), start + to)
        };
        // 不能跨过单元格的可编辑边界，把前一格、管道或边缘空白吞进本次操作。
        let crosses_cell = from < start
            && (start != line_start || self.live_leaf().is_some_and(|leaf| leaf.table));
        let from = if crosses_cell { start } else { from };
        let mut range = from..to;
        let mut inserted = String::new();
        let mut caret_offset = 0;
        if from >= start {
            let mut local = from - start..to - start;
            if word && selection.is_empty() {
                local.start = marks.word_start(local.clone());
            }
            let (local, closing) = marks.deletion(&text, local);
            range = start + local.start..start + local.end;
            if let Some(closing) = closing {
                // 词间空白移到闭标记外，逐字或按词退格都不能破坏剩余文字的格式。
                let before = text[..local.start].trim_end().len();
                inserted.push_str(&text[local.end..closing]);
                inserted.push_str(&text[before..local.start]);
                range.start = start + before;
                range.end = start + closing;
                caret_offset = inserted.chars().count();
            }
        }
        // 保留越过的非空格式标记；已随空格式并入删除范围的标记不再放回。
        for marks in skipped.iter().rev() {
            let from = marks.start.max(range.end);
            if from < marks.end {
                inserted.push_str(&rope.byte_slice(from..marks.end).to_string());
            }
        }
        if !skipped.is_empty() {
            range.end = range.end.max(original.end);
        }
        let after = winc_core::Selection::point(rope.byte_to_char(range.start) + caret_offset);
        let handled = !skipped.is_empty() || range != original || !inserted.is_empty();
        let unchanged = range.len() == inserted.len()
            && rope.byte_slice(range.clone()).bytes().eq(inserted.bytes());
        // 开标记前退回行首时沿用表格、围栏、段间空行的保护。
        if selection.is_empty()
            && (!skipped.is_empty() || (word && to == line_start))
            && self.live_backspace_from(Some(to))
        {
            return true;
        }
        if !handled {
            return false;
        }
        if unchanged {
            return true;
        }
        if self.apply_live_edit(range, inserted, after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }

    /// 使用真实光标或隐藏标记前的删除边界，仍沿用表格和块边界的保护规则。
    fn live_backspace_from(&mut self, before_marks: Option<usize>) -> bool {
        if self.live_table_backspace(before_marks) {
            return true;
        }
        if let Some(done) = self.live_fenced_backspace() {
            return done;
        }
        if self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.selection.is_empty() {
            return self.live_delete_selection();
        }
        if !doc.extra_selections().is_empty() {
            return false;
        }
        let caret = before_marks
            .unwrap_or_else(|| rope.char_to_byte(doc.selection.head.min(rope.len_chars())));
        let line = rope.byte_to_line(caret);
        let start = rope.line_to_byte(line);
        let before = rope.byte_slice(start..caret).to_string();
        // 空的引用段落：与回车一样退出引用，上一行的空引用行一并去掉。
        let after = line_end_text(rope, line, caret);
        let prev = (line > 0).then(|| rope.line(line - 1).to_string());
        let prev = prev.as_deref().map(|l| l.trim_end_matches(['\n', '\r']));
        if winc_preview::markdown::enter::quote_gap(&before, &after, prev) {
            return self.live_enter(false, false);
        }
        let Some(edit) = winc_preview::markdown::enter::backspace(&before, &after) else {
            // 光标位于块的开头：预览中看不到光标前的缩进和块之间的空行，逐个删除时光标
            // 看起来不动。一次删到上一行的末尾；隔着空行时与上一块合并。
            if !before.trim().is_empty() {
                return false;
            }
            // 显示为空段落的空行里已有空格、制表符：逐个删除（不按编辑区缩进宽度一次删完），
            // 删到行首后再按退格才删除该空段落；大文档后台解析尚未完成时按邻行兜底判断。
            // 列表项去掉记号后留下的缩进不是这种空行，仍按原来的方式合并。
            let blank_paragraph = self.live_blank_line(line)
                || (line_is_blank(rope, line) && (line == 0 || line_is_blank(rope, line - 1)));
            if !before.is_empty() && blank_paragraph {
                let to = rope.byte_to_char(caret);
                self.run_in_range(
                    winc_core::Selection::new(to - 1, to),
                    winc_editor::Command::Insert(String::new()),
                    |_| {},
                );
                self.preview.markdown.goal = None;
                self.start_live_editing();
                return true;
            }
            if line == 0 {
                return false;
            }
            let blank = |l: usize| rope.line(l).chars().all(char::is_whitespace);
            // 上一行是显示为空段落的空行：按普通删除去掉这一行。解析未追上连续退格时，
            // 两个相邻空行同样能确认上一行是可见空段，无需依赖旧的叶子范围。
            if self.live_blank_line(line - 1) || (line > 1 && blank(line - 1) && blank(line - 2)) {
                return false;
            }
            let to = rope.byte_to_char(caret);
            let previous_end = line_end(rope, line - 1);
            let adjacent_block = !line_is_blank(rope, line)
                && self.live_prose_at(rope.char_to_byte(previous_end)) == Some(false);
            let from = if !line_is_blank(rope, line - 1) && !adjacent_block {
                // 同一段的续行：没有缩进时按普通删除合并两行。
                if before.is_empty() {
                    return false;
                }
                previous_end
            } else {
                let Some(above) = (0..line).rev().find(|&l| !line_is_blank(rope, l)) else {
                    return false;
                };
                let from = rope.line_end(above);
                let Some(prose) = self.live_prose_at(rope.char_to_byte(from)) else {
                    return false;
                };
                // 上一块是代码块、表格等时不合并：光标所在行有文字时只移动光标，移到上一块
                // 内容的末尾（闭围栏的上一行、最后一个单元格的文字之后）。
                if !prose && !line_is_blank(rope, line) {
                    let last = rope.line(above).to_string();
                    let last = last.trim_end();
                    let fence = last.trim_start_matches([' ', '\t', '>']);
                    let closed_fence = ["```", "~~~", "$$"].into_iter().any(|mark| {
                        fence.starts_with(mark) && fence.bytes().all(|b| b == mark.as_bytes()[0])
                    });
                    let from = if above > 0 && closed_fence {
                        line_end(rope, above - 1)
                    } else if let Some(cell) = last.strip_suffix('|') {
                        rope.line_to_char(above) + cell.trim_end().chars().count()
                    } else {
                        from
                    };
                    if let Some(doc) = self.editor.active_mut() {
                        doc.selection = winc_core::Selection::point(from);
                    }
                    self.preview.markdown.goal = None;
                    self.start_live_editing();
                    self.request_redraw();
                    return true;
                }
                // 光标在空行上：只去掉一个空行（含 CRLF 完整行尾），光标移到上一块的末尾。上一项
                // 与下一项是同一个列表、中间只有分隔空行和这一行时（回车退出列表后留下的），一并
                // 去掉分隔空行，列表恢复紧凑。
                if line_is_blank(rope, line) {
                    let rejoin = line == above + 2 && line + 1 < rope.len_lines() && {
                        let below = crate::app::preview::line_text(rope, line + 1);
                        markdown::enter::same_list(&below, lines_above(rope, above + 1))
                    };
                    let break_end = rope.line_to_char(if rejoin { line } else { above + 1 });
                    self.run_in_range(
                        winc_core::Selection::new(from, break_end),
                        winc_editor::Command::Insert(String::new()),
                        |doc| doc.selection = winc_core::Selection::point(from),
                    );
                    self.preview.markdown.goal = None;
                    self.start_live_editing();
                    return true;
                }
                from
            };
            let range = rope.char_to_byte(from)..rope.char_to_byte(to);
            if self.apply_live_edit(range, String::new(), winc_core::Selection::point(from)) {
                self.preview.markdown.goal = None;
                self.start_live_editing();
            }
            return true;
        };
        let from = caret - edit.before;
        let revision = doc.revision;
        // 删除空有序项不改变行数，也需把后续序号并入本次撤销；其他退格无需扫描列表。
        let ordered = edit.text.is_empty()
            && after.trim().is_empty()
            && rope.get_byte(from).is_some_and(|b| b.is_ascii_digit());
        let selection =
            winc_core::Selection::point(rope.byte_to_char(from) + edit.text.chars().count());
        if self.apply_live_edit(from..caret + edit.after, edit.text, selection) {
            if ordered {
                self.renumber_markdown_lists(revision);
            }
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }

    /// 从表格后的空行或段首退格时进入末格，避免光标落在尾部 `|` 外而显示整表源码。
    /// 多余空段仍逐行删除；后方有正文时保留必要的分隔空行，不能把正文并入表格。
    fn live_table_backspace(&mut self, before_marks: Option<usize>) -> bool {
        use winc_preview::markdown::cells;
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let caret = before_marks
            .unwrap_or_else(|| rope.char_to_byte(doc.selection.head.min(rope.len_chars())));
        let line = rope.byte_to_line(caret);
        let start = rope.line_to_byte(line);
        if line == 0
            || !rope
                .byte_slice(start..caret)
                .chars()
                .all(char::is_whitespace)
        {
            return false;
        }
        let blank = |l: usize| rope.line(l).chars().all(char::is_whitespace);
        // 最多检查一个隐藏的分隔空行；更远的可见空段交给普通退格逐行处理。
        let above = if !blank(line - 1) {
            line - 1
        } else if line > 1 && !blank(line - 2) {
            line - 2
        } else {
            return false;
        };
        let Some(parsed) = &self.preview.markdown.parsed else {
            return false;
        };
        let drift = self.markdown_drift();
        let last = rope.char_to_byte(line_end(rope, above));
        let i = parsed
            .leaves
            .partition_point(|leaf| drift.moved_start(leaf.range.start) <= last);
        let Some(leaf) = i.checked_sub(1).and_then(|i| parsed.leaves.get(i)) else {
            return false;
        };
        let end = drift.moved(leaf.range.end);
        if !leaf.table || end < last || end > start {
            return false;
        }
        // 后台解析可能尚未追上空行修改；只核对表头与分隔行，不同步解析整篇文档。
        // 生成的表格（如 YAML front matter）没有 GFM 分隔行，仍按原文编辑。
        let first_byte = drift.moved_start(leaf.range.start).min(last);
        let first = rope.byte_to_line(first_byte);
        if first >= above {
            return false;
        }
        let header = rope
            .byte_slice(first_byte..rope.line_to_byte(first + 1))
            .to_string();
        let delimiter = rope.line(first + 1).to_string();
        let delimiter = cells::unquote(&delimiter);
        let columns = cells::cells(header.trim_end_matches(['\r', '\n'])).len();
        if !cells::is_delimiter(delimiter) || columns != cells::cells(delimiter).len() {
            return false;
        }
        // 只在已确认的表格边界逐字删除空白缩进，不能改变空列表项两次退格退出的语义。
        if caret > start && blank(line) {
            self.run(winc_editor::Command::Backspace { word: false });
            self.preview.markdown.goal = None;
            self.start_live_editing();
            return true;
        }
        // 只有表头的表格应回到表头；源文中超出表头列数的单元格不会显示，不能成为落点。
        let row = if above == first + 1 { first } else { above };
        let row_start = if row == first {
            first_byte
        } else {
            rope.line_to_byte(row)
        };
        let text = rope
            .byte_slice(row_start..rope.char_to_byte(line_end(rope, row)))
            .to_string();
        let content = cells::unquote(&text);
        let row_start = row_start + text.len() - content.len();
        let text = content.trim_end_matches(['\r', '\n']);
        let Some(cell) = cells::cells(text).into_iter().take(columns).next_back() else {
            return false;
        };
        let target = rope.byte_to_char(row_start + cell.content.end);
        let after = winc_core::Selection::point(target);
        let remove = if !blank(line) {
            None
        } else if line + 1 == rope.len_lines() {
            // EOF 的空行连同其前面的完整换行删除，CRLF 不能只删掉其中一个字符。
            Some(rope.char_to_byte(line_end(rope, line - 1))..rope.len_bytes())
        } else if line == above + 1 && !blank(line + 1) {
            None
        } else {
            Some(start..rope.line_to_byte(line + 1))
        };
        if let Some(range) = remove {
            // 用真实的空行光标与目标单元格记录历史，撤销/重做不暴露内部删除选区。
            if !self.apply_live_edit(range, String::new(), after) {
                return true;
            }
        } else if let Some(doc) = self.editor.active_mut() {
            doc.collapse_selections();
            doc.goal_cell = None;
            doc.selection = after;
        }
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.ensure_caret_visible();
        self.reset_blink();
        self.request_redraw();
        true
    }

    /// 删除选区时，若选区覆盖了某链接的全部可见文字，则连同隐藏的链接语法一并删除，避免残留
    /// 空壳 `[](url)`。未命中时返回 `false`，交由普通删除处理。
    pub(in crate::app) fn live_delete_selection(&mut self) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let before = doc.selection;
        let from = rope.char_to_byte(before.from().min(rope.len_chars()));
        let to = rope.char_to_byte(before.to().min(rope.len_chars()));
        let start_line = rope.byte_to_line(from);
        let end_line = rope.byte_to_line(to.saturating_sub(1).max(from));
        let base = rope.line_to_byte(start_line);
        let slice_end = if end_line + 1 < rope.len_lines() {
            rope.line_to_byte(end_line + 1)
        } else {
            rope.len_bytes()
        };
        let text = rope.byte_slice(base..slice_end).to_string();
        let selected = from - base..to - base;
        let expanded_links =
            winc_preview::markdown::reveal::expand_deleted_links(&text, selected.clone());
        let expanded = expanded_links.clone().unwrap_or(selected.clone());
        let range = base + expanded.start..base + expanded.end;
        let (range, formats_changed, selected_visible) =
            self.live_delete_inline_formats(rope, range);
        if expanded_links.is_none() && !formats_changed {
            return false;
        }
        if formats_changed && !selected_visible && expanded_links.is_none() {
            let caret = rope.byte_to_char(range.start);
            if let Some(doc) = self.editor.active_mut() {
                doc.collapse_selections();
                doc.selection = winc_core::Selection::point(caret);
            }
            self.request_redraw();
            return true;
        }
        let after = winc_core::Selection::point(rope.byte_to_char(range.start));
        if range.is_empty() {
            if let Some(doc) = self.editor.active_mut() {
                doc.collapse_selections();
                doc.selection = after;
            }
            self.request_redraw();
            return true;
        }
        if !self.apply_live_edit(range, String::new(), after) {
            return false;
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        true
    }

    /// 统一处理预览拖选中的行内格式边界。完整选中可见文字时删除成对标记，
    /// 只碰到隐藏标记时把端点移到标记外。
    fn live_delete_inline_formats(
        &self,
        rope: &ropey::Rope,
        range: std::ops::Range<usize>,
    ) -> (std::ops::Range<usize>, bool, bool) {
        use winc_preview::markdown::format::InlineFormats;

        if range.is_empty() {
            return (range, false, false);
        }
        let start_line = rope.byte_to_line(range.start);
        let end_line = rope.byte_to_line(range.end.saturating_sub(1));
        let mut out = range.clone();
        let mut changed = false;
        let mut selected_visible = false;
        for line in start_line..=end_line {
            let line_start = rope.line_to_byte(line);
            let line_end_byte = rope.char_to_byte(line_end(rope, line));
            let selected_start = range.start.max(line_start);
            let selected_end = range.end.min(line_end_byte);
            if selected_start >= selected_end {
                continue;
            }
            let text = rope.byte_slice(line_start..line_end_byte).to_string();
            let local = selected_start - line_start..selected_end - line_start;
            let adjusted = InlineFormats::new(&text).delete_range(local.clone());
            changed |= adjusted != local;
            selected_visible |= !adjusted.is_empty();
            let start = line_start + adjusted.start;
            let end = line_start + adjusted.end;
            if selected_start == range.start {
                out.start = start;
            }
            if selected_end == range.end {
                out.end = end;
            }
        }
        (out, changed, selected_visible)
    }

    /// 处理正文末尾的向前删除键：光标位于块的最后一行末尾、其后隔着空行时，与下一块合并。
    ///
    /// 预览中不显示块之间的空行，逐个删除换行符时内容不变化。下一块不是正文（代码块、表格等）
    /// 时不合并，光标移到下一块的开头。有选区、有多个光标、光标不在行尾、或解析结果不是当前
    /// 版本时返回 `false`，按普通删除处理。
    pub(super) fn live_delete(&mut self) -> bool {
        if self.live_rule_backspace(false) || self.live_fenced_delete() {
            return true;
        }
        if self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        if self
            .editor
            .active()
            .is_some_and(|d| !d.selection.is_empty())
        {
            return self.live_delete_selection();
        }
        if self.live_leaf().is_none() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.extra_selections().is_empty() {
            return false;
        }
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        let blank = |l| line_is_blank(rope, l);
        if head != rope.line_end(line) || line + 1 >= rope.len_lines() || !blank(line + 1) {
            return false;
        }
        // 光标在空行上，或其后的空行中有显示为空段落的：按普通删除只去掉一个空行。
        if blank(line) || (line + 2 < rope.len_lines() && blank(line + 2)) {
            return false;
        }
        let Some(below) = (line + 1..rope.len_lines()).find(|&l| !blank(l)) else {
            return false;
        };
        let to = rope.line_to_char(below) + self.live_hidden_prefix(below);
        let Some(prose) = self.live_prose_at(rope.char_to_byte(to)) else {
            return false;
        };
        if prose {
            self.run_in_range(
                winc_core::Selection::new(head, to),
                winc_editor::Command::Insert(String::new()),
                |_| {},
            );
        } else if let Some(doc) = self.editor.active_mut() {
            doc.selection = winc_core::Selection::point(to);
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.request_redraw();
        true
    }

    /// 空格落在隐藏闭标记之后。正文行首的块标记简写（如 `[]`、`》`、`1。`）换成块标记。
    ///
    /// 规则见 `winc_preview::markdown::enter::shorthand`。不是简写、有选区、有多个光标、输入法
    /// 正在组字、或光标位于代码块等块中时返回 `false`，按普通输入处理。
    pub(super) fn live_space(&mut self, shift: bool) -> bool {
        let composing = !self.preedit_at(Focus::Editor).is_empty();
        if composing {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        if let Some(end) = self
            .live_format_edge(caret, true)
            .filter(|&end| end > caret)
        {
            self.apply_live_boundary_edit(end..end, " ".to_owned(), rope.byte_to_char(end) + 1);
            return true;
        }
        if shift || self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        let line = rope.byte_to_line(caret);
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches(['\n', '\r']);
        let at = (caret - rope.line_to_byte(line)).min(text.len());
        let Some(edit) = winc_preview::markdown::enter::shorthand(&text[..at], &text[at..]) else {
            return false;
        };
        let (a, b) = (
            rope.byte_to_char(caret - edit.before),
            rope.byte_to_char(caret + edit.after),
        );
        if edit.after == 0 && self.live_complete_list_marker(&edit.text, edit.before) {
            return true;
        }
        if let Some(doc) = self.editor.active_mut() {
            doc.selection = winc_core::Selection::new(a, b);
        }
        self.run(winc_editor::Command::Insert(edit.text));
        self.preview.markdown.goal = None;
        self.start_live_editing();
        true
    }

    /// 处理正文中输入的 `` ` ``、`~`（`mark`）：输入后该行成为未闭合的开围栏时，立即在下一行
    /// 补上闭围栏，光标留在开围栏之后，可以继续输入语言名。
    ///
    /// 未闭合的围栏会使其后的全部内容成为代码，补全之前整篇的外观都会改变。不构成开围栏、
    /// 下方已有闭围栏、有选区、或光标位于代码块等块中时返回 `false`，按普通输入处理。
    pub(super) fn live_fence_char(&mut self, mark: &str) -> bool {
        let composing = !self.preedit_at(Focus::Editor).is_empty();
        if composing || self.live_leaf().is_some_and(|l| !l.prose) {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let caret = rope.char_to_byte(doc.selection.head.min(rope.len_chars()));
        let line = rope.byte_to_line(caret);
        let text = |l| crate::app::preview::line_text(rope, l);
        let current = text(line);
        let at = (caret - rope.line_to_byte(line)).min(current.len());
        let typed = format!("{}{mark}", &current[..at]);
        // 只在恰好输入第三个字符时补全：更长的围栏由回车补全。
        if typed.len() - typed.trim_end_matches(mark).len() != 3 * mark.len() {
            return false;
        }
        let below: Vec<String> = (line + 1..rope.len_lines()).map(text).collect();
        let below = below.iter().map(String::as_str);
        let fence = winc_preview::markdown::enter::fence(&typed, &current[at..], below);
        let Some((_, tail)) = fence else {
            return false;
        };
        self.run(winc_editor::Command::Insert(mark.to_owned()));
        let at = self.editor.active().map(|d| d.selection.head);
        self.run(winc_editor::Command::Insert(tail));
        if let Some(doc) = self.editor.active_mut()
            && let Some(at) = at
        {
            doc.selection = winc_core::Selection::point(at);
        }
        self.preview.markdown.goal = None;
        self.start_live_editing();
        true
    }

    /// 返回光标所在的围栏代码块或 `$$` 公式各行的位置；光标不在这类块中时为 `None`。
    pub(super) fn live_fenced(&self) -> Option<Fenced> {
        let live = self.live_leaf().filter(|l| !l.prose && !l.table)?;
        let rope = self.editor.active()?.text().rope()?;
        let len = rope.len_bytes();
        let first = rope.byte_to_line(live.leaf.start.min(len));
        let depth = (rope.line(first).chars())
            .take_while(|c| matches!(c, ' ' | '\t' | '>'))
            .filter(|&c| c == '>')
            .count();
        // 引用、列表中的代码块各行带有引用标记和缩进，比开围栏多出的 `>` 属于内容。
        let text = |l: usize| {
            let text = rope.line(l).to_string();
            let mut quotes = depth;
            let text = text.trim_start_matches(|c| match c {
                '>' if quotes > 0 => {
                    quotes -= 1;
                    true
                }
                _ => matches!(c, ' ' | '\t'),
            });
            text.trim_end_matches([' ', '\t', '\n', '\r']).to_owned()
        };
        let open = text(first);
        let mark = ["```", "~~~", "$$"]
            .into_iter()
            .find(|m| open.starts_with(m))?;
        // 闭围栏不短于开围栏，较短的一行属于内容。
        let run = open.len() - open.trim_start_matches(&mark[..1]).len();
        let end = live
            .leaf
            .end
            .min(len)
            .saturating_sub(1)
            .max(live.leaf.start);
        let mut last = rope.byte_to_line(end);
        while last > first && text(last).is_empty() {
            last -= 1;
        }
        let close = text(last);
        let closed =
            last > first && close.len() >= run && close.chars().all(|c| mark.starts_with(c));
        let content = first + 1..if closed { last } else { last + 1 };
        Some(Fenced {
            first,
            last,
            closed,
            bare: open.len() == run,
            // 公式的内容可以从 `$$` 所在的一行开始。
            empty: (mark != "$$" || open.len() == run)
                && content.clone().all(|l| text(l).is_empty()),
            content,
        })
    }

    /// 将围栏代码块 `fenced` 的全部各行替换为 `text`，光标放在其开头。
    pub(super) fn replace_fenced(&mut self, fenced: &Fenced, text: String) {
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return;
        };
        let (a, b) = (rope.line_to_char(fenced.first), rope.line_end(fenced.last));
        self.run_in_range(
            winc_core::Selection::new(a, b),
            winc_editor::Command::Paste(text),
            |doc| doc.selection = winc_core::Selection::point(a),
        );
        self.preview.markdown.goal = None;
        self.start_live_editing();
        self.request_redraw();
    }

    /// 处理围栏代码块、公式中的删除键，返回是否已处理；不属于以下情形时为 `None`。
    ///
    /// 逐字删除围栏会使代码块失去一侧的围栏，其后的全部内容成为代码。因此：
    /// - 光标在内容第一行的开头：空的代码块整块删除，有内容时不删除。
    /// - 光标在不带语言名的开围栏上：空的代码块整块删除，有内容时移除两行围栏、保留内容。
    /// - 光标在闭围栏上：空的代码块整块删除，有内容时光标移到内容的末尾。
    pub(super) fn live_fenced_backspace(&mut self) -> Option<bool> {
        let fenced = self.live_fenced()?;
        let doc = self.editor.active()?;
        let rope = doc.text().rope()?;
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return None;
        }
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        let col = head - rope.line_to_char(line);
        let on_close = fenced.closed && line == fenced.last;
        let on_open = line == fenced.first && fenced.bare && col > 0;
        let at_start = line == fenced.first + 1 && col == 0;
        if !on_close && !on_open && !at_start {
            return None;
        }
        if fenced.empty {
            self.replace_fenced(&fenced, String::new());
        } else if on_close {
            let end = rope.line_end(fenced.last - 1);
            if let Some(doc) = self.editor.active_mut() {
                doc.selection = winc_core::Selection::point(end);
            }
            self.request_redraw();
        } else if on_open {
            let lines: Vec<String> = fenced
                .content
                .clone()
                .map(|l| {
                    let text = rope.line(l).to_string();
                    text.trim_end_matches(['\n', '\r']).to_owned()
                })
                .collect();
            self.replace_fenced(&fenced, lines.join("\n"));
        }
        Some(true)
    }

    /// 处理围栏代码块、公式中的向前删除键，返回是否已处理。
    ///
    /// 光标在开围栏的末尾、或内容最后一行的末尾时不删除：删除其后的换行符会使内容与围栏
    /// 连成一行，代码块失去一侧的围栏。
    pub(super) fn live_fenced_delete(&mut self) -> bool {
        let Some(fenced) = self.live_fenced() else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        if !doc.selection.is_empty() || !doc.extra_selections().is_empty() {
            return false;
        }
        let head = doc.selection.head.min(rope.len_chars());
        let line = rope.char_to_line(head);
        let before_close = fenced.closed && line + 1 == fenced.last;
        head == rope.line_end(line) && (line == fenced.first || before_close)
    }

    /// 在光标所在的围栏代码块、公式之后另起一段，光标移到新的一段；光标不在已闭合的这类
    /// 块中时返回 `false`。
    pub(super) fn live_leave_fenced(&mut self) -> bool {
        let Some(fenced) = self.live_fenced().filter(|f| f.closed) else {
            return false;
        };
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        let end = rope.line_end(fenced.last);
        if let Some(doc) = self.editor.active_mut() {
            doc.collapse_selections();
            doc.selection = winc_core::Selection::point(end);
        }
        self.run(winc_editor::Command::Insert("\n\n".to_owned()));
        self.preview.markdown.goal = None;
        self.start_live_editing();
        true
    }

    /// 文档的最后一行属于代码块、表格、分隔线等不是正文的块时，在文末另起一段并把光标移到
    /// 该段，返回是否已处理。
    ///
    /// 文档以换行符结束时光标可以直接移到末尾的空行，不需要处理。
    pub(super) fn live_append_paragraph(&mut self) -> bool {
        let Some(rope) = self.editor.active().and_then(|d| d.text().rope()) else {
            return false;
        };
        let chars = rope.len_chars();
        if chars == 0 || rope.char(chars - 1) == '\n' {
            return false;
        }
        if self.live_prose_at(rope.len_bytes()) != Some(false) {
            return false;
        }
        if let Some(doc) = self.editor.active_mut() {
            doc.collapse_selections();
            doc.selection = winc_core::Selection::point(chars);
        }
        self.live_insert_paragraph_break();
        true
    }

    /// 在光标处插入一个空行另起一段，并复位预览的光标状态。
    pub(super) fn live_insert_paragraph_break(&mut self) {
        self.run(winc_editor::Command::Insert("\n\n".to_owned()));
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
    }

    /// 对选区切换行内格式的标记 `mark`（`**`、`*`、`` ` ``、`~~`、`==`），规则见
    /// `winc_preview::markdown::format::toggle`。
    ///
    /// 只处理一行之内的单个选区；选区跨行、有多个光标、或光标位于代码块、公式等按原文显示的
    /// 块中时不修改。只有光标时，取消格式可覆盖同一段落内跨行的完整格式片段。
    pub(in crate::app) fn live_format(&mut self, mark: &str) {
        if self.editor.active().is_some_and(|doc| doc.has_cursors()) {
            return;
        }
        self.parse_markdown_inline();
        if let Some(gaps) = self.live_blank_gaps() {
            self.with_live_gaps(gaps, |app| {
                app.parse_markdown_inline();
                app.live_format_inline(mark);
            });
        } else {
            self.live_format_inline(mark);
        }
    }

    /// 分隔空行已就绪后切换格式，不再次补行，保持一个撤销单元。
    fn live_format_inline(&mut self, mark: &str) {
        let live = self.markdown_live();
        if live && self.live_leaf().is_some_and(|l| !l.prose && !l.table) {
            return;
        }
        if live && self.live_unwrap_format(mark) {
            return;
        }
        let Some(selection) = self.markdown_format_selection() else {
            return;
        };
        let Some(doc) = self.editor.active() else {
            return;
        };
        let Some(rope) = doc.text().rope() else {
            return;
        };
        if !doc.extra_selections().is_empty() {
            return;
        }
        let chars = rope.len_chars();
        let original = doc.selection;
        let (from, to) = (selection.from().min(chars), selection.to().min(chars));
        let line = rope.char_to_line(from);
        if rope.char_to_line(to) != line {
            self.live_format_paragraphs(
                from,
                to,
                line,
                rope.char_to_line(to),
                original.anchor > original.head,
                mark,
            );
            return;
        }
        let start = rope.line_to_byte(line);
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches(['\n', '\r']);
        let local = |c: usize| (rope.char_to_byte(c) - start).min(text.len());
        let t = winc_preview::markdown::format::toggle(text, local(from)..local(to), mark);
        // 修改只涉及这一行：行首之前的字符数不变，行内的位置按修改之后的文字换算。
        let first = rope.line_to_char(line);
        let chars_to = |text: &str, byte: usize| first + text[..byte].chars().count();
        let edited = format!(
            "{}{}{}",
            &text[..t.range.start],
            t.text,
            &text[t.range.end..]
        );
        let (from_after, to_after) = (
            chars_to(&edited, t.select.start),
            chars_to(&edited, t.select.end),
        );
        // 自动命中整个词不等于用户选中了它：按词内字符位置保留输入光标。
        // 同样适用于取消标记，避免每次切换格式都跳到词首、词尾或产生新选区。
        let select = if live && original.is_empty() && from < to {
            let offset = original.head.min(to).saturating_sub(from);
            winc_core::Selection::point(from_after + offset.min(to_after - from_after))
        } else {
            winc_core::Selection::new(from_after, to_after)
        };
        let changed = !t.range.is_empty() || !t.text.is_empty();
        if live && changed {
            // 直接记录真实用户选区和最终光标，撤销/重做不暴露用于替换原文的临时选区。
            if !self.apply_live_edit(start + t.range.start..start + t.range.end, t.text, select) {
                return;
            }
        } else {
            if changed {
                // 源码模式沿用编辑器的粘贴命令，保留 Vim 插入模式的输入记录与撤销分组。
                if let Some(doc) = self.editor.active_mut() {
                    doc.selection = winc_core::Selection::new(
                        chars_to(text, t.range.start),
                        chars_to(text, t.range.end),
                    );
                }
                self.run(winc_editor::Command::Paste(t.text));
            }
            if let Some(doc) = self.editor.active_mut() {
                doc.selection = select;
            }
        }
        self.preview.markdown.goal = None;
        self.preview.markdown.line_end = None;
        self.start_live_editing();
        self.reset_blink();
        self.request_redraw();
    }

    /// 跨多行选区全部位于普通正文段落时，逐行对选中文字切换行内格式 `mark`，保留空行并在
    /// 一次撤销中恢复原文和选区方向；有修改时返回 `true`。
    fn live_format_paragraphs(
        &mut self,
        from: usize,
        to: usize,
        first_line: usize,
        last_line: usize,
        reversed: bool,
        mark: &str,
    ) -> bool {
        let (Some(doc), Some(parsed)) =
            (self.editor.active(), self.preview.markdown.parsed.as_ref())
        else {
            return false;
        };
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let (from_byte, to_byte) = (rope.char_to_byte(from), rope.char_to_byte(to));
        let plain_only = parsed
            .blocks
            .iter()
            .zip(&parsed.ranges)
            .all(|(block, range)| {
                range.end <= from_byte
                    || range.start >= to_byte
                    || matches!(block, winc_preview::markdown::Block::Paragraph(_))
            });
        if !plain_only {
            return false;
        }

        let range_start = rope.line_to_char(first_line);
        let last_line_text = rope.line(last_line).to_string();
        let last_trimmed = last_line_text.trim_end_matches(['\n', '\r']);
        let range_end = rope.line_to_char(last_line) + last_trimmed.chars().count();

        let mut out = String::new();
        let mut cursor = range_start;
        let mut sel_start = None;
        let mut sel_end = None;
        let mut any_changed = false;

        for line in first_line..=last_line {
            let raw = rope.line(line).to_string();
            let text = raw.trim_end_matches(['\n', '\r']);
            let ending = if line < last_line {
                &raw[text.len()..]
            } else {
                ""
            };
            let line_byte = rope.line_to_byte(line);
            let local = |c: usize| (rope.char_to_byte(c) - line_byte).min(text.len());
            let a = if line == first_line { local(from) } else { 0 };
            let b = if line == last_line {
                local(to)
            } else {
                text.len()
            };

            if a < b && !text[a..b].trim().is_empty() {
                let t = winc_preview::markdown::format::toggle(text, a..b, mark);
                let edited = format!(
                    "{}{}{}",
                    &text[..t.range.start],
                    t.text,
                    &text[t.range.end..]
                );
                if edited != text {
                    any_changed = true;
                }
                let s0 = cursor + edited[..t.select.start].chars().count();
                let s1 = cursor + edited[..t.select.end].chars().count();
                sel_start.get_or_insert(s0);
                sel_end = Some(s1);
                out.push_str(&edited);
                cursor += edited.chars().count();
            } else {
                out.push_str(text);
                cursor += text.chars().count();
            }
            out.push_str(ending);
            cursor += ending.chars().count();
        }

        if !any_changed {
            return false;
        }
        let (s0, s1) = (sel_start.unwrap_or(range_start), sel_end.unwrap_or(cursor));
        let target = if reversed {
            winc_core::Selection::new(s1, s0)
        } else {
            winc_core::Selection::new(s0, s1)
        };
        self.run_in_range(
            winc_core::Selection::new(range_start, range_end),
            winc_editor::Command::Paste(out),
            |doc| doc.selection = target,
        );
        true
    }
}

/// 返回第 `line` 行中字节偏移 `at` 之后到行尾的文字（不含换行符）。
fn line_end_text(rope: &ropey::Rope, line: usize, at: usize) -> String {
    let end = rope.line_to_byte(line) + rope.line(line).len_bytes();
    let text = rope.byte_slice(at.min(end)..end).to_string();
    text.trim_end_matches(['\n', '\r']).to_owned()
}

/// 第 `line` 行是否只含空白字符（不分配字符串）。
fn line_is_blank(rope: &ropey::Rope, line: usize) -> bool {
    rope.line(line).chars().all(char::is_whitespace)
}

/// 第 `line` 行是否独立于上一行（位于文首或上一行为空）且紧随其后存在空行。
fn isolated_before_blank(rope: &ropey::Rope, line: usize) -> bool {
    (line == 0 || line_is_blank(rope, line - 1))
        && line + 1 < rope.len_lines()
        && line_is_blank(rope, line + 1)
}

/// 光标所在的空行是否是 ⇧ 回车刚插入的段内换行：最近一次修改在光标前插入了一个换行（以及
/// 引用的 `>`、对齐的缩进），光标停在它之后，上一行有文字。
///
/// 段内换行留下的空行与段落之间的空行在原文中相同，只能按最近一次修改区分；之后有别的修改时
/// 按普通空行处理。在空行上按回车同样只插入一个换行，但那时上一行是空行。
fn soft_break(doc: &winc_editor::Document, rope: &ropey::Rope, head: usize) -> bool {
    let Some(last) = doc.history.last() else {
        return false;
    };
    let [change] = last.changes.as_slice() else {
        return false;
    };
    let tail = change.inserted.trim_start_matches(['\r', '\n']);
    let breaks = change.inserted.len() - tail.len();
    let line = rope.char_to_line(head);
    line > 0
        && (1..=2).contains(&breaks)
        && !tail.contains(['\r', '\n'])
        && last.after == winc_core::Selection::point(head)
        && change.start + change.inserted.chars().count() == head
        && change.start + breaks == rope.line_to_char(line)
        && !line_is_blank(rope, line - 1)
}
