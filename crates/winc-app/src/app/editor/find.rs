//! 文件内查找与替换（查找条），以及跳转到行（顶部输入条）。
//!
//! 查找条的状态由 [`Search`] 保存；本模块负责打开、更新和关闭它，并把当前匹配滚动到可见
//! 区域。跳转条只解析行号和列号。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use winc_config::SearchStyle;
use winc_editor::goto::{self, TargetPos};
use winc_editor::{PreparedReplacement, ReplaceAll, ReplaceConfirmation, literal_query};
use winc_i18n::t;

use super::*;

use crate::app::input::context_menu::{MenuButton, MenuTarget, menu_below};
use crate::app::scroll::set_scroll_line;

mod diagnostics;
/// 单行查找内容的预填字符数上限。
pub(in crate::app) const MAX_SEED_CHARS: usize = 5_000;

/// 状态文件中每条搜索记录的字节上限，超过时不保存，避免截断后查询含义改变。
const MAX_HISTORY_BYTES: usize = 4096;

/// 打开搜索历史菜单的查询框。选取记录时只更新该查询框所属的搜索。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchHistorySource {
    FindBar,
    Panel,
    Dialog,
}

/// 预填内容须能放在一行内，超出上限时不再检查余下的文字。
pub(in crate::app) fn single_line_seed(text: &str) -> bool {
    text.chars().nth(MAX_SEED_CHARS).is_none() && !text.contains(['\n', '\r'])
}

/// 返回用于输入分支名、标签名的输入框。
///
/// 依据 `git check-ref-format` 的规则，名称中不能含空白和 `~ ^ : ? * [ \`，输入框拒绝这些字符。
pub(in crate::app) fn ref_name_field() -> TextField {
    TextField::with_filter(|c| !c.is_whitespace() && !"~^:?*[\\".contains(c))
}

/// 搜索跳转的来源。侧栏跳转遵守 Vim 的光标规则，也随结果行一起失效。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum MatchSource {
    Find,
    Sidebar,
}

/// 一次查找跳转的命中范围和实际选区。Vim 普通模式下选区只含起点处的光标。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct RevealedMatch {
    pub(super) doc: DocumentId,
    revision: u64,
    selection: Selection,
    pub(super) source: MatchSource,
    pub(in crate::app) range: Selection,
}

impl RevealedMatch {
    fn new(doc: &winc_editor::Document, source: MatchSource, range: Selection) -> Self {
        Self {
            doc: doc.id,
            revision: doc.revision,
            selection: doc.selection,
            source,
            range,
        }
    }

    /// 文档内容或选区变化后，不再为旧匹配绘制高亮或调整滚动位置。
    pub(in crate::app) fn current(&self, doc: &winc_editor::Document) -> bool {
        self.doc == doc.id && self.revision == doc.revision && self.selection == doc.selection
    }
}

/// 以文档标识而非标签下标保存查找条。拆分视图绘制时临时切换文档，只移动状态，不复制匹配。
#[derive(Default)]
pub(in crate::app) struct FindSessions {
    owner: Option<DocumentId>,
    replacing: Option<PendingReplace>,
    parked: std::collections::HashMap<DocumentId, (FindBar, Search)>,
}

/// 一个窗口至多准备一次替换。查找条关闭、文档关闭或窗口销毁时停止后台准备。
struct PendingReplace {
    doc: DocumentId,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<PreparedReplacement, &'static str>>,
}

impl Drop for PendingReplace {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl App {
    pub(in crate::app) fn sync_document_find(&mut self) {
        let active = self.editor.active().map(|doc| doc.id);
        let bars = &mut self.bars;
        let sessions = &mut bars.sessions;
        if sessions.owner == active {
            return;
        }
        let previous = std::mem::replace(&mut sessions.owner, active);
        let next = active.and_then(|id| sessions.parked.remove(&id));
        let keep = previous.filter(|_| {
            bars.find.open || !bars.search.query.is_empty() || !bars.search.replacement.is_empty()
        });
        // 未用过查找的文档之间切换（包括绘制后台窗格）无需创建输入框。
        if keep.is_none() && next.is_none() {
            return;
        }
        let fresh = next.is_none();
        let (mut find, search) = next.unwrap_or_default();
        find.input.take_history_from(&mut bars.find.input);
        bars.find.pending_jump = None;
        bars.find.pending_markdown = None;
        bars.find.loading_jump = None;
        bars.find.live_match = None;
        let old_find = std::mem::replace(&mut bars.find, find);
        let old_search = std::mem::replace(&mut bars.search, search);
        if let Some(id) = keep {
            sessions.parked.insert(id, (old_find, old_search));
        }
        if fresh {
            self.restore_find_options();
        }
    }

    pub(in crate::app) fn forget_document_find(&mut self, id: DocumentId) {
        if self.bars.sessions.owner == Some(id) {
            self.sync_document_find();
        }
        self.bars.sessions.parked.remove(&id);
        if self
            .bars
            .sessions
            .replacing
            .as_ref()
            .is_some_and(|p| p.doc == id)
        {
            self.bars.sessions.replacing = None;
        }
    }

    fn restore_find_options(&mut self) {
        self.bars.search.case_sensitive = self.state.search_case_sensitive;
        self.bars.search.whole_word = self.state.search_whole_word;
        self.bars.search.regex = self.state.search_regex;
    }

    /// 打开查找条。
    ///
    /// `replace` 为 `true` 时同时展开替换；此时如果已有查找内容，焦点直接放到替换输入框。
    /// 为 `false` 时已展开的替换保持展开。没有可显示文本的文档时不打开。
    pub(in crate::app) fn open_search(&mut self, replace: bool) {
        self.open_find(replace, true);
    }

    /// 打开查找条：`seed` 为真时预填选中的文字或光标下的词（见 [`Self::search_seed`]），否则
    /// 清空查找内容，打开时不查找。
    pub(in crate::app) fn open_find(&mut self, replace: bool, seed: bool) {
        self.sync_document_find();
        // 差异中查找该侧的文字，不为此打开右侧的文件（见 `update_diff_find`）。只读的差异快照
        // 不能替换，按只查找打开。
        let snapshot = self.diff_active() || self.combined_active();
        // 表格预览中查找单元格的文字；表格只读，不能替换。
        let table = self.table_find_subject();
        let can_replace = self.can_replace();
        let replace = replace && can_replace;
        let preview = self.markdown_focused() || self.document_findable();
        if !snapshot && !preview && !table && !self.editor.active().is_some_and(|d| d.edits_text())
        {
            return;
        }
        if table {
            self.preview.table_layout.filter_popover = None;
        }
        self.finish_name_input();
        let inset_match = self
            .find_top_inset_active()
            .then(|| self.bars.search.current_match())
            .flatten();
        self.bars.find.top_inset = None;
        self.bars.find.anchor = None;
        self.bars.find.loading_jump = None;
        self.sync_search_history_fields();
        if self.bars.find.vim_highlighted {
            self.bars.find.vim_highlighted = false;
            self.restore_find_options();
        }

        let mut range = None;
        if !seed {
            self.bars.find.input.set_text("");
            self.bars.search.query.clear();
        } else if let Some((seed, original)) = self.find_seed() {
            range = original;
            let seed = literal_query(seed, self.bars.search.regex);
            // 被替换的旧查找内容记入历史，按 `↑` 可以恢复。
            self.bars.find.input.remember();
            self.bars.find.input.set_text(&seed);
            self.bars.search.query = seed;
        } else {
            if self.bars.search.query.is_empty()
                && let Some(last) = self.state.search_history.first()
            {
                self.bars.find.input.set_text(last);
                self.bars.search.query.clone_from(last);
            }
            // 全选已有的查找内容，后续键入会直接替换该内容。
            self.bars.find.input.select_all();
        }

        let find = &mut self.bars.find;
        let expanded = find.open && find.replace_open && can_replace;
        find.open = true;
        self.bars.search.set_include_empty_matches(true);
        // 预览只读，不能替换。
        find.replace_open = (replace || expanded) && !preview;
        find.replace_fx = Default::default();
        find.replace_fx.track(find.replace_open, None);
        let focus = if replace && !self.bars.search.query.is_empty() {
            Focus::Replace
        } else {
            Focus::Search
        };
        self.set_focus(focus);
        self.relayout();
        self.search_changed_from(range, true);
        // 展开替换栏时，同一匹配仍在首行。按新的工具栏高度重算正文与预览的留白。
        if let Some((start, end)) = inset_match
            && self.bars.search.current_match() == inset_match
            && !self.markdown_focused()
        {
            self.reveal_match(start, end, MatchSource::Find);
        }
        self.reset_blink();
    }

