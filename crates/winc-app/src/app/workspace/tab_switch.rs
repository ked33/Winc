//! 按最近使用的顺序切换标签页（`⌃Tab`）：按住修饰键期间显示列表，松开时切到选中的标签页。
//!
//! 列表只含前台窗格的标签页，按标签栏顺序排列。从命令面板打开时没有按住的
//! 修饰键，按回车切换。

use cpui_render::Rect;
use winit::event::MouseButton;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::*;
use crate::keymap::{Action, Context, Lookup};
use crate::theme::PICKER_WIDTH;

/// 记录的最近使用的标签页数（个）；更早的不再参与排序，按标签栏的顺序排在后面。
///
/// 取自调参：远多于一屏能列出的行数，同时打开的标签页一般不超过这个数。
const RECENT_TABS: usize = 100;

/// 标签页切换的状态。
#[derive(Default)]
pub(crate) struct TabSwitch {
    /// 各文档最近一次成为当前标签页的先后，最近的在前。
    recent: Vec<DocumentId>,
    /// 打开中的列表；未打开时为 `None`。
    pub(crate) list: Option<SwitchList>,
}

/// 打开中的标签页列表。
pub(crate) struct SwitchList {
    /// 打开时的顶部；连续关闭标签导致标签栏收起时，列表仍留在鼠标下面。
    top: f32,
    /// 列出的文档，按标签栏顺序排列。
    pub(crate) rows: Vec<DocumentId>,
    /// 快捷键按最近使用顺序切换，独立于列表的显示顺序。
    cycle: Vec<DocumentId>,
    /// 选中项在 `rows` 中的序号。
    pub(crate) selected: usize,
    /// 打开时按住的修饰键（不含 `Shift`）：全部松开时切换；没有时按回车切换。
    held: ModifiersState,
}

impl TabSwitch {
    /// 返回各文档最近一次成为当前标签页的先后，最近的在前，其中可能有已关闭的文档。
    pub(in crate::app) fn recent(&self) -> &[DocumentId] {
        &self.recent
    }
}
/// 绘制和鼠标命中使用同一份布局，连续关闭时不沿用上一帧的行号。
pub(crate) struct SwitchLayout {
    pub(crate) card: Rect,
    first: usize,
    shown: usize,
}

impl SwitchLayout {
    pub(crate) fn rows(&self) -> impl Iterator<Item = (Rect, usize)> {
        let card = self.card;
        (0..self.shown).map(move |slot| {
            let top = card.y + PICKER_PAD + slot as f32 * PICKER_ROW;
            (
                Rect::new(card.x, top, card.w, PICKER_ROW),
                self.first + slot,
            )
        })
    }

    pub(in crate::app) fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows().find(|(r, _)| r.contains(x, y)).map(|(_, i)| i)
    }
}

impl App {
    pub(crate) fn tab_switch_layout(&self) -> Option<SwitchLayout> {
        let list = self.tab_switch.list.as_ref()?;
        let window = self.layout.window;
        let w = PICKER_WIDTH.min(window.w - 48.0);
        let shown = list.rows.len().min(PICKER_MAX_ROWS);
        if w <= 0.0 || shown == 0 {
            return None;
        }
        let h = shown as f32 * PICKER_ROW + 2.0 * PICKER_PAD;
        let x = (window.x + (window.w - w) / 2.0).round();
        let top = list.top.clamp(
            window.y + 8.0,
            (window.bottom() - h - 8.0).max(window.y + 8.0),
        );
        Some(SwitchLayout {
            card: Rect::new(x, top, w, h),
            first: (list.selected + 1).saturating_sub(shown),
            shown,
        })
    }

    pub(in crate::app) fn tab_switch_at(&self, x: f32, y: f32) -> Option<SwitchLayout> {
        self.tab_switch_layout()
            .filter(|layout| layout.card.contains(x, y))
    }

    /// 记下当前标签页为最近使用的；列表打开期间不记录，选择过程不改变顺序。
    ///
    /// 由 [`App::relayout`] 调用：每帧绘制前以及切换标签页之后都会执行。
    pub(in crate::app) fn track_recent_tabs(&mut self) {
        if self.tab_switch.list.is_some() {
            return;
        }
        let Some(id) = self
            .editor
            .active
            .filter(|&index| index < self.editor.tab_count())
            .map(|index| self.editor.documents[index].id)
        else {
            return;
        };
        let recent = &mut self.tab_switch.recent;
        if recent.first() == Some(&id) {
            return;
        }
        let editor = &self.editor;
        recent.retain(|&other| other != id && editor.document(other).is_some());
        recent.insert(0, id);
        recent.truncate(RECENT_TABS);
    }

