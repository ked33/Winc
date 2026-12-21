//! 命令面板（`⇧⌘P`）。
//!
//! 命令面板与快速打开共用同一张卡片：输入框以 `>` 开头时列出命令，否则列出文件。
//! 命令列表和快捷键都来自键位表。本模块同时提供命令、符号两种列表共用的模糊匹配函数
//! [`needle`] 和 [`rate`]。

use std::sync::Arc;
use winc_i18n::t;

use super::*;
use crate::keymap::{self, Action, KeyCode, Mods, Os};

/// 命令面板结果下标所指的动作，含通过快捷键查询才能找到的动作。
pub const fn palette() -> &'static [Action] {
    keymap::ACTIONS
}

/// 本次查询精确匹配的命令及其绑定文字，供绘制时显示实际命中的键。
pub(in crate::app) struct PaletteShortcut {
    hits: Arc<[usize]>,
    label: String,
}

/// 按 `query` 搜索命令，返回 [`palette()`] 中的下标和精确命中的快捷键。
///
/// 在标题或英文名中连续出现的匹配优于分散出现的匹配，位置越靠前越好。匹配不区分大小写，
/// 忽略空白字符。`query` 为空时按原顺序返回常规命令。
fn search_palette(query: &str) -> (Vec<usize>, Option<PaletteShortcut>) {
    let actions = || {
        palette()
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, a)| a.in_palette())
    };
    if query.trim().is_empty() {
        return (actions().map(|(i, _)| i).collect(), None);
    }

    let keys = keymap::parse_spec(query);
    let shortcut = keys.and_then(|keys| {
        Some(PaletteShortcut {
            hits: keymap::shortcut_matches(keys)?,
            label: keymap::binding_label(keys, Os::CURRENT),
        })
    });
    let mut hits = shortcut
        .as_ref()
        .map_or_else(Vec::new, |found| found.hits.to_vec());
    // 修饰键组合、双段按键、功能键和小键盘按键有明确的快捷键写法。单键查询如 `tab` 也可能是在查名称。
    if keys.is_some_and(|(first, second)| {
        second.is_some()
            || first.mods != Mods::NONE && first.key != KeyCode::Tap
            || matches!(first.key, KeyCode::F(_) | KeyCode::Numpad(_))
    }) {
        return (hits, shortcut);
    }

    let needle = needle(query);
    let mut scored: Vec<(u32, usize)> = actions()
        .filter(|(i, _)| hits.binary_search(i).is_err())
        .filter_map(|(i, action)| {
            let best = [action.title(), action.english()]
                .into_iter()
                .chain(action.aliases().iter().copied())
                .filter_map(|text| rate(&needle, text))
                .min()?;
            Some((best, i))
        })
        .collect();
    scored.sort_unstable();
    hits.extend(scored.into_iter().map(|(_, i)| i));
    (hits, shortcut)
}

/// 将查询串规范化为字符序列：转为小写，并去掉空白字符。
pub(in crate::app) fn needle(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 返回 `needle` 与 `text` 的匹配得分，得分越小匹配度越高；不匹配时返回 `None`。
///
/// 得分规则：连续出现时为首个匹配在 `text`（去空白、转小写后）中的字符偏移；
/// 仅按顺序分散出现时为 1000 加上首个字符的偏移，因此总是排在连续匹配之后。
///
/// # Panics
///
/// `needle` 为空时 panic（`windows(0)` 不合法），调用方需要先排除空查询。
pub(in crate::app) fn rate(needle: &[char], text: &str) -> Option<u32> {
    let hay: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if let Some(at) = hay.windows(needle.len()).position(|w| w == needle) {
        return Some(at as u32);
    }
    // 分散出现：needle 的字符按顺序都能找到，得分加 1000，排在连续匹配之后。
    let mut rest = hay.iter();
    let mut first = None;
    for c in needle {
        let at = rest.position(|h| h == c)?;
        first.get_or_insert(at);
    }
    Some(1000 + first.unwrap_or(0) as u32)
}

fn palette_score(query: &[char], names: &[&str]) -> Option<u32> {
    if query.is_empty() {
        Some(0)
    } else {
        names.iter().filter_map(|text| rate(query, text)).min()
    }
}

/// 返回 `needle` 在 `text` 里命中的字符下标，面板据此把这些字符标出来。
///
/// 下标按 `text` 原文计算，升序排列。规则与 [`rate`] 相同：连续出现时是第一处那一段，否则
/// 是按顺序最先找到的几处；不命中时为空。
pub(in crate::app) fn matched(needle: &[char], text: &str) -> Vec<usize> {
    // 去空白、转小写后的每个字符，连同它在原文里是第几个字符。
    let hay: Vec<(char, usize)> = text
        .chars()
        .enumerate()
        .filter(|(_, c)| !c.is_whitespace())
        .flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i)))
        .collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let same = |w: &[(char, usize)]| w.iter().map(|h| h.0).eq(needle.iter().copied());
    let mut out: Vec<usize> = match hay.windows(needle.len()).position(same) {
        Some(at) => hay[at..at + needle.len()].iter().map(|h| h.1).collect(),
        None => {
            let mut rest = hay.iter();
            let found: Option<Vec<usize>> = needle
                .iter()
                .map(|c| rest.find(|h| h.0 == *c).map(|h| h.1))
                .collect();
            found.unwrap_or_default()
        }
    };
    out.dedup();
    out
}