    /// 返回在文件中查找（侧栏或对话框）时预填的内容：焦点在编辑区或它的查找条上时同
    /// [`Self::search_seed`]；焦点在文件树、终端等别处时为 `None`，编辑区里的光标与这次查找
    /// 无关，查询沿用上一次的。没有打开目录时对话框转到侧栏，按侧栏将使用的正则选项转义。
    pub(in crate::app) fn files_search_seed(&self, style: SearchStyle) -> Option<String> {
        if !matches!(self.focus, Focus::Editor | Focus::Search | Focus::Replace) {
            return None;
        }
        let regex = if style == SearchStyle::Dialog && self.editor.workspace.is_some() {
            self.search_dialog.regex
        } else {
            let g = &self.panels.global;
            g.saved_options.map_or(g.regex, |(_, _, regex)| regex)
        };
        self.search_seed().map(|seed| literal_query(seed, regex))
    }

    /// 返回打开查找时预填的内容：选区的文字，没有选区时取光标所在的词；不适合预填时返回 `None`。
    ///
    /// 只采用不超过 `MAX_SEED_CHARS` 个字符的单行文字。没有选区时，词必须只由字母、数字、
    /// 下划线和附着字符组成。
    pub(in crate::app) fn search_seed(&self) -> Option<String> {
        self.find_seed().map(|(text, _)| text)
    }

    /// 编辑器和差异视图同时返回原文范围，正则转义后的查询长度可能与原文不同。
    fn find_seed(&self) -> Option<(String, Option<(usize, usize)>)> {
        if self.table_find_subject() {
            return self.table_search_seed().map(|text| (text, None));
        }
        if self.markdown_focused() {
            let text = self.markdown_selected_text()?;
            return single_line_seed(&text).then_some((text, None));
        }
        if self.document_findable() {
            let text = self.document_selected(self.keyboard_page()?)?;
            return single_line_seed(&text).then_some((text, None));
        }
        // 差异中取只读一侧的选区，光标在右侧文件中时取该文件的选区。
        let active = self.editor.active()?;
        let doc = match self.active_diff_view() {
            Some(view) => match self.diff_editing_doc(view) {
                Some(source) => source,
                None => {
                    let selected = view.read_selection?;
                    let (a, b) = selected.range;
                    let text = &view.side(selected.side).text;
                    let selection = Selection::new(a, b);
                    let range = seed_range(text, selection);
                    return usable_seed(range, selection, |from, to| {
                        Some(text.slice(from..to).to_string())
                    })
                    .map(|text| (text, Some(range)));
                }
            },
            None => active,
        };
        let selection = doc.selection;
        let range = seed_range(doc.text(), selection);
        usable_seed(range, selection, |from, to| doc.text_range(from, to))
            .map(|text| (text, Some(range)))
    }

    /// 没有选区时可用作查找的词范围（字符偏移），供预览格式命令共用取词规则。
    ///
    /// 只读取命中的词，不读取全文；空白、标点和过长的词与查找预填一样忽略。
    pub(in crate::app) fn search_word_range(&self) -> Option<(usize, usize)> {
        let doc = self.editor.active()?;
        let selection = doc.selection;
        if !selection.is_empty() {
            return None;
        }
        let range = seed_range(doc.text(), selection);
        usable_seed(range, selection, |from, to| doc.text_range(from, to))?;
        Some(range)
    }

    /// 固定或取消光标下的词；查找条、选区和滚动位置保持原样。
    pub(in crate::app) fn toggle_word_highlight(&mut self) -> bool {
        if !self.ime.preedit.is_empty() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let term = if let Some(view) = doc.diff.as_deref() {
            if let Some(read) = view.read_selection {
                let (a, b) = read.range;
                highlight_seed(&view.side(read.side).text, Selection::new(a, b))
            } else {
                self.diff_editing_doc(view)
                    .and_then(|doc| highlight_seed(doc.text(), doc.selection))
            }
        } else if doc.shows_text() {
            highlight_seed(doc.text(), doc.selection)
        } else {
            None
        };
        let Some(term) = term else {
            return false;
        };

        let marks = &mut self.word_highlights;
        if let Some(index) = marks.iter().position(|(_, mark)| *mark == term) {
            marks.remove(index);
        } else {
            let color = (0..WORD_HIGHLIGHT_COUNT)
                .find(|color| marks.iter().all(|(used, _)| used != color))
                .unwrap_or_else(|| marks.remove(0).0);
            marks.push((color, term));
        }
        self.request_redraw();
        true
    }

    /// 正文尚未交付时，不沿用上一标签的命中数和查找按钮状态。
    pub(crate) fn find_pending(&self) -> bool {
        self.editor.active().is_some_and(|doc| doc.is_pending())
    }

    /// 执行编辑区中的「查找下一个」（`F3`、`⌘G`），`backwards` 为 `true` 时反向查找。
    ///
    /// 还没有查找内容时，先用光标所在的词（`search_seed`）作为查找内容。
    pub(in crate::app) fn find_again(&mut self, backwards: bool) {
        if self.bars.search.query.is_empty()
            && let Some(seed) = self.search_seed()
        {
            let seed = literal_query(seed, self.bars.search.regex);
            self.bars.find.input.set_text(&seed);
            self.bars.search.query = seed;
        }

        self.find_next(backwards);
    }

    fn remember_search(&mut self) {
        self.bars.find.replace_input.remember();
        self.remember_query(SearchHistorySource::FindBar);
    }

    /// 打开搜索历史菜单的查询框。
    fn query_field(&mut self, source: SearchHistorySource) -> &mut TextField {
        match source {
            SearchHistorySource::FindBar => &mut self.bars.find.input,
            SearchHistorySource::Panel => &mut self.panels.global.query,
            SearchHistorySource::Dialog => &mut self.search_dialog.query,
        }
    }

    /// 清空历史后未再编辑的查询，关闭输入框时不写回状态文件。
    pub(in crate::app) fn remember_query(&mut self, source: SearchHistorySource) {
        let field = self.query_field(source);
        if field.remember() {
            let query = field.text().to_owned();
            self.record_search_history(query);
        }
    }

    /// 将非空搜索词 `query` 持久化到状态文件，并同步给查找条、全局搜索和搜索对话框的历史。
    fn record_search_history(&mut self, query: String) {
        if query.is_empty() || query.len() > MAX_HISTORY_BYTES {
            return;
        }
        self.update_state(move |state| state.remember_search(&query));
        self.sync_search_history_fields();
    }

    /// 用状态文件中的搜索历史同步各搜索输入框（最旧在前，供上下方向键翻阅）。
    pub(in crate::app) fn sync_search_history_fields(&mut self) {
        let oldest_first: Vec<String> = self.state.search_history.iter().rev().cloned().collect();
        self.bars.find.input.set_history(oldest_first.clone());
        self.panels.global.query.set_history(oldest_first.clone());
        self.search_dialog.query.set_history(oldest_first);
    }

    /// 在查询框下方展开共用的搜索历史菜单。
    pub(in crate::app) fn open_search_history(&mut self, source: SearchHistorySource) {
        let at = match source {
            SearchHistorySource::FindBar => (
                self.layout.search_parts().history.x,
                menu_below(self.layout.search).1,
            ),
            SearchHistorySource::Panel => menu_below(self.panel_parts().query),
            SearchHistorySource::Dialog => menu_below(self.search_dialog_parts().history),
        };
        // 菜单打开期间，另一窗口写回的历史可能改变条目顺序。
        let entries = self.state.search_history.iter().take(20).cloned().collect();
        self.open_button_menu(
            MenuButton::SearchHistory(source),
            MenuTarget::SearchHistory(source, entries),
            at,
        );
    }

