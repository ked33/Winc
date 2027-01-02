//! 同一文档在其他窗格里的视图状态：光标、选区、滚动位置和自动换行，随文本修改移动。

use super::*;
use crate::editing::cursors::{CursorMemory, Extra};
use crate::editing::folding::{Wrap, WrapKey};
use crate::panes::PaneId;

/// 文档在一个窗格里的视图状态。
#[derive(Debug, Default)]
pub(crate) struct View {
    selection: Selection,
    goal_cell: Option<usize>,
    extra: Extra,
    cursor_memory: CursorMemory,
    grown: Vec<(Selection, Selection)>,
    /// 原文字符位置与显示行内偏移，文本修改时按字符移动。
    scroll: (usize, f64),
    /// 原行映射可复用时直接恢复显示行：（版本、行映射代号、显示行）。
    mapped: Option<(u64, u64, f64)>,
    scroll_x: f32,
    word_wrap_override: Option<bool>,
    wrap: Option<Wrap>,
    wrap_wanted: Option<WrapKey>,
}

impl View {
    /// 复制光标、滚动位置与自动换行覆盖，不带入原窗格的断行表与临时多光标状态。
    fn clone_position(&self) -> Self {
        Self {
            selection: self.selection,
            goal_cell: self.goal_cell,
            scroll: self.scroll,
            mapped: self.mapped,
            scroll_x: self.scroll_x,
            word_wrap_override: self.word_wrap_override,
            ..Self::default()
        }
    }
}

/// 文档在各窗格里的视图状态：文档当前的字段属于 `live`，其余窗格的收在 `views` 里。
#[derive(Debug, Default)]
pub(crate) struct Parked {
    views: Vec<(PaneId, View)>,
    /// 当前字段所属的窗格；刚打开、或所属的窗格不再有这个文档时为 `None`。
    live: Option<PaneId>,
    /// 新窗格尚未断行时保留原文行内位置，避免暂时退回逻辑行后丢失它。
    unwrapped: Cell<Option<(usize, f64, u64)>>,
    /// 最近一次顶部显示行的字符位置：（版本、行映射、显示行、字符位置）。
    /// 固定一个条目，重复绘制不再次测量同一段文字。
    top: Cell<Option<(u64, u64, usize, usize)>>,
}

impl Parked {
    /// 是否没有保存任何窗格的视图状态。
    pub(crate) fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// 整体换入文本时按原来的行列定位各窗格的光标，丢弃依赖原文的选区和断行。
    pub(super) fn replace_text(&mut self, old: &Content, new: &Content) {
        for (_, view) in &mut self.views {
            let (line, col) = old.pos_to_line_col(view.selection.head);
            *view = View {
                selection: Selection::point(new.line_col_to_pos(line, col)),
                scroll: (
                    new.line_col_to_pos(old.pos_to_line_col(view.scroll.0.min(old.end_pos())).0, 0),
                    view.scroll.1,
                ),
                scroll_x: view.scroll_x,
                word_wrap_override: view.word_wrap_override,
                ..View::default()
            };
        }
    }

    /// 文本即将被修改：从 `start` 起的 `removed` 个字符换成 `inserted` 个字符，`lines` 是修改
    /// 开始的行和增加的行数（减少时为负）。
    pub(crate) fn edit(
        &mut self,
        start: usize,
        removed: usize,
        inserted: usize,
        _lines: (usize, isize),
    ) {
        let end = start + removed;
        let moved = |pos: usize| {
            if pos < start {
                pos
            } else if pos < end {
                start
            } else {
                pos - removed + inserted
            }
        };
        for (_, view) in &mut self.views {
            view.selection =
                Selection::new(moved(view.selection.anchor), moved(view.selection.head));
            view.extra = Extra::default();
            view.grown.clear();
            view.scroll.0 = moved(view.scroll.0);
            view.wrap_wanted = None;
        }
    }

    /// 是否有任意停靠窗格正在等待 `key` 对应的后台断行结果。
    pub(crate) fn has_wrap_wanted(&self, key: WrapKey) -> bool {
        self.views.iter().any(|(_, v)| v.wrap_wanted == Some(key))
    }

    /// 返回第一个仍在等待后台断行的停靠窗格的设置。
    pub(crate) fn next_wrap_wanted(&self) -> Option<WrapKey> {
        self.views.iter().find_map(|(_, v)| v.wrap_wanted)
    }

    /// 清除所有停靠窗格中尚未完成的后台断行请求。
    pub(crate) fn clear_wrap_wanted(&mut self) {
        for (_, view) in &mut self.views {
            view.wrap_wanted = None;
        }
    }

    /// 把 `key` 对应的完整断行结果安装到所有匹配该设置的停靠窗格中。
    pub(crate) fn install_parked_wrap(&mut self, key: WrapKey, wrap: Wrap) -> bool {
        let mut applied = false;
        for (_, view) in &mut self.views {
            if view.wrap_wanted == Some(key) {
                view.wrap_wanted = None;
                view.wrap = Some(wrap.clone());
                applied = true;
            }
        }
        applied
    }
}

