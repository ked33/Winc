//! 按主题隔离的颜色编辑：输入确认后生效，基础颜色不写入覆盖配置。

use super::*;
use crate::theme::colors::{ColorGroup, ColorKey, pack_color};

impl App {
    /// 选中深色（`dark`）或浅色主题列表里的第 `index` 个并记住。
    ///
    /// 外观固定为另一种时切过去，选中后立刻生效；跟随系统时只换该外观的主题，当前不是那种外观时
    /// 在状态栏说明它何时生效。
    ///
    /// # Panics
    ///
    /// `index` 超出该外观主题列表的范围时 panic。
    pub(in crate::app) fn set_named_theme(&mut self, dark: bool, index: usize) {
        self.settings_leave_field();
        let entry = &crate::theme::themes(dark)[index];
        self.settings.color_theme = Some(entry.id);
        let id = entry.id.to_owned();
        if dark {
            self.config.dark_theme = Some(id);
        } else {
            self.config.light_theme = Some(id);
        }
        let choice = match self.theme_choice {
            ThemeChoice::Auto => ThemeChoice::Auto,
            _ if dark => ThemeChoice::Dark,
            _ => ThemeChoice::Light,
        };
        if choice != self.theme_choice {
            self.config.theme = Some(choice);
        }
        self.apply_theme(choice);
        if self.palette.dark != dark {
            self.flash(if dark {
                t!("settings-theme-used-when-dark")
            } else {
                t!("settings-theme-used-when-light")
            });
        }
        self.save_config();
        self.request_redraw();
    }

    /// 切换主题并记住选择。
    pub(in crate::app) fn set_theme_choice(&mut self, choice: ThemeChoice) {
        self.settings_leave_field();
        self.settings.color_theme = None;
        if choice != self.theme_choice {
            self.settings.mode_slide = self
                .motion_clock(
                    crate::app::animation::Kind::Popup,
                    crate::app::animation::VIEW_SLIDE,
                )
                .map(|clock| (self.theme_choice, clock));
        }
        self.config.theme = Some(choice);
        self.apply_theme(choice);
        self.save_config();
        self.request_redraw();
    }