    /// 在打开菜单的查询框填入所选记录，沿用该查询框的范围和选项重新搜索。
    pub(in crate::app) fn pick_search_history(&mut self, source: SearchHistorySource, query: &str) {
        let field = self.query_field(source);
        field.set_text(query);
        field.set_caret(field.text().len(), false);
        match source {
            SearchHistorySource::FindBar => {
                query.clone_into(&mut self.bars.search.query);
                self.set_focus(Focus::Search);
                self.search_changed();
            }
            SearchHistorySource::Panel => {
                self.set_focus(Focus::GlobalQuery);
                self.global_changed(true);
            }
            SearchHistorySource::Dialog => {
                self.search_dialog.vim_normal = false;
                self.set_focus(Focus::SearchDialog);
                self.search_dialog_changed(true);
            }
        }
        self.record_search_history(query.to_owned());
        self.request_redraw();
    }

    /// 清空全部搜索历史。
    pub(in crate::app) fn clear_search_history(&mut self) {
        self.update_state(|state| state.search_history.clear());
        self.clear_search_history_fields();
        self.request_redraw();
    }

    /// 本窗口或其他窗口清空历史后，已打开和暂存的查询都不应在关闭时重新写回。
    pub(in crate::app) fn clear_search_history_fields(&mut self) {
        if matches!(
            self.overlays.menu_button,
            Some(MenuButton::SearchHistory(_))
        ) {
            self.dismiss_popup();
        }
        self.bars.find.input.clear_history();
        for (find, _) in self.bars.sessions.parked.values_mut() {
            find.input.clear_history();
        }
        self.panels.global.query.clear_history();
        self.search_dialog.query.clear_history();
    }

    /// 关闭查找条，并把焦点还给编辑区。Vim 等着的查找在下一次同步时放弃（见 `App::vim_sync`）。
    pub(in crate::app) fn close_search(&mut self) {
        self.finish_find_trace("find_closed");
        let active = self.editor.active().map(|doc| doc.id);
        if self
            .bars
            .sessions
            .replacing
            .take_if(|p| Some(p.doc) == active)
            .is_some()
        {
            self.flash(t!("editor-replace-all-cancelled"));
        }
        self.bars.find.vim = None;
        self.remember_search();
        self.stop_line_filter();
        self.bars.find.open = false;
        self.clear_find_position();
        self.bars.find.top_inset = None;
        self.document_find(None);
        let vim_highlights = self.vim_highlights();
        self.bars.search.set_include_empty_matches(!vim_highlights);
        self.bars.find.pending_jump = None;
        self.preview.table_search.clear();
        self.ime.field_preedit.clear();
        self.set_focus(Focus::Editor);
        self.relayout();
        self.clamp_scroll();
        self.request_redraw();
    }

    /// 是否在正文中查找。只有正文可按行筛选并在首行上方留出滚动空间。
    pub(crate) fn find_in_text(&self) -> bool {
        self.active_shows_text()
            && !self.markdown_focused()
            && !self.markdown_live()
            && !self.table_find_active()
            && !self.searches_page()
    }

    /// 切换「只显示匹配的行」。
    ///
    /// 开启后，有匹配的行保留，其余行隐藏，便于查看日志或长文件。隐藏的行与折叠的块使用同一套
    /// 显示行，上下移动、滚动、行号都只经过保留的行。查询或选项改变时筛选结果随之更新；
    /// 关闭查找条或再次切换时恢复显示全部行。
    fn toggle_line_filter(&mut self) {
        if !self.find_in_text() {
            return;
        }
        if self.bars.find.filter_lines {
            self.stop_line_filter();
            return;
        }
        self.bars.find.filter_lines = true;
        self.apply_line_filter();
        self.request_redraw();
    }

    /// 关闭「只显示匹配的行」，恢复显示全部行。
    ///
    /// 光标所在行已经不可见时，滚动到使它位于可见区域顶部起约 1/3 处。
    fn stop_line_filter(&mut self) {
        if !std::mem::take(&mut self.bars.find.filter_lines) {
            return;
        }
        let top = self
            .editor
            .active()
            .map(|doc| doc.text().line_of(doc.selection.head));
        if let Some(doc) = self.editor.active_mut() {
            doc.filter_lines(None, 0);
        }
        self.bars.find.filter_key = None;
        self.caches.sticky_cache.clear();
        // 「未提交的更改」自身的文档不可见。
        if let Some(line) = top.filter(|_| !self.combined_active()) {
            self.scroll_to_line(line, 1.0 / 3.0, true);
        }
        self.request_redraw();
    }

    /// 每帧绘制之前调用：开启「只显示匹配的行」时，按当前搜索结果更新筛选。
    ///
    /// 搜索结果没有变化时不处理。
    pub(in crate::app) fn apply_line_filter(&mut self) {
        if !self.bars.find.filter_lines {
            return;
        }
        let Some(doc) = self.editor.active().filter(|d| d.shows_text()) else {
            return;
        };
        if !self.bars.search.is_for(doc) {
            return;
        }
        // 查询为空（尚未输入）时显示全部行。
        let shown = (!self.bars.search.query.is_empty()).then(|| self.bars.search.lines());
        let key = (
            doc.id,
            doc.revision,
            self.bars.search.lines().len(),
            self.bars.search.searched_lines(),
            shown.is_some(),
        );
        // 搜索结果未变，且文档仍保持上次筛选后的状态（没有被替换或重新读取）时不处理。
        // 状态要与 `is_filtered` 的实际结果比较，不能只判断是否有查询：每一行都匹配时筛选不会
        // 隐藏任何行，若只判断是否有查询，每一帧都会重新筛选并把光标滚回可见范围，导致无法滚动。
        if self
            .bars
            .find
            .filter_key
            .is_some_and(|(k, filtered)| k == key && filtered == doc.folds().is_filtered())
        {
            return;
        }
        let searched = self.bars.search.searched_lines();
        let shown = shown.map(<[usize]>::to_vec);
        let mut filtered = false;
        if let Some(doc) = self.editor.active_mut() {
            doc.filter_lines(shown.as_deref(), searched);
            filtered = doc.folds().is_filtered();
        }
        self.bars.find.filter_key = Some((key, filtered));
        self.caches.sticky_cache.clear();
        self.clamp_scroll();
        self.ensure_caret_visible();
    }

    /// 执行查找条上按钮 `button` 的操作；鼠标点击和对应的快捷键都经过这里。
    pub(in crate::app) fn press_search_button(&mut self, button: SearchButton) {
        match button {
            SearchButton::Expand => {
                if !self.can_replace() {
                    return;
                }
                let clock = self.clock(crate::app::animation::TREE_ANIMATION);
                let find = &mut self.bars.find;
                find.replace_open = !find.replace_open;
                find.replace_fx.track(find.replace_open, clock);
                if !find.replace_open && self.focus == Focus::Replace {
                    self.set_focus(Focus::Search);
                }

                self.relayout();
            }
            SearchButton::History => self.open_search_history(SearchHistorySource::FindBar),
            SearchButton::Case => {
                self.bars.search.case_sensitive = !self.bars.search.case_sensitive
            }
            SearchButton::Word => self.bars.search.whole_word = !self.bars.search.whole_word,
            SearchButton::Regex => self.bars.search.regex = !self.bars.search.regex,
            SearchButton::Prev => self.find_next(true),
            SearchButton::Next => self.find_next(false),
            SearchButton::Filter => self.toggle_line_filter(),
            SearchButton::Dock => {
                self.dock_find_in_current_file();
                return;
            }
            SearchButton::Close => self.close_search(),
            SearchButton::ReplaceOne => self.replace_current(),
            SearchButton::ReplaceAll => self.replace_all(),
        }

        if matches!(
            button,
            SearchButton::Case | SearchButton::Word | SearchButton::Regex
        ) {
            if self.bars.find.vim.is_none() {
                self.bars.find.vim_highlighted = false;
                let (case, word, regex) = (
                    self.bars.search.case_sensitive,
                    self.bars.search.whole_word,
                    self.bars.search.regex,
                );
                self.remember_search_options(case, word, regex);
            }
            // 计数或填充窗口期间选区尚未移动，沿用等待中的跳转起点。
            if self.bars.find.pending_jump.is_some() {
                self.bars.find.filter_key = None;
                self.advance_search();
            } else {
                self.search_changed();
            }
        }

        self.request_redraw();
    }

