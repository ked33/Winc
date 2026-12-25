//! 主题颜色分类和控件几何，绘制与点击共用。

use super::*;
use winc_theme::colors::{ColorGroup, ColorKey};

/// 当前语言中的颜色用途分类。
pub fn theme_color_group_label(group: ColorGroup) -> &'static str {
    match group {
        ColorGroup::Background => t!("settings-color-group-background"),
        ColorGroup::Lines => t!("settings-color-group-lines"),
        ColorGroup::Text => t!("settings-color-group-text"),
        ColorGroup::Interaction => t!("settings-color-group-interaction"),
        ColorGroup::StatusBar => t!("settings-color-group-status-bar"),
        ColorGroup::Editor => t!("settings-color-group-editor"),
        ColorGroup::Git => t!("settings-color-group-git"),
        ColorGroup::Syntax => t!("settings-color-group-syntax"),
        ColorGroup::Markdown => t!("settings-color-group-markdown"),
        ColorGroup::Mermaid => t!("settings-color-group-mermaid"),
        ColorGroup::Icons => t!("settings-color-group-icons"),
        ColorGroup::Badges => t!("settings-color-group-badges"),
        ColorGroup::Terminal => t!("settings-color-group-terminal"),
    }
}

/// 当前语言中的颜色名称。
pub fn theme_color_label(key: ColorKey) -> &'static str {
    key.name()
}

/// 普通页面按分类分页，搜索时使用同一张完整的颜色登记表。
pub(super) fn theme_color_sections(index: usize, all: bool) -> Vec<Section> {
    let group = ColorGroup::ALL
        .get(index)
        .copied()
        .unwrap_or(ColorGroup::Background);
    let mut sections = vec![Section {
        title: Some(t!("settings-group-theme-colors")),
        items: vec![
            Setting::ColorTheme,
            Setting::ColorGroup,
            Setting::ResetThemeColors,
        ],
    }];
    sections.extend(
        ColorGroup::ALL
            .iter()
            .copied()
            .filter(|&g| all || g == group)
            .map(|group| Section {
                title: Some(theme_color_group_label(group)),
                items: ColorKey::ALL
                    .iter()
                    .copied()
                    .filter(|key| key.group() == group)
                    .map(Setting::ThemeColor)
                    .collect(),
            }),
    );
    sections
}

/// 颜色行中的色块、文本框和恢复按钮，三者固定占位且不会互相覆盖。
#[derive(Debug, Clone, Copy)]
pub struct ColorParts {
    /// 透明度预览色块。
    pub swatch: Rect,
    /// HEX 文本输入区域。
    pub field: Rect,
    /// 输入框右侧的单项恢复按钮。
    pub reset: Rect,
}

impl ColorParts {
    /// 按控件宽度划分三部分；窄窗口同步收缩按钮和色块，保留文本输入区域。
    pub fn new(control: Rect) -> Self {
        let width = control.w.max(0.0);
        let reset_width = SETTINGS_BUTTON_W.min(width * 0.36);
        let reset_gap = 8.0_f32.min((width - reset_width).max(0.0));
        let input_width = (width - reset_width - reset_gap).max(0.0);
        let size = 22.0_f32.min(control.h).min(input_width * 0.25);
        let gap = 8.0_f32.min((input_width - size).max(0.0));
        Self {
            swatch: Rect::new(control.x, control.y + (control.h - size) / 2.0, size, size),
            field: Rect::new(
                control.x + size + gap,
                control.y,
                (input_width - size - gap).max(0.0),
                control.h,
            ),
            reset: Rect::new(
                control.x + width - reset_width,
                control.y,
                reset_width,
                control.h,
            ),
        }
    }
}