impl Parked {
    /// 文本修改以后，按改动重新计算各窗格保存的断行（见 `Wrap::edit`）；`layout` 是显示整行的
    /// 行与文档的内联提示。
    pub(crate) fn edit_wraps(
        &mut self,
        text: &impl winc_core::Lines,
        lines: (usize, usize, usize),
        layout: (
            &crate::editing::long_lines::WholeLines,
            Option<&crate::document::lsp::Inlays>,
        ),
    ) {
        for (_, view) in &mut self.views {
            if let Some(wrap) = &mut view.wrap {
                wrap.edit(text, lines, layout);
            }
        }
    }

    /// 文本修改并重新计算断行以后，各窗格保存的断行记为与文档版本 `revision` 一致。
    pub(crate) fn wraps_follow(&mut self, revision: u64) {
        for (_, view) in &mut self.views {
            if let Some(wrap) = &mut view.wrap {
                wrap.revision = revision;
            }
        }
    }
}

impl Document {
    /// 当前窗格里该文档的自动换行覆盖；未指定时沿用窗口和语言的默认值。
    pub fn word_wrap_override(&self) -> Option<bool> {
        self.word_wrap_override
    }

    /// 设置当前窗格里该文档的自动换行覆盖，仅在本次打开期间生效。
    pub fn set_word_wrap_override(&mut self, value: Option<bool>) {
        self.word_wrap_override = value;
    }

    /// 移到其他窗口时清除原窗口的窗格状态、后台断行请求和查找条筛选。
    pub(crate) fn detach_window(&mut self) {
        self.parked = Parked::default();
        self.invalidate_pending_wrap();
        if self.folds.is_filtered() {
            self.filter_lines(None, 0);
        }
    }
    /// 返回视口顶部的（原文字符位置，显示行内的小数偏移）。
    ///
    /// 重新断行后可用 `row_at` 将字符位置换回显示行；不同宽度的窗格仍对齐同一段原文。
    /// 长行沿用有界行内窗口，重复查询同一显示行复用固定大小的缓存。
    pub fn scroll_anchor(&self) -> (usize, f64) {
        let scroll = self.scroll_line.max(0.0);
        if let Some((pos, restored, revision)) = self.parked.unwrapped.get() {
            if !self.is_wrapping() && restored == scroll && revision == self.revision {
                return (pos, scroll.fract());
            }
            self.parked.unwrapped.set(None);
        }
        let row = scroll as usize;
        let generation = self.folds.generation();
        if let Some((revision, mapping, top, pos)) = self.parked.top.get()
            && (revision, mapping, top) == (self.revision, generation, row)
        {
            return (pos, scroll.fract());
        }
        let (line, part) = self.line_and_part(row);
        let pos = if part == 0 {
            self.text.line_start(line)
        } else {
            self.row_bounds(row).0
        };
        self.parked
            .top
            .set(Some((self.revision, generation, row, pos)));
        (pos, scroll.fract())
    }

    /// 让文档显示在窗格 `pane` 里：当前的视图状态属于另一个窗格时先存入那个窗格，再换上
    /// `pane` 保存的；`pane` 没有保存时沿用 `from` 的副本，都没有时停在开头。当前的视图状态
    /// 不属于任何窗格时，`pane` 和 `from` 都没有保存就直接接过来。
    pub(crate) fn show_in(&mut self, pane: PaneId, from: Option<PaneId>) {
        let has = |p: &Parked, id: PaneId| p.views.iter().any(|(v, _)| *v == id);
        match self.parked.live {
            Some(live) if live == pane => return,
            Some(live) => {
                self.park(live);
                self.unpark(pane, from);
            }
            None if has(&self.parked, pane) || from.is_some_and(|f| has(&self.parked, f)) => {
                self.unpark(pane, from);
            }
            None => {}
        }
        self.parked.live = Some(pane);
    }

    /// 滚动位置的显示行是否由文本的行经折叠和断行得到。
    fn scrolls_by_line(&self) -> bool {
        self.diff.is_none() && self.log.is_none() && self.hex.is_none()
    }

    /// 返回屏幕顶部的位置，形式同 `View::top`。
    pub(super) fn top(&self) -> (usize, usize, f64) {
        let scroll = self.scroll_line.max(0.0);
        let row = scroll as usize;
        let (line, part) = if self.scrolls_by_line() {
            self.folds.line_and_part(row)
        } else {
            (row, 0)
        };
        (line, part, scroll.fract())
    }

    /// 把当前的视图状态存入窗格 `pane`，覆盖它原先保存的。
    fn park(&mut self, pane: PaneId) {
        let view = View {
            selection: self.selection,
            goal_cell: self.goal_cell,
            extra: std::mem::take(&mut self.extra),
            cursor_memory: std::mem::take(&mut self.cursor_memory),
            grown: std::mem::take(&mut self.grown),
            scroll: self.scroll_anchor(),
            mapped: Some((self.revision, self.folds.generation(), self.scroll_line)),
            scroll_x: self.scroll_x,
            word_wrap_override: self.word_wrap_override,
            wrap: self.folds.take_wrap(),
            wrap_wanted: self.wrap_wanted.take(),
        };
        self.parked.views.retain(|(id, _)| *id != pane);
        self.parked.views.push((pane, view));
    }