    /// 替换当前选中的匹配，并选中下一个匹配。
    ///
    /// 选区不是匹配时，只选中下一个匹配，再次执行才替换。
    pub(in crate::app) fn replace_current(&mut self) {
        // 表格只读，不能替换。
        if self.table_find_active() {
            return;
        }
        // 只读的差异快照不能替换。可编辑的差异替换右侧的文件，之后的匹配仍在差异中选中。
        if self.diff_active() || self.combined_active() {
            if self.editable_diff_active() && self.in_diff_replace(App::replace_current).is_some() {
                self.search_changed();
            }
            return;
        }
        if self.markdown_focused() || !self.can_replace() {
            return;
        }
        self.remember_search();

        // 用户滚离当前选区后，第一次「替换」先定位，避免在屏外改写文本。
        if let Some(doc) = self.editor.active()
            && !self.find_start_visible(doc, doc.selection.from())
        {
            self.jump_to_match(doc.selection.from(), false);
            return;
        }
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let empty = doc.selection.is_empty();
        match self.bars.search.replace_current(doc) {
            Ok(true) => {
                let pos = doc.selection.to() + usize::from(empty);
                self.bars.search.update(doc);
                self.jump_to_match(pos, false);
            }
            Ok(false) => self.find_next(false),
            Err(reason) => self.flash(reason),
        }

        self.after_replace();
    }

    /// 替换全部匹配，并在状态栏提示替换的处数。
    pub(in crate::app) fn replace_all(&mut self) {
        self.replace_find_confirmed(None);
    }

    pub(in crate::app) fn replace_find_confirmed(
        &mut self,
        confirmed: Option<&ReplaceConfirmation>,
    ) {
        // 表格只读，不能替换。
        if self.table_find_active() || (confirmed.is_some() && !self.bars.find.open) {
            return;
        }
        if self.bars.sessions.replacing.is_some() {
            self.flash(t!("editor-replace-all-running"));
            return;
        }
        if self.diff_active() || self.combined_active() {
            if self.editable_diff_active() {
                // 差异只在回调期间切到工作区文件，继续在本次调用内完成。
                self.in_diff_replace(|app| app.replace_in_document(false, confirmed));
            }
            return;
        }
        self.replace_in_document(true, confirmed);
    }

    fn replace_in_document(&mut self, background: bool, confirmed: Option<&ReplaceConfirmation>) {
        if self.markdown_focused() || !self.can_replace() {
            return;
        }
        self.remember_search();
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let search = &mut self.bars.search;
        let started = if let Some(prior) = confirmed {
            search.confirm_replace_all(doc, prior)
        } else {
            search.start_replace_all(doc)
        };
        match started {
            Ok(ReplaceAll::Done(n)) => self.finish_find_replace(Ok(n)),
            Err(reason) => self.flash(reason),
            Ok(ReplaceAll::Confirm(prior)) => {
                use crate::app::AlertButton;
                let size = winc_editor::size_text(prior.bytes() as u64);
                let message = t!("editor-replace-all-confirm-size", size = size);
                let buttons = vec![
                    AlertButton::cancel(t!("common-cancel")),
                    AlertButton::new(t!("workspace-replace-all-button")),
                ];
                self.show_alert(
                    &message,
                    t!("editor-replace-all-confirm-required"),
                    buttons,
                    None,
                    move |index, _| {
                        (index == 1).then(|| UserEvent::FindReplaceConfirmed(Arc::clone(&prior)))
                    },
                );
            }
            Ok(ReplaceAll::Background(job)) if !background => {
                let result = job
                    .prepare(&AtomicBool::new(false))
                    .and_then(|ready| ready.apply(search, doc));
                self.finish_find_replace(result);
            }
            Ok(ReplaceAll::Background(job)) => {
                let (send, result) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                self.bars.sessions.replacing = Some(PendingReplace {
                    doc: doc.id,
                    cancel: Arc::clone(&cancel),
                    result,
                });
                self.flash(t!("editor-replace-all-running"));
                self.spawn_then(UserEvent::FindReplaced, move || {
                    let _ = send.send(job.prepare(&cancel));
                });
            }
        }
    }

    /// 旧任务的唤醒可能在新任务开始后才到达，仅取当前接收端已经就绪的结果。
    pub(in crate::app) fn poll_find_replace(&mut self) {
        let Some(pending) = &self.bars.sessions.replacing else {
            return;
        };
        let ready = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(t!("editor-replace-all-incomplete")),
        };
        self.bars.sessions.replacing = None;
        let result = ready.and_then(|prepared| {
            if self.can_replace()
                && !self.markdown_focused()
                && let Some(doc) = self.editor.active_mut()
            {
                return prepared.apply(&self.bars.search, doc);
            }
            Err(t!("editor-replace-all-changed"))
        });
        self.finish_find_replace(result);
    }

    fn finish_find_replace(&mut self, result: Result<usize, &'static str>) {
        match result {
            Ok(0) => self.flash(t!("editor-replace-none")),
            Ok(count) => {
                self.flash(t!("editor-replaced", count = count));
                self.after_replace();
            }
            Err(reason) => self.flash(reason),
        }
    }

    /// 替换后重新布局并修正滚动位置：行数可能改变，行号栏宽度随之变化；光标需保持在可见范围内。
    fn after_replace(&mut self) {
        self.clear_find_position();
        self.relayout();
        self.clamp_scroll();
        self.ensure_caret_visible();
        self.request_redraw();
    }

    /// 处理查找内容的变化：沿用本轮输入的固定起点，优先选中包含起点的结果。
    pub(in crate::app) fn search_changed(&mut self) {
        self.search_changed_from(None, false);
    }

    fn search_changed_from(&mut self, seed: Option<(usize, usize)>, opening: bool) {
        // 不同的查找内容可能匹配相同数量的行，筛选不沿用之前的结果。
        self.finish_find_trace("query_changed");
        self.cancel_live_find_match();
        self.clear_find_top_inset();
        self.bars.find.pending_markdown = None;
        self.bars.find.filter_key = None;
        if self.document_find(None) {
            return;
        }
        if let Some((_, selection)) = self.update_diff_find() {
            let start = seed.map(|(from, _)| from);
            let from = if self.combined_active() {
                start.and_then(|pos| self.combined_find_caret(Some(pos)).map(|(from, _)| from))
            } else {
                start
            };
            self.find_from_anchor(from.unwrap_or(selection.from()));
            self.request_redraw();
            return;
        }
        if self.table_find_subject() {
            self.table_find_step(false);
            return;
        }
        if self.markdown_focused() {
            if self.bars.search.query.is_empty()
                && self
                    .preview
                    .markdown
                    .layout
                    .as_ref()
                    .is_none_or(|laid| laid.incomplete())
            {
                self.clear_find_document();
                self.request_redraw();
                return;
            }
            if self.markdown_find_doc().is_none() {
                self.defer_markdown_find(FindJump::Anchor);
                return;
            }
            if let Some(doc) = &self.preview.markdown.find_doc {
                self.bars.search.update(doc);
            }
            let from = self.preview.markdown.selection.map_or(0, |(a, b)| a.min(b));
            self.find_from_anchor(from);
            self.request_redraw();
            return;
        }
        let Some(doc) = self.editor.active() else {
            self.clear_find_document();
            return;
        };
        if doc.is_pending() {
            if opening {
                // 首段没有全文匹配。预填历史词时只重置旧命中，不能在交接后抢走恢复的视口。
                self.select_find_seed(None);
            } else {
                self.bars.find.loading_jump =
                    (!self.bars.search.query.is_empty()).then_some((doc.id, FindJump::Anchor));
            }
            self.request_redraw();
            return;
        }
        self.bars.search.update(doc);
        let from = doc.selection.from();
        if opening {
            self.sync_find_anchor(from);
            self.select_find_seed(seed);
        } else {
            self.find_from_anchor(from);
        }
        self.request_redraw();
    }