    /// 标签数超过 `editor.maxTabs` 时，关闭最久没有使用的标签，直到不超过上限。
    ///
    /// 当前的、固定的、有未保存修改的标签和没有文件的标签（终端、日志、差异）不关闭，因此
    /// 这些标签多时仍可能超过上限。选择标签页或拖动标签期间不处理。
    pub(in crate::app) fn enforce_tab_limit(&mut self) {
        let limit = self.config.max_tabs.unwrap_or(0);
        let tabs = self.editor.tabs();
        if limit == 0 || tabs.len() <= limit || self.tab_switch.list.is_some() {
            return;
        }
        if self.tabs.drag.is_some() {
            return;
        }
        let active = self.editor.active().map(|d| d.id);
        let recent = &self.tab_switch.recent;
        // 越久没用排得越前；没有记录的最靠前，彼此保持标签栏中的顺序。
        let rank = |id: &DocumentId| recent.iter().position(|r| r == id).unwrap_or(usize::MAX);
        let mut closable: Vec<&winc_editor::Document> = tabs
            .iter()
            .filter(|d| d.path.is_some() && !d.is_pinned() && !d.is_dirty())
            .filter(|d| Some(d.id) != active)
            .collect();
        // 空的关闭请求也会重新排版并要求重绘，下一帧又会检查上限。
        if closable.is_empty() {
            return;
        }
        closable.sort_by_key(|d| std::cmp::Reverse(rank(&d.id)));
        let ids = closable.iter().take(tabs.len() - limit).map(|d| d.id);
        self.close_tabs(ids.collect());
    }

    /// 打开标签页列表，或在已打开的列表中移动选中项；`forward` 为 `true` 时选向更早使用的。
    ///
    /// 打开时选中上一个使用的标签页（`forward` 为 `false` 时是最早使用的），快速按下并松开
    /// 即切换到上一个标签页。
    pub(in crate::app) fn switch_tab(&mut self, forward: bool) {
        if let Some(list) = &mut self.tab_switch.list {
            let current = list.rows[list.selected];
            let at = list.cycle.iter().position(|&id| id == current).unwrap();
            let next = list.cycle[step(at, list.cycle.len(), forward)];
            list.selected = list.rows.iter().position(|&id| id == next).unwrap();
            self.request_redraw();
            return;
        }
        self.track_recent_tabs();
        let recent = &self.tab_switch.recent;
        let rank = |id: &DocumentId| recent.iter().position(|r| r == id).unwrap_or(usize::MAX);
        let rows: Vec<DocumentId> = self.editor.tabs().iter().map(|d| d.id).collect();
        let mut cycle = rows.clone();
        // 稳定排序：没有记录的标签页保持标签栏中的顺序。
        cycle.sort_by_key(rank);
        let n = rows.len();
        if n == 0 {
            return;
        }
        let target = cycle[step(0, n, forward)];
        let selected = rows.iter().position(|&id| id == target).unwrap();
        let held = self.pointer.modifiers - ModifiersState::SHIFT;
        self.clear_tab_number_hints();
        self.tab_switch.list = Some(SwitchList {
            top: self.layout.editor.y + 8.0,
            rows,
            cycle,
            selected,
            held,
        });
        // 小窗口打开时可能已经向上避让；锁定实际位置，关闭后列表变短也不下移。
        if let Some(top) = self.tab_switch_layout().map(|layout| layout.card.y)
            && let Some(list) = &mut self.tab_switch.list
        {
            list.top = top;
        }
        self.request_redraw();
    }

    /// 关闭标签页列表，切到选中的标签页；该标签页已关闭时只关闭列表。
    pub(in crate::app) fn accept_tab_switch(&mut self) {
        let Some(list) = self.tab_switch.list.take() else {
            return;
        };
        let id = list.rows.get(list.selected).copied();
        if let Some(index) = id.and_then(|id| self.editor.index_of(id)) {
            self.activate_tab(index);
        }
        self.request_redraw();
    }