    /// 换上窗格 `pane` 保存的视图状态；它没有保存时沿用 `from` 保存的副本（光标和滚动位置），
    /// 都没有时停在开头。
    fn unpark(&mut self, pane: PaneId, from: Option<PaneId>) {
        let at = self.parked.views.iter().position(|(id, _)| *id == pane);
        let view = match at {
            Some(at) => self.parked.views.remove(at).1,
            None => {
                let copy =
                    from.and_then(|from| self.parked.views.iter().find(|(id, _)| *id == from));
                copy.map_or_else(View::default, |(_, v)| v.clone_position())
            }
        };
        let end = self.text.end_pos();
        self.selection = view.selection.clamped(end);
        self.goal_cell = view.goal_cell;
        self.extra = view.extra;
        self.cursor_memory = view.cursor_memory;
        self.grown = view.grown;
        self.word_wrap_override = view.word_wrap_override;
        self.wrap_wanted = view.wrap_wanted;
        self.scroll_x = view.scroll_x;
        self.folds.put_wrap(view.wrap);
        let (pos, fraction) = view.scroll;
        let pos = pos.min(end);
        let generation = self.folds.generation();
        self.scroll_line = match view.mapped {
            Some((_, _, row)) if self.hex.is_some() => {
                let rows = self.hex.as_ref().map_or(0, |hex| hex.rows());
                row.clamp(0.0, rows.saturating_sub(1) as f64)
            }
            Some((revision, mapping, row))
                if (revision, mapping) == (self.revision, generation) =>
            {
                // 同一份断行结果来回显示时不重新测量顶部文字，也恢复它的字符位置缓存。
                let top =
                    self.is_wrapping()
                        .then_some((revision, mapping, row.max(0.0) as usize, pos));
                self.parked.top.set(top);
                row
            }
            _ => self.row_at(pos) as f64 + fraction,
        };
        self.parked.unwrapped.set((!self.is_wrapping()).then_some((
            pos,
            self.scroll_line,
            self.revision,
        )));
    }

    /// 根据当前折叠、断行和虚拟行的位置恢复顶部的正文行与段内偏移。
    pub(super) fn restore_top(&mut self, (line, part, fraction): (usize, usize, f64)) {
        let last = self.row_count().saturating_sub(1) as f64;
        let row = if self.scrolls_by_line() {
            self.folds.row_of(line) + part.min(self.folds.rows_of(line) - 1)
        } else {
            line
        };
        self.scroll_line = (row as f64 + fraction).clamp(0.0, last);
    }

    /// 复制窗格 `from` 的视图状态给窗格 `pane`，不含自动换行的结果，之后它从这里开始。
    pub(crate) fn copy_view(&mut self, from: PaneId, pane: PaneId) {
        let parked = (self.parked.live != Some(from))
            .then(|| self.parked.views.iter().find(|(id, _)| *id == from))
            .flatten();
        let view = match parked {
            Some((_, v)) => View {
                selection: v.selection,
                goal_cell: v.goal_cell,
                scroll: v.scroll,
                word_wrap_override: v.word_wrap_override,
                mapped: self.hex.as_ref().and(v.mapped),
                scroll_x: v.scroll_x,
                ..View::default()
            },
            None => View {
                selection: self.selection,
                goal_cell: self.goal_cell,
                scroll: self.scroll_anchor(),
                mapped: self
                    .hex
                    .as_ref()
                    .map(|_| (self.revision, self.folds.generation(), self.scroll_line)),
                scroll_x: self.scroll_x,
                word_wrap_override: self.word_wrap_override,
                ..View::default()
            },
        };
        self.parked.views.retain(|(id, _)| *id != pane);
        self.parked.views.push((pane, view));
    }

    /// 丢掉窗格 `pane` 保存的视图状态（窗格关掉了，或文档不再是它的标签）。
    pub(crate) fn forget_view(&mut self, pane: PaneId) {
        self.parked.views.retain(|(id, _)| *id != pane);
        if self.parked.live == Some(pane) {
            self.parked.live = None;
        }
        self.cancel_obsolete_wrap();
    }

    /// 让当前的视图状态属于前台窗格 `pane`（刚打开、刚加进这个窗格的文档）。
    pub(crate) fn claim_view(&mut self, pane: PaneId) {
        self.parked.live = Some(pane);
    }

    /// 接过 `old`（同一个标签换成了新读取的文档）保存的各窗格视图状态。
    pub(crate) fn adopt_parked(&mut self, old: &mut Document) {
        self.set_word_wrap_override(old.word_wrap_override());
        self.parked = std::mem::take(&mut old.parked);
    }
}