    /// 预填时只选中视口内光标下的原词。历史查询和异步结果都不应把视口拉回光标处。
    fn select_find_seed(&mut self, seed: Option<(usize, usize)>) {
        self.bars.find.pending_jump = None;
        self.bars.search.current = None;
        let Some((from, to)) = seed else { return };
        let Some(doc) = self.editor.active() else {
            return;
        };
        if !self.find_start_visible(doc, from) {
            return;
        }
        if self.bars.search.select_cached_match((from, to)) && doc.selection.is_empty() {
            let range = Selection::new(from, to);
            self.place_selection(range);
            self.bars.find.selected_match = self
                .editor
                .active()
                .map(|doc| RevealedMatch::new(doc, MatchSource::Find, range));
        }
    }

    fn find_start_visible(&self, doc: &winc_editor::Document, pos: usize) -> bool {
        let row = doc.row_at(pos) as f64 - doc.scroll_line;
        (0.0..self.visible_lines() as f64).contains(&row)
    }

    /// 让匹配窗口覆盖上一帧绘制过的文字，等待中的跳转优先。
    pub(in crate::app) fn follow_find_viewport(&mut self) {
        // 每帧取出一次，使范围只来自上一帧的绘制。
        let Some((from, to)) = self.bars.search.take_queried_range() else {
            return;
        };
        if self.bars.find.pending_jump.is_none() {
            self.bars.search.follow_visible_range(from, to);
        }
    }

    /// 当前搜索的坐标系；排版预览使用独立文档，差异快照还包含左右侧或合并版本。
    pub(in crate::app) fn find_context(&self) -> Option<FindContext> {
        let id = self.bars.search.document()?;
        let doc = if self.markdown_focused() {
            self.preview
                .markdown
                .find_doc
                .as_ref()
                .filter(|d| d.id == id)?
        } else {
            self.editor
                .active()
                .filter(|doc| doc.id == id)
                .or_else(|| self.editor.document(id))?
        };
        Some(FindContext {
            document: id,
            revision: doc.revision,
            pane: self.editor.panes.focused,
            snapshot_side: self.bars.search.snapshot_side(doc),
        })
    }

    /// 只在文档、内容或坐标系变化时重取起点，自动选区和手动滚动不改变它。
    fn sync_find_anchor(&mut self, from: usize) -> Option<(FindContext, usize)> {
        let context = self.find_context()?;
        if self.bars.find.anchor.is_none_or(|(key, _)| key != context) {
            self.bars.find.anchor = Some((context, from));
        }
        self.bars.find.anchor
    }

    fn find_from_anchor(&mut self, from: usize) {
        if let Some((_, pos)) = self.sync_find_anchor(from) {
            self.perform_find_jump(pos, FindJump::Anchor);
        }
    }

    /// 推进搜索后重试尚未完成的定位；切换文档或窗格后取消旧请求。
    pub(in crate::app) fn advance_find_jump(&mut self, from: usize) {
        let context = self.sync_find_anchor(from).map(|(context, _)| context);
        if let Some((id, jump)) = self.bars.find.loading_jump.take()
            && context.is_some_and(|c| c.document == id)
        {
            self.perform_find_jump(0, jump);
            return;
        }
        if let Some((pending, pos, kind)) = self.bars.find.pending_jump.take() {
            if Some(pending) == context {
                self.perform_find_jump(pos, kind);
            } else {
                if let Some(trace) = self.bars.find.trace() {
                    trace.event(
                        "scan_cancelled",
                        format_args!("old={pending:?} new={context:?}"),
                    );
                }
                self.clear_find_top_inset();
            }
        }
    }

    /// 结束本轮定位；保留查询和结果，关闭查找后可继续用 F3 导航。
    pub(in crate::app) fn clear_find_position(&mut self) {
        self.bars.find.top_inset = None;
        self.bars.find.anchor = None;
        self.bars.find.loading_jump = None;
        self.bars.find.pending_jump = None;
        self.bars.find.pending_markdown = None;
        self.cancel_live_find_match();
    }

    /// 当前无可搜索文档时停止旧文档的扫描，避免每帧为空任务重绘。
    pub(in crate::app) fn clear_find_document(&mut self) {
        self.clear_find_position();
        self.bars.search.clear_document();
    }

    /// 排版前还没有稳定的预览文档标识；用真实文档记录请求，不能借用源码的字符坐标。
    fn defer_markdown_find(&mut self, jump: FindJump) {
        if let Some(trace) = self.bars.find.trace() {
            let layout = self.preview.markdown.layout.as_ref();
            trace.event(
                "wait_rendered_text",
                format_args!(
                    "kind={jump:?} layout_present={} layout_incomplete={}",
                    layout.is_some(),
                    layout.is_some_and(|layout| layout.incomplete()),
                ),
            );
        }
        self.clear_find_document();
        self.bars.find.pending_markdown = self.editor.active().map(|doc| DeferredMarkdownFind {
            document: doc.id,
            revision: doc.revision,
            pane: self.editor.panes.focused,
            query: self.bars.search.query.clone(),
            jump,
        });
        self.request_redraw();
    }

    /// 补齐预览文字后重放首次定位或显式导航；返回 true 表示仍在等待排版。
    pub(crate) fn resume_markdown_find(&mut self) -> bool {
        let Some(pending) = self.bars.find.pending_markdown.take() else {
            return false;
        };
        if !self.markdown_focused()
            || self.editor.panes.focused != pending.pane
            || self.bars.search.query != pending.query
            || !self
                .editor
                .active()
                .is_some_and(|doc| doc.id == pending.document && doc.revision == pending.revision)
        {
            if let Some(trace) = self.bars.find.trace() {
                trace.event(
                    "rendered_text_wait_cancelled",
                    format_args!("context_changed=true"),
                );
            }
            return false;
        }
        if self.markdown_find_doc().is_none() {
            self.bars.find.pending_markdown = Some(pending);
            return true;
        }
        match pending.jump {
            FindJump::Anchor => self.search_changed(),
            FindJump::Next(backwards) => self.find_next_inner(backwards),
        }
        false
    }

    /// 明确导航仍按方向选取，成功后把新匹配的起点作为后续输入的基准。
    pub(in crate::app) fn jump_to_match(&mut self, pos: usize, backwards: bool) {
        self.perform_find_jump(pos, FindJump::Next(backwards));
    }