    /// 关闭标签页列表，不切换。
    pub(in crate::app) fn close_tab_switch(&mut self) {
        if self.tab_switch.list.take().is_some() {
            self.request_redraw();
        }
    }

    /// 修饰键变化后调用：打开列表时按住的修饰键全部松开，即切到选中的标签页。
    pub(in crate::app) fn tab_switch_modifiers(&mut self) {
        let released = (self.tab_switch.list.as_ref()).is_some_and(|list| {
            !list.held.is_empty() && !self.pointer.modifiers.intersects(list.held)
        });
        if released {
            self.accept_tab_switch();
        }
    }

    /// 列表打开时处理按键 `event`，返回是否已处理。
    ///
    /// 回车切换，`Esc` 关闭；`Tab` 和 `Shift+Tab` 按最近使用顺序切换，上下方向键按显示顺序移动。其余
    /// 按键不交给下层，避免在选择期间改动文档。
    pub(in crate::app) fn tab_switch_key(&mut self, event: &winit::event::KeyEvent) -> bool {
        let Some(list) = &mut self.tab_switch.list else {
            return false;
        };
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.close_tab_switch(),
            Key::Named(NamedKey::Enter) => self.accept_tab_switch(),
            Key::Named(key @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => {
                list.selected = step(list.selected, list.rows.len(), *key == NamedKey::ArrowDown);
                self.request_redraw();
            }
            Key::Named(NamedKey::Tab) => self.switch_tab(!self.pointer.modifiers.shift_key()),
            key => {
                if let Some(forward) = self.switch_key(key, event) {
                    self.switch_tab(forward);
                }
            }
        }
        true
    }

    /// 按键是否为切换标签页的快捷键：是时返回方向（`true` 为选向更早使用的），否则返回 `None`。
    ///
    /// 按编辑区的范围查找：列表打开期间，从哪个区域打开的都按同一组键移动。
    fn switch_key(&self, key: &Key, event: &winit::event::KeyEvent) -> Option<bool> {
        let base = self.key_base(event);
        let stroke = self.stroke_of(key, &base, event.physical_key, event.location)?;
        let table = winc_keymap::current();
        let Lookup::Run(actions) = winc_keymap::lookup(&table, stroke, None, Context::Editor)
        else {
            return None;
        };
        actions.iter().find_map(|action| match action {
            Action::SwitchTab => Some(true),
            Action::SwitchTabBack => Some(false),
            _ => None,
        })
    }

    /// 左键切换，中键走标签栏相同的关闭流程，点击列表外关闭列表。
    pub(in crate::app) fn tab_switch_mouse_down(&mut self, button: MouseButton) -> bool {
        if self.tab_switch.list.is_none() {
            return false;
        }
        let (x, y) = self.pointer.mouse;
        let Some(layout) = self.tab_switch_at(x, y) else {
            self.close_tab_switch();
            return true;
        };
        let Some(row) = layout.row_at(x, y) else {
            return true;
        };
        match button {
            MouseButton::Left => {
                if let Some(list) = &mut self.tab_switch.list {
                    list.selected = row;
                }
                self.accept_tab_switch();
            }
            MouseButton::Middle => self.close_switch_row(row),
            _ => {}
        }
        true
    }

    fn close_switch_row(&mut self, row: usize) {
        let Some(list) = &self.tab_switch.list else {
            return;
        };
        let id = list.rows[row];
        let Some(index) = self.editor.tabs().iter().position(|doc| doc.id == id) else {
            self.close_tab_switch();
            return;
        };
        let pane = self.editor.panes.focused;
        self.close_tab(index);
        // 未保存的文件或运行中的终端需要确认；松开 Ctrl 不应再切走。
        // 同一文档可能还在后台窗格，只看原窗格中的标签。
        if self.editor.panes.focused != pane || self.editor.tabs().iter().any(|doc| doc.id == id) {
            self.close_tab_switch();
            return;
        }
        if let Some(list) = &mut self.tab_switch.list {
            list.rows.remove(row);
            list.cycle.retain(|&other| other != id);
            if list.rows.is_empty() {
                self.close_tab_switch();
                return;
            }
            // 保持键盘所选文档；它本身被关闭时优先选下一行。
            if row < list.selected || list.selected == list.rows.len() {
                list.selected -= 1;
            }
            self.request_redraw();
        }
    }
}

fn step(index: usize, len: usize, forward: bool) -> usize {
    if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }
}