impl App {
    /// 记下命令的调用上下文；在快速打开的各模式间切换时保留首次打开前的焦点。
    pub(in crate::app) fn remember_picker_focus(&mut self) {
        if self.focus != Focus::Picker {
            self.overlays.picker.origin_focus = Some(self.focus);
        }
    }

    /// 命令面板里查询（去掉开头的 `>`）在命令名 `text` 里命中的字符下标：画的时候标出来。
    pub(crate) fn palette_matched(&self, text: &str) -> Vec<usize> {
        let input = self.overlays.picker.input.text();
        let input = if self.overlays.picker.snippets {
            input
        } else {
            input.trim_start_matches('>')
        };
        matched(&needle(input), text)
    }

    /// 返回结果 `index` 命中的绑定文字；按名称命中的结果没有此项。
    pub(crate) fn palette_shortcut_match(&self, index: usize) -> Option<&str> {
        let shortcut = self.overlays.picker.command_shortcut.as_ref()?;
        shortcut.hits.binary_search(&index).ok()?;
        Some(&shortcut.label)
    }

    /// 打开命令面板（`⇧⌘P`）。
    ///
    /// 命令面板即预填 `>` 的快速打开；删除 `>` 后回到文件列表。
    pub(in crate::app) fn open_palette(&mut self) {
        self.finish_name_input();
        self.remember_picker_focus();
        self.overlays.picker.places = None;
        self.overlays.picker.log_choices = None;
        self.overlays.picker.branch_rows = None;
        self.overlays.picker.location_rows = None;
        self.overlays.picker.folders = false;
        self.overlays.picker.recent_files = false;
        self.overlays.picker.languages = false;
        self.overlays.picker.wsl_distros = false;
        self.overlays.picker.tab_windows = None;
        self.overlays.picker.snippets = false;
        self.overlays.picker.python = None;
        self.overlays.picker.notices = false;
        self.overlays.picker.vim_list = None;
        self.overlays.picker.remote = None;
        self.overlays.picker.open = true;
        self.overlays.picker.doc = self.editor.active().map(|d| d.id);
        self.overlays.picker.input.set_text(">");
        // 光标放在 `>` 之后，输入的字符作为命令查询，而不是替换 `>`。
        self.overlays.picker.input.set_caret(1, false);
        self.overlays.picker.selected = 0;
        self.overlays.picker.scroll = 0.0;
        self.set_focus(Focus::Picker);
        self.picker_refresh();
        self.relayout();
        self.reset_blink();
        self.request_redraw();
    }

    /// 切换命令面板（`⇧⌘P`、F1）：已显示命令列表时关闭，否则打开。
    pub(super) fn toggle_palette(&mut self) {
        if self.overlays.picker.open && self.picker_lists_commands() {
            self.close_picker();
        } else {
            self.open_palette();
        }
    }

    /// 是否正在列出命令：快速打开的输入框以 `>` 开头（见 [`App::picker_in_text_mode`]）。
    pub(crate) fn picker_lists_commands(&self) -> bool {
        self.picker_in_text_mode() && self.overlays.picker.input.text().starts_with('>')
    }