    /// 大文件尚未搜索到匹配时保留定位方式，后续时间片不会把初次定位误作下一处。
    fn perform_find_jump(&mut self, pos: usize, kind: FindJump) {
        self.clear_find_top_inset();
        self.bars.find.pending_jump = None;
        self.cancel_live_find_match();
        // 查找跳转接管滚动，旧滚轮动画或触摸惯性不能继续把结果推离视口。
        self.scroll.wheel.glide = None;
        self.scroll.fling = None;

        let Some(context) = self.find_context() else {
            if let Some(trace) = self.bars.find.trace() {
                trace.event("lookup_skipped", format_args!("reason=no_search_context"));
            }
            return;
        };
        let found = match kind {
            FindJump::Anchor => self.bars.search.select_from_anchor(pos),
            FindJump::Next(backwards) => self.bars.search.next_from(pos, backwards),
        };
        if let Some(trace) = self.bars.find.trace() {
            let search = &self.bars.search;
            trace.target = found;
            let event = if found.is_none() && !search.is_complete() {
                "lookup_wait"
            } else {
                "lookup"
            };
            trace.waiting(
                event,
                format_args!(
                    "context={context:?} kind={kind:?} pos={pos} match={found:?} current={:?} total={} cached={} counted={} complete={}",
                    search.current.map(|i| i + 1),
                    search.total_matches(),
                    search.matches().len(),
                    search.is_counted(),
                    search.is_complete(),
                ),
            );
        }
        if let Some((start, end)) = found {
            self.bars.search.take_queried_range();
            if matches!(kind, FindJump::Next(_)) {
                self.bars.find.anchor = Some((context, start));
            }
            if self.markdown_focused() {
                self.select_in_markdown(start, end);
            } else if let Some(side) = context.snapshot_side {
                self.reveal_diff_match(side, start, end);
            } else {
                // 查找条只管理自己选中的匹配。正文中的「查找下一个」和预填的用户选区仍归正文。
                let owns_selection = matches!(self.focus, Focus::Search | Focus::Replace)
                    && self.editor.active().is_some_and(|doc| {
                        (doc.selection.from(), doc.selection.to()) != (start, end)
                    });
                let hit = self.reveal_match(start, end, MatchSource::Find);
                if owns_selection {
                    self.bars.find.selected_match = hit;
                }
            }
        } else if !self.bars.search.is_complete() {
            self.bars.find.pending_jump = Some((context, pos, kind));
        } else if !self.markdown_focused()
            && context.snapshot_side.is_none()
            && self.bars.search.total_matches() == 0
            && let Some(hit) = self.bars.find.selected_match.take()
            && let Some(doc) = self.editor.active()
            && hit.current(doc)
            && doc.extra_selections().is_empty()
        {
            self.select(hit.range.from(), hit.range.from());
        }
    }

    /// 结束旧匹配的顶部空间；只有下一次实际定位能重新启用。
    pub(in crate::app) fn clear_find_top_inset(&mut self) {
        self.place_find_gap(0.0);
        if self.bars.find.top_inset.take().is_some() {
            self.relayout();
        }
    }

    /// 当前首行匹配需要的顶部空间，仅作用于实际定位的文档与窗格。
    pub(crate) fn find_top_inset_active(&self) -> bool {
        if !self.bars.find.open
            || self.bars.search.query.is_empty()
            || self.bars.search.total_matches() == 0
        {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(range) = self.bars.search.current_match() else {
            return false;
        };
        if self.bars.find.top_inset != Some((doc.id, self.editor.panes.focused)) {
            return false;
        }
        if self.markdown_focused() {
            return self.markdown_rendered_find_first_row();
        }
        if !self.bars.search.is_for(doc) || (doc.selection.from(), doc.selection.to()) != range {
            return false;
        }
        if self.markdown_live() {
            self.markdown_find_first_row()
        } else {
            doc.row_at(range.0) == 0 && doc.scroll_line < 1.0
        }
    }

    /// 展开匹配所在的截断行，按来源定位，并保留完整的命中范围。
    pub(in crate::app) fn reveal_match(
        &mut self,
        start: usize,
        end: usize,
        source: MatchSource,
    ) -> Option<RevealedMatch> {
        let doc = self.editor.active()?;
        let (line, col) = doc.text().pos_to_line_col(start);
        let limit = if doc.is_wrapping() {
            doc.wrap_limit_of(line)
        } else {
            doc.line_limit(line)
        };
        // 匹配可能从截断处之前开始，只有末尾超出了显示范围。
        if col >= limit || (end - start > limit - col && doc.text().line_len(line) > limit) {
            self.show_whole_line(line);
        }

        let range = Selection::new(start, end);
        let selection = match source {
            MatchSource::Find => range,
            MatchSource::Sidebar => self.jump_selection(range),
        };
        self.place_selection(selection);
        let doc = self.editor.active_mut()?;
        let before = doc.scroll_line;
        doc.reveal(start);
        doc.reveal(end);
        let hit = RevealedMatch::new(doc, source, range);
        if self.reveal_live_find_match(start, end) {
            return Some(hit);
        }
        let first_row = self
            .editor
            .active()
            .is_some_and(|doc| doc.row_at(start) == 0);
        if self.bars.find.open
            && first_row
            && self.bars.search.current_match() == Some((start, end))
        {
            self.bars.find.top_inset = Some((hit.doc, self.editor.panes.focused));
            self.relayout();
        }
        self.scroll_to_match(range, source == MatchSource::Find);
        self.glide_scroll(before);
        let doc = self.editor.active()?;
        self.caches.wrap_match = doc.wrap_pending().then_some((hit, doc.scroll_line));
        Some(hit)
    }

    /// 跳到侧栏匹配或定义时同步预览。Vim 非插入模式只移动光标，避免进入可视模式。
    fn jump_selection(&mut self, range: Selection) -> Selection {
        self.reveal_in_preview(range.from());
        if self.vim_outside_insert() {
            Selection::point(range.from())
        } else {
            range
        }
    }

    /// 查找下一个匹配（`backwards` 为 `true` 时查找上一个）；查找内容为空时不处理。
    pub(in crate::app) fn find_next(&mut self, backwards: bool) {
        self.trace_find_navigation(backwards);
        self.find_next_inner(backwards);
    }

    fn find_next_inner(&mut self, backwards: bool) {
        self.bars.find.pending_markdown = None;
        self.remember_search();
        if self.document_find(Some(backwards)) {
            return;
        }

        if self.bars.search.query.is_empty() {
            self.clear_find_top_inset();
            self.finish_find_trace("empty_query");
            return;
        }
        if self.table_find_subject() {
            self.table_find_step(backwards);
            return;
        }
        if let Some((_, selection)) = self.update_diff_find() {
            let pos = self.bars.search.navigation_start(selection, backwards);
            self.jump_to_match(pos, backwards);
            return;
        }
        let Some(doc) = self.editor.active() else {
            self.finish_find_trace("no_document");
            return;
        };

        if self.markdown_focused() {
            if self.markdown_find_doc().is_none() {
                self.defer_markdown_find(FindJump::Next(backwards));
                return;
            }
            if let Some(doc) = &self.preview.markdown.find_doc {
                self.bars.search.update(doc);
            }
            let selection = self
                .preview
                .markdown
                .selection
                .map_or_else(Selection::default, |(a, b)| Selection::new(a, b));
            let pos = self.bars.search.navigation_start(selection, backwards);
            self.jump_to_match(pos, backwards);
            return;
        }

        if doc.is_pending() {
            self.bars.find.loading_jump = Some((doc.id, FindJump::Next(backwards)));
            return;
        }
        self.bars.search.update(doc);
        let pos = self.bars.search.navigation_start(doc.selection, backwards);
        self.jump_to_match(pos, backwards);
    }

    /// 打开跳转到行的输入条（`⌃G`）；输入条已打开时将其关闭，使同一快捷键可以切换开关。
    ///
    /// 没有可显示文本的文档时不处理。
    pub(in crate::app) fn open_goto(&mut self) {
        let goto = matches!(
            self.bars.prompt_kind,
            PromptKind::GoTo | PromptKind::GoToOffset
        );
        if self.bars.goto_input.is_some() && goto {
            self.close_prompt();
            self.set_focus(Focus::Editor);
            return;
        }
        if self.hex_active() {
            self.finish_name_input();
            return self.open_goto_offset();
        }
        if self.editor.active.is_none() || !self.active_shows_text() {
            return;
        }
        self.finish_name_input();
        let field = TextField::with_filter(|c| c.is_ascii_digit() || matches!(c, ':' | ',' | '-'));
        self.open_prompt(PromptKind::GoTo, field);
    }

    /// 打开储藏改动的输入条：输入说明（可为空），回车后储藏。
    pub(in crate::app) fn open_stash_prompt(&mut self) {
        self.open_prompt(PromptKind::Stash, TextField::default());
    }

    /// 打开输入条，输入本地分支 `old` 的新名称；输入框预填当前名称并已全选。
    pub(in crate::app) fn open_rename_prompt(&mut self, old: String) {
        let mut field = ref_name_field();
        field.set_text(&old);
        self.open_prompt(PromptKind::RenameBranch { old }, field);
    }

    /// 打开 `kind` 的输入条，输入框为 `field`，焦点移到输入条上；文件树中正在进行的名称输入先结束。
    pub(in crate::app) fn open_prompt(&mut self, kind: PromptKind, field: TextField) {
        self.finish_name_input();
        self.bars.goto_input = Some(field);
        self.bars.prompt_kind = kind;
        self.ime.field_preedit.clear();
        self.set_focus(Focus::Prompt);
        self.relayout();
        self.request_redraw();
    }

    /// 预览跳转：把 `target` 的起点所在的行滚动到可见区域顶部起约 1/3 处，不移动光标；`target`
    /// 为 `None` 时回到预览前的位置。
    ///
    /// 第一次预览时记下当前的滚动位置（[`InputBars::goto_origin`]），由 [`App::end_goto_preview`]
    /// 清除。
    pub(in crate::app) fn preview_goto(&mut self, target: Option<TargetPos>) {
        let Some(doc) = self.editor.active().filter(|doc| !doc.is_pending()) else {
            return;
        };
        let origin = (doc.id, doc.scroll_line, doc.scroll_x);
        let line = target.map(|target| doc.text().line_of(target.resolve(doc.text()).0));
        self.bars.goto_origin.get_or_insert(origin);
        match line {
            Some(line) => self.scroll_to_line(line, 1.0 / 3.0, true),
            None => self.scroll_to_goto_origin(),
        }
        self.request_redraw();
    }

    /// 结束跳转的预览：`keep` 为假时回到预览前的滚动位置。
    pub(in crate::app) fn end_goto_preview(&mut self, keep: bool) {
        if !keep {
            self.scroll_to_goto_origin();
        }
        self.bars.goto_origin = None;
    }

    /// 回到预览前记下的滚动位置。
    fn scroll_to_goto_origin(&mut self) {
        let Some((id, line, x)) = self.bars.goto_origin else {
            return;
        };
        if let Some(doc) = self.editor.document_mut(id) {
            set_scroll_line(doc, line);
            doc.scroll_x = x;
        }
        if self
            .scroll
            .glide
            .as_ref()
            .is_some_and(|glide| glide.doc == id)
        {
            self.scroll.glide = None;
        }
    }

    /// 关闭跳转条以及文件树中的名称输入行；「转到行」没有确认时回到预览前的位置。
    pub(in crate::app) fn close_prompt(&mut self) {
        self.bars.goto_input = None;
        self.panels.name_input = None;
        self.ime.field_preedit.clear();
        self.end_goto_preview(false);
        self.relayout();
        self.request_redraw();
    }

    /// 输入条关闭后焦点所在的位置。
    pub(in crate::app) fn prompt_home(&self) -> Focus {
        match &self.bars.prompt_kind {
            PromptKind::RenameSymbol { .. } => Focus::PageField,
            kind if kind.is_vim() => self.vim_prompt_home(),
            _ => Focus::Editor,
        }
    }

    /// 处理跳转条或文件树名称输入行中的回车。
    pub(in crate::app) fn submit_prompt(&mut self) {
        if self.panels.name_input.is_some() {
            self.submit_name_input();
            return;
        }

        let Some(field) = self.bars.goto_input.take() else {
            return;
        };
        let input = field.text().to_owned();
        self.set_focus(self.prompt_home());
        match std::mem::replace(&mut self.bars.prompt_kind, PromptKind::GoTo) {
            PromptKind::GoTo => self.goto_line(&input),
            PromptKind::GoToOffset => self.go_to_offset(&input),
            PromptKind::Stash => self.git_stash(&input),
            PromptKind::StashFiles { root, paths } => self.git_stash_files(root, &input, paths),
            PromptKind::RenameBranch { old } => self.git_rename_branch(old, &input),
            PromptKind::RenameSymbol { doc, at, old } => {
                self.submit_code_box_rename(doc, at, &old, &input);
            }
            PromptKind::NewChangelist { root, move_paths } => {
                self.create_changelist(root, &input, move_paths, false);
            }
            PromptKind::RenameChangelist { root, id } => {
                self.rename_changelist(root, id, &input);
            }
            PromptKind::VimSearch { .. } | PromptKind::VimCommand | PromptKind::VimFilter(_) => {
                self.vim_prompt_submit(&input);
            }
        }
        self.relayout();
        self.request_redraw();
    }

    /// 跳转到「转到行」中输入的位置（见 [`goto::parse_position`]）；无法解析时回到预览前的位置，
    /// 光标不动。
    pub(in crate::app) fn goto_line(&mut self, input: &str) {
        let target = goto::parse_position(input);
        self.end_goto_preview(target.is_some());
        if let Some(target) = target {
            self.jump_to_target(target);
        }
    }

    /// 选中 `target` 指定的位置或范围，并把起点所在的行滚动到可见区域顶部起约 1/3 处。
    ///
    /// 范围的光标停在起点：范围比窗口高时，显示的是起点而不是终点。
    pub(in crate::app) fn go_to_target(&mut self, target: TargetPos) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let (start, end) = target.resolve(doc.text());
        let line = doc.text().line_of(start);
        self.jumps.navigation.mark_jump();
        self.scroll_to_line(line, 1.0 / 3.0, false);
        self.select(end, start);
        self.reveal_in_preview(start);
    }