    /// 当前颜色编辑目标；输入期间锁定到开始编辑时的主题。
    pub(crate) fn settings_color_theme(&self) -> &'static crate::theme::ThemeEntry {
        let id = self
            .settings
            .editing_color_theme
            .or(self.settings.color_theme);
        id.and_then(|id| {
            crate::theme::themes(false)
                .iter()
                .chain(crate::theme::themes(true))
                .find(|theme| theme.id == id)
        })
        .unwrap_or_else(|| {
            let dark = self.palette.dark;
            &crate::theme::themes(dark)[self.theme_slot(dark)]
        })
    }

    /// 当前浏览的颜色分类。
    pub(crate) fn settings_color_group(&self) -> ColorGroup {
        ColorGroup::ALL
            .get(self.settings.listed.color_group)
            .copied()
            .unwrap_or(ColorGroup::Background)
    }

    /// 从覆盖项或当前目标主题的继承值读取颜色。
    pub(crate) fn settings_color_value(&self, key: ColorKey) -> u32 {
        let theme = self.settings_color_theme();
        let saved = self.config.theme_colors.get(theme.id);
        saved
            .and_then(|colors| colors.get(key.key()))
            .copied()
            .unwrap_or_else(|| pack_color(key.default_color(theme.palette, saved)))
    }

    /// 此颜色是否与目标主题的内置值不同。
    pub(crate) fn settings_color_changed(&self, key: ColorKey) -> bool {
        let theme = self.settings_color_theme();
        self.config
            .theme_colors
            .get(theme.id)
            .and_then(|colors| colors.get(key.key()))
            .is_some_and(|&value| key.is_inherited() || value != pack_color(key.get(theme.palette)))
    }

    /// 选择编辑目标；None 随当前外观选择主题。
    pub(in crate::app) fn settings_set_color_theme(&mut self, id: Option<&'static str>) {
        if id.is_some_and(|id| crate::theme::palette_by_id(id).is_none()) {
            return;
        }
        self.settings_leave_field();
        self.settings.color_theme = id;
        self.settings.error = None;
        self.settings.cache = None;
        self.settings.scroll_base = None;
        self.refresh_changed_settings();
        self.request_redraw();
    }

    /// 切换颜色分类，保持分类选择器在可见区域。
    pub(in crate::app) fn settings_set_color_group(&mut self, index: usize) {
        if ColorGroup::ALL.get(index).is_none() {
            return;
        }
        self.settings_leave_field();
        self.settings.listed.color_group = index;
        self.settings.selected = Setting::ColorGroup;
        self.settings.error = None;
        self.settings.cache = None;
        self.settings_scroll_into_view();
        self.request_redraw();
    }

    /// 校验 HEX 并提交；非法输入不修改配置，也不离开输入框。
    pub(super) fn settings_commit_color(&mut self, key: ColorKey, value: Option<&str>) {
        let Some(value) = value.and_then(winc_config::parse_theme_color) else {
            self.settings.error = Some((
                Setting::ThemeColor(key),
                t!("settings-color-invalid").to_owned(),
            ));
            self.request_redraw();
            return;
        };
        let theme = self.settings_color_theme();
        let previous = self
            .config
            .theme_colors
            .get(theme.id)
            .and_then(|colors| colors.get(key.key()))
            .copied();
        let saved = self.config.theme_colors.get(theme.id);
        let base = pack_color(key.default_color(theme.palette, saved));
        // 打开后原样确认时，保留已经保存的显式覆盖，即使当前碰巧等于继承值。
        let next = if key.is_inherited() && previous == Some(value) {
            previous
        } else {
            (value != base).then_some(value)
        };
        self.settings.editing = None;
        self.settings.editing_original = None;
        self.settings.editing_color_theme = None;
        self.settings.error = None;
        self.focus = Focus::Settings;
        if next != previous {
            if let Some(value) = next {
                self.config
                    .theme_colors
                    .entry(theme.id.to_owned())
                    .or_default()
                    .insert(key.key().to_owned(), value);
            } else {
                self.remove_theme_color(theme.id, key);
            }
            self.settings_colors_applied();
        } else {
            self.refresh_changed_settings();
            self.request_redraw();
        }
    }

    /// 删除单项覆盖，空的主题表也移除。
    fn remove_theme_color(&mut self, id: &str, key: ColorKey) -> bool {
        let Some(colors) = self.config.theme_colors.get_mut(id) else {
            return false;
        };
        let removed = colors.remove(key.key()).is_some();
        if colors.is_empty() {
            self.config.theme_colors.remove(id);
        }
        removed
    }

    /// 恢复当前目标的一项颜色；同一字段未确认的草稿直接取消，不先写入配置。
    pub(super) fn settings_reset_color(&mut self, key: ColorKey) {
        let id = self.settings_color_theme().id;
        if self
            .settings
            .editing
            .as_ref()
            .is_some_and(|(setting, _)| *setting == Setting::ThemeColor(key))
        {
            self.settings_cancel_field();
        } else {
            self.settings_leave_field();
        }
        self.settings.error = None;
        if self.remove_theme_color(id, key) {
            self.settings_colors_applied();
        } else {
            self.request_redraw();
        }
    }

    /// 仅移除当前主题的颜色覆盖，其他主题保留。
    pub(in crate::app) fn settings_reset_theme_colors(&mut self) {
        let id = self.settings_color_theme().id;
        self.settings_leave_field();
        self.settings.error = None;
        if self.config.theme_colors.remove(id).is_some() {
            self.settings_colors_applied();
        }
    }

    fn settings_colors_applied(&mut self) {
        self.settings.cache = None;
        self.settings.scroll_base = None;
        self.apply_theme(self.theme_choice);
        self.save_config();
        self.request_redraw();
    }
}