    /// 按当前查询刷新命令列表；空查询列出可用命令和最近使用，主动搜索时附上禁用命令及原因。
    pub(in crate::app) fn palette_refresh(&mut self) {
        let query = self
            .overlays
            .picker
            .input
            .text()
            .trim_start_matches('>')
            .trim();
        let searching = !query.is_empty();
        let (hits, shortcut) = search_palette(query);
        // 查询框持有键盘焦点，命令的可用性仍按打开前的控件与其选中目标判断。
        let focus = self.focus;
        // 这里只借用原焦点查询可用性，不提交焦点转换或收尾输入框。
        self.focus = self.overlays.picker.origin_focus.unwrap_or(Focus::Editor);
        let mut rows: Vec<_> = hits
            .into_iter()
            .map(|i| {
                (
                    i,
                    palette()
                        .get(i)
                        .and_then(|&a| self.action_unavailable_reason(a)),
                )
            })
            .filter(|(_, reason)| searching || reason.is_none())
            .collect();
        self.focus = focus;
        self.overlays.picker.recent = 0;
        if searching {
            // 稳定排序保留各组内的匹配度，绘制只读本次查询缓存的原因。
            rows.sort_by_key(|(_, reason)| reason.is_some());
        } else {
            let recent: Vec<_> = self
                .history
                .commands
                .iter()
                .filter_map(|&action| {
                    rows.iter()
                        .find(|&&(i, _)| palette().get(i) == Some(&action))
                        .copied()
                })
                .collect();
            rows.retain(|row| !recent.contains(row));
            self.overlays.picker.recent = recent.len();
            rows.splice(0..0, recent);
        }
        let (mut hits, mut reasons): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let commands = self.plugin_commands();
        let dialogs = self.plugin_dialogs();
        let groups = self.plugin_input_groups();
        let installed = self.settings.listed.plugins;
        if !commands.is_empty() || !dialogs.is_empty() || !groups.is_empty() || installed != 0 {
            let query = needle(query);
            let context = self.plugin_command_context();
            let mut added: Vec<_> = commands
                .iter()
                .enumerate()
                .filter(|(_, command)| context.available(command))
                .filter_map(|(index, command)| {
                    palette_score(
                        &query,
                        &[
                            command.command.run.name.as_str(),
                            &command.source,
                            &command.id,
                        ],
                    )
                    .map(|score| (score, palette().len() + index))
                })
                .collect();
            let dialogs_base = palette().len() + commands.len();
            for (index, dialog) in dialogs.iter().enumerate() {
                if !crate::app::plugins::matches_platform(dialog.platforms, context.platform()) {
                    continue;
                }
                let title = t!(
                    "settings-plugin-dialog-palette",
                    name = dialog.source.as_ref(),
                    title = dialog.dialog.title.as_str()
                );
                let english = format!("{}: {}", dialog.source, dialog.dialog.title);
                if let Some(score) = palette_score(
                    &query,
                    &[
                        title.as_str(),
                        english.as_str(),
                        dialog.dialog.title.as_str(),
                        dialog.source.as_ref(),
                        dialog.id.as_str(),
                    ],
                ) {
                    added.push((score, dialogs_base + index));
                }
            }
            let base = dialogs_base + dialogs.len();
            for (index, group) in groups.iter().enumerate() {
                let title = t!(
                    "settings-plugin-remembered-palette",
                    name = group.name.as_ref()
                );
                let english = format!("{}: Edit Remembered Values", group.name);
                if let Some(score) = palette_score(
                    &query,
                    &[
                        title.as_str(),
                        english.as_str(),
                        group.name.as_ref(),
                        group.plugin_id.as_str(),
                    ],
                ) {
                    added.push((score, base + index));
                }
            }
            for index in 0..installed {
                if let Some((name, _)) = self.plugin_row(index) {
                    let title = t!("settings-plugin-settings-palette", name = name);
                    if let Some(score) = palette_score(&query, &[&title, name]) {
                        added.push((score, base + groups.len() + index));
                    }
                }
            }
            added.sort_unstable();
            hits.extend(added.into_iter().map(|(_, index)| index));
        }
        reasons.resize(hits.len(), None);
        self.overlays.picker.hits = hits;
        self.overlays.picker.command_reasons = reasons;
        self.overlays.picker.command_shortcut = shortcut;
    }

    /// 返回命令面板中插件条目的标题与副标题。
    pub(crate) fn palette_plugin_row(
        &self,
        index: usize,
    ) -> Option<(std::borrow::Cow<'_, str>, &str)> {
        let offset = index.checked_sub(palette().len())?;
        if let Some(command) = self.plugin_command(offset) {
            return Some((
                std::borrow::Cow::Borrowed(command.command.run.name.as_str()),
                command.source.as_ref(),
            ));
        }
        let offset = offset.checked_sub(self.plugin_commands().len())?;
        let dialogs = self.plugin_dialogs();
        if let Some(dialog) = dialogs.get(offset) {
            let title = t!(
                "settings-plugin-dialog-palette",
                name = dialog.source.as_ref(),
                title = dialog.dialog.title.as_str()
            );
            return Some((std::borrow::Cow::Owned(title), ""));
        }
        let offset = offset.checked_sub(dialogs.len())?;
        let groups = self.plugin_input_groups();
        let title = if let Some(group) = groups.get(offset) {
            t!(
                "settings-plugin-remembered-palette",
                name = group.name.as_ref()
            )
        } else {
            let (name, _) = self.plugin_row(offset - groups.len())?;
            t!("settings-plugin-settings-palette", name = name)
        };
        Some((std::borrow::Cow::Owned(title), ""))
    }

