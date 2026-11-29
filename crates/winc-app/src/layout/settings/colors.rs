//! 主题颜色分类和控件几何，绘制与点击共用。

use super::*;
use crate::theme::colors::{ColorGroup, ColorKey};

/// 当前语言中的颜色用途分类。
pub fn theme_color_group_label(group: ColorGroup) -> &'static str {
    match group {
        ColorGroup::Background => t!("settings-color-group-background"),
        ColorGroup::Lines => t!("settings-color-group-lines"),
        ColorGroup::Text => t!("settings-color-group-text"),
        ColorGroup::Interaction => t!("settings-color-group-interaction"),
        ColorGroup::Editor => t!("settings-color-group-editor"),
        ColorGroup::Git => t!("settings-color-group-git"),
        ColorGroup::Syntax => t!("settings-color-group-syntax"),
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

/// 颜色行中的色块和文本框，窄窗口也不会产生负宽度。
#[derive(Debug, Clone, Copy)]
pub struct ColorParts {
    /// 透明度预览色块。
    pub swatch: Rect,
    /// HEX 文本输入区域。
    pub field: Rect,
}

impl ColorParts {
    /// 按控件宽度划分色块和输入框。
    pub fn new(control: Rect) -> Self {
        let size = 22.0_f32.min(control.h).min(control.w);
        let gap = 8.0_f32.min((control.w - size).max(0.0));
        Self {
            swatch: Rect::new(control.x, control.y + (control.h - size) / 2.0, size, size),
            field: Rect::new(
                control.x + size + gap,
                control.y,
                (control.w - size - gap).max(0.0),
                control.h,
            ),
        }
    }
}