    /// 选中第 `line` 行第 `col` 列起的 `len` 个字符（行号、列号都从 0 起），
    /// 并把该行滚动到可见区域顶部起约 1/3 处。
    ///
    /// 先滚动（展开所在的折叠）再选中：选中时只需横向滚动，使选区的末端可见。
    pub(in crate::app) fn go_to(&mut self, line: usize, col: usize, len: usize) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let start = doc.text().line_col_to_pos(line, col);
        // 文件可能在查出位置之后变短。
        let end = (start + len).min(doc.text().end_pos());
        self.jumps.navigation.mark_jump();
        self.scroll_to_line(line, 1.0 / 3.0, false);
        let selection = self.jump_selection(Selection::new(start, end));
        self.select(selection.anchor, selection.head);
    }
}

/// 返回固定高亮的内容，优先取选中的文字，没有选区时取光标所在的词。
///
/// 选中的文字按字面匹配，可以是词的一部分；光标所在的词只匹配完整的词。
fn highlight_seed(text: &impl Lines, selection: Selection) -> Option<WordHighlight> {
    let range = seed_range(text, selection);
    // 固定高亮每帧逐处比较可见文字，保留独立的长度限制。
    let limit = if selection.is_empty() { 1023 } else { 199 };
    if range.1 - range.0 > limit {
        return None;
    }
    let seed = usable_seed(range, selection, |from, to| Some(text.substring(from, to)))?;
    let chars: Vec<char> = seed.chars().collect();
    let whole_word = selection.is_empty();
    (!chars.iter().all(|c| c.is_whitespace())).then_some(WordHighlight { chars, whole_word })
}

/// 返回 `selection` 对应的预填范围（字符偏移）：有选区时为选区，否则为光标所在的词。
fn seed_range(text: &impl Lines, selection: Selection) -> (usize, usize) {
    if selection.is_empty() {
        winc_core::movement::word_at(text, selection.head)
    } else {
        (selection.from(), selection.to())
    }
}

/// 按 [`App::search_seed`] 的规则检查预填范围 `from..to`，可用时返回其文字。
///
/// `read` 读取范围内的文字；`selection` 为空时范围取自光标所在的词。
fn usable_seed(
    (from, to): (usize, usize),
    selection: Selection,
    read: impl FnOnce(usize, usize) -> Option<String>,
) -> Option<String> {
    if from >= to || to - from > MAX_SEED_CHARS {
        return None;
    }
    let text = read(from, to)?;
    let usable = if selection.is_empty() {
        let attached = winc_core::movement::is_attached;
        (text.chars()).all(|c| c.is_alphanumeric() || c == '_' || attached(c))
    } else {
        !text.contains(['\n', '\r'])
    };
    usable.then_some(text)
}
/// 搜索位置所属的文档、内容版本、窗格和快照一侧。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct FindContext {
    pub(in crate::app) document: DocumentId,
    revision: u64,
    pane: winc_editor::panes::PaneId,
    snapshot_side: Option<usize>,
}