    /// 执行选中的命令：关闭面板，并将该命令记为最近执行（最多保留 5 条）。
    pub(in crate::app) fn palette_accept(&mut self) {
        let Some(&index) = self.overlays.picker.hits.get(self.overlays.picker.selected) else {
            return;
        };
        let Some(&action) = palette().get(index) else {
            let Some(offset) = index.checked_sub(palette().len()) else {
                return;
            };
            if let Some(command) = self.plugin_command(offset) {
                if self.plugin_command_context().available(command) {
                    let force = self.alt_held();
                    self.close_picker();
                    self.run_plugin_command_with(
                        offset,
                        crate::app::plugins::PluginTarget::Active,
                        force,
                    );
                    self.request_redraw();
                }
                return;
            }
            let offset = offset - self.plugin_commands().len();
            let dialogs_len = self.plugin_dialogs().len();
            if offset < dialogs_len {
                self.close_picker();
                self.open_plugin_dialog(offset, crate::app::plugins::PluginTarget::Active);
                self.request_redraw();
                return;
            }
            let offset = offset - dialogs_len;
            let groups = self.plugin_input_groups();
            if let Some(plugin_id) = groups.get(offset).map(|group| group.plugin_id.clone()) {
                self.close_picker();
                self.open_plugin_input_save(&plugin_id);
                self.request_redraw();
            } else {
                let plugin = offset - groups.len();
                if self.plugin_row(plugin).is_some() {
                    self.close_picker();
                    self.open_plugin_settings(plugin);
                }
            }
            return;
        };
        // 后台状态可能已变化，执行前按原上下文重新校验；禁用项留在面板内供用户查看原因。
        let focus = self.focus;
        // 临时查询原上下文，真正执行时由 close_picker 提交焦点转换。
        self.focus = self.overlays.picker.origin_focus.unwrap_or(Focus::Editor);
        let unavailable = self.action_unavailable_reason(action).is_some();
        self.focus = focus;
        if unavailable {
            self.palette_refresh();
            self.overlays.picker.selected = self
                .overlays
                .picker
                .hits
                .iter()
                .position(|&i| palette().get(i) == Some(&action))
                .unwrap_or(0);
            self.relayout();
            self.request_redraw();
            return;
        }
        self.close_picker();
        self.run_palette_action(action);
    }

    /// 返回命令面板第 `hit` 项对应的快捷键设置行（内置命令、插件命令、插件对话框）。
    pub(crate) fn palette_shortcut_row(&self, hit: usize) -> Option<winc_keymap::RowId> {
        if let Some(&action) = palette().get(hit) {
            return Some(winc_keymap::RowId::Action(action));
        }
        let target_id = hit.checked_sub(palette().len()).and_then(|offset| {
            let commands = self.plugin_commands();
            if let Some(command) = commands.get(offset) {
                return Some(command.id.as_str());
            }
            let dialogs = self.plugin_dialogs();
            dialogs
                .get(offset - commands.len())
                .map(|dialog| dialog.id.as_str())
        })?;
        let rows = self.plugin_key_rows();
        let index = rows
            .rows
            .iter()
            .position(|row| row.target.as_deref() == Some(target_id))?;
        Some(winc_keymap::RowId::Plugin(index))
    }

    /// 关闭命令面板，打开「快捷键」设置页并直接开始编辑 `hit` 对应命令的快捷键。
    pub(in crate::app) fn open_palette_shortcut(&mut self, hit: usize) {
        let Some(row) = self.palette_shortcut_row(hit) else {
            return;
        };
        self.close_picker();
        self.open_settings_target(crate::winc::SettingsTarget::Shortcut(row));
    }

    pub(in crate::app) fn run_palette_action(&mut self, action: Action) {
        self.history.commands.retain(|&a| a != action);
        self.history.commands.insert(0, action);
        self.history.commands.truncate(5);
        self.run_action(action);
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests;