/// 自动定位沿用固定起点，显式导航沿指定方向前进。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum FindJump {
    Anchor,
    Next(bool),
}

/// 首次预览排版期间等待的操作；不能用尚不存在的派生查找文档作为坐标系。
struct DeferredMarkdownFind {
    document: DocumentId,
    revision: u64,
    pane: winc_editor::panes::PaneId,
    query: String,
    jump: FindJump,
}

/// 查找条的界面状态：是否打开、输入框、只显示匹配行的筛选，以及等待执行的跳转。
pub struct FindBar {
    /// 用户开启记录后，保存本窗口最近一次尚未完成的定位。
    diagnostics: Option<Box<diagnostics::Diagnostics>>,
    pub(in crate::app) open: bool,
    pub(in crate::app) replace_open: bool,
    /// 本次查找为当前首显示行匹配让出的顶部空间，只作用于记录的文档和窗格。
    pub(in crate::app) top_inset: Option<(DocumentId, winc_editor::panes::PaneId)>,
    pub(in crate::app) replace_fx: crate::app::animation::Presence,
    /// 文件首行上方已滚出的留白（逻辑像素），随查找条保存，不写入文档位置。
    pub(in crate::app) top_gap: f32,
    /// 查找条上是否开启了「只显示匹配的行」。
    pub(crate) filter_lines: bool,
    /// 上次筛选使用的缓存键，以及筛选后是否隐藏了行。
    pub(in crate::app) filter_key: Option<(FilterKey, bool)>,
    /// 本轮输入的固定起点；明确导航、重新打开或坐标系变化时更新。
    anchor: Option<(FindContext, usize)>,
    loading_jump: Option<(DocumentId, FindJump)>,
    /// 大文件尚未搜索完时等待执行的跳转，包含坐标系、起点和定位方式。
    pub(in crate::app) pending_jump: Option<(FindContext, usize, FindJump)>,
    /// 尚未产生完整预览文字时等待的定位；关闭查找、切换文档或改动原文后取消。
    pending_markdown: Option<DeferredMarkdownFind>,
    /// 可编辑预览选中结果后，直到最终落点绘制前保留原文目标。
    pub(in crate::app) live_match: Option<crate::app::preview::markdown::live_find::LiveFind>,
    /// 无窗口的绘制测试使用固定时钟，复现中途和末帧的补排。
    #[cfg(test)]
    pub(in crate::app) live_find_clock: Option<crate::app::Clock>,
    /// 当前文档中由查找选中的匹配及其文档版本。
    pub(in crate::app) selected_match: Option<RevealedMatch>,
    /// 查找条中的查找输入；内容变化后同步到 `search.query`。
    pub(crate) input: TextField,
    /// 查找条中的替换输入；内容变化后同步到 `search.replacement`。
    pub(crate) replace_input: TextField,
    /// 查找、替换输入框的文字折成的行数，查找条两行的高度按它确定（见 `FindBar::row_heights`）。
    pub(crate) field_lines: (usize, usize),
    /// 查找条由 Vim 的 `/`、`?` 打开时的查找方向和打开时的大小写选项：回车时把查找内容交给
    /// Vim 查找，`Esc` 时放弃（见 `App::vim_open_find`）。
    pub(in crate::app) vim: Option<crate::app::vim::VimFind>,
    /// 查找条当前的选项是最近一次 Vim `/`、`?` 搜索写入的，下次打开普通查找条时恢复用户的常态选项。
    pub(in crate::app) vim_highlighted: bool,
}

impl Default for FindBar {
    fn default() -> Self {
        Self {
            diagnostics: None,
            open: false,
            replace_open: false,
            top_inset: None,
            replace_fx: Default::default(),
            top_gap: 0.0,
            filter_lines: false,
            filter_key: None,
            anchor: None,
            loading_jump: None,
            pending_jump: None,
            pending_markdown: None,
            live_match: None,
            #[cfg(test)]
            live_find_clock: None,
            selected_match: None,
            // 查找、替换文字可以含换行符和制表符：粘贴的多行代码保留换行和缩进，跨行查找和替换。
            input: TextField::multiline().keeping_tabs(),
            replace_input: TextField::multiline().keeping_tabs(),
            field_lines: (1, 1),
            vim: None,
            vim_highlighted: false,
        }
    }
}

impl App {
    /// 将保存的选项同步到各个搜索入口，保留 Vim 和侧栏的临时选项。
    pub(in crate::app) fn apply_saved_search_options(&mut self) {
        let (case, word, regex) = (
            self.state.search_case_sensitive,
            self.state.search_whole_word,
            self.state.search_regex,
        );
        if !self.bars.find.vim_highlighted && self.bars.find.vim.is_none() {
            self.restore_find_options();
        }
        if self.panels.global.saved_options.is_none() {
            (
                self.panels.global.case_sensitive,
                self.panels.global.whole_word,
                self.panels.global.regex,
            ) = (case, word, regex);
        }
        (
            self.search_dialog.case_sensitive,
            self.search_dialog.whole_word,
            self.search_dialog.regex,
        ) = (case, word, regex);
    }

    /// 记住用户手动切换的搜索选项，跨重启保留，并同步到其余未处于临时覆盖态的搜索入口。
    pub(in crate::app) fn remember_search_options(&mut self, case: bool, word: bool, regex: bool) {
        self.update_state(move |state| {
            state.search_case_sensitive = case;
            state.search_whole_word = word;
            state.search_regex = regex;
        });
        self.apply_saved_search_options();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared_app() -> App {
        let mut app = App::for_test(
            winc_editor::Editor::default(),
            winc_config::Config::default(),
        );
        app.new_file_with_text("a".repeat(12_000), None);
        app.bars.find.open = true;
        let search = &mut app.bars.search;
        search.query = "a".into();
        search.replacement = "替".into();
        let doc = app.editor.active().unwrap();
        search.update(doc);
        while !search.is_complete() {
            search.update(doc);
        }
        app
    }

    fn pause_replace(app: &mut App) -> (Arc<AtomicBool>, impl FnOnce() -> bool + use<>) {
        let doc = app.editor.active_mut().unwrap();
        let ReplaceAll::Background(job) = app.bars.search.start_replace_all(doc).unwrap() else {
            panic!("应在后台准备替换");
        };
        let (send, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        app.bars.sessions.replacing = Some(PendingReplace {
            doc: doc.id,
            cancel: Arc::clone(&cancel),
            result,
        });
        let ready = job.prepare(&cancel);
        assert!(ready.is_ok());
        (cancel, move || send.send(ready).is_ok())
    }

    #[test]
    fn closing_find_cancels_replace_and_a_late_wakeup_cannot_finish_another_job() {
        let mut app = prepared_app();
        let (first, finish) = pause_replace(&mut app);
        app.close_search();
        assert!(first.load(Ordering::Relaxed));
        assert!(!finish());
        let (second, finish) = pause_replace(&mut app);
        app.poll_find_replace();
        assert!(!second.load(Ordering::Relaxed));
        app.forget_document_find(app.editor.active().unwrap().id);
        assert!(second.load(Ordering::Relaxed));
        assert!(!finish());
        assert_eq!(app.editor.active().unwrap().text_range(0, 1).unwrap(), "a");
    }

    #[test]
    fn replacement_never_lands_in_another_tab() {
        let mut app = prepared_app();
        let (_, finish) = pause_replace(&mut app);
        app.replace_all();
        app.new_file_with_text("keep".into(), None);
        assert!(finish());
        app.poll_find_replace();
        assert!(app.bars.sessions.replacing.is_none());
        assert_eq!(
            app.editor
                .active()
                .unwrap()
                .text_range(0, usize::MAX)
                .unwrap(),
            "keep"
        );
    }
}
