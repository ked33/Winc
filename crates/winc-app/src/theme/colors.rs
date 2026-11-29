//! 可定制主题颜色的唯一登记表：配置键、分类、说明和 [`Palette`] 读写保持一致。

use std::collections::BTreeMap;

use winc_render::Color;

use super::Palette;

#[cfg(test)]
mod tests;

/// 设置页中颜色的用途分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorGroup {
    /// 窗口、卡片与浮层底色。
    Background,
    /// 边框、分隔线与遮罩。
    Lines,
    /// 界面文字与提示。
    Text,
    /// 强调色、选择与交互状态。
    Interaction,
    /// 编辑器、选区、光标与查找。
    Editor,
    /// Git 状态与差异。
    Git,
    /// 代码语法高亮。
    Syntax,
    /// 项目徽章的底色与文字。
    Badges,
    /// 终端的标准和高亮 ANSI 颜色。
    Terminal,
}

impl ColorGroup {
    /// 按设置页显示顺序排列的全部分类。
    pub const ALL: &'static [Self] = &[
        Self::Background,
        Self::Lines,
        Self::Text,
        Self::Interaction,
        Self::Editor,
        Self::Git,
        Self::Syntax,
        Self::Badges,
        Self::Terminal,
    ];
}

struct ColorInfo {
    key: &'static str,
    group: ColorGroup,
    name: &'static str,
    description: &'static str,
    name_slot: winc_i18n::Slot,
    description_slot: winc_i18n::Slot,
}

// 这一张表同时生成键、分类、本地化键和读写分支，不在设置页维护另一套颜色字段映射。
macro_rules! color_keys {
    ($(($variant:ident, $key:literal, $group:ident, ($($field:tt)+))),+ $(,)?) => {
        /// [`Palette`] 中一个可定制的颜色槽。
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ColorKey {
            $(#[doc = concat!("`", $key, "`")] $variant,)+
        }

        static COLOR_INFO: [ColorInfo; ColorKey::ALL.len()] = [
            $(ColorInfo {
                key: $key,
                group: ColorGroup::$group,
                name: concat!("theme-color-", $key, "-name"),
                description: concat!("theme-color-", $key, "-description"),
                name_slot: winc_i18n::Slot::new(),
                description_slot: winc_i18n::Slot::new(),
            },)+
        ];

        impl ColorKey {
            /// 按用途分类排列的全部颜色槽。
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// 配置文件使用的稳定 `snake_case` 键。
            pub fn key(self) -> &'static str { COLOR_INFO[self as usize].key }

            /// 该颜色所属的用途分类。
            pub fn group(self) -> ColorGroup { COLOR_INFO[self as usize].group }

            /// 颜色名称的本地化消息标识。
            pub fn name_key(self) -> &'static str { COLOR_INFO[self as usize].name }

            /// 颜色说明的本地化消息标识。
            pub fn description_key(self) -> &'static str {
                COLOR_INFO[self as usize].description
            }

            /// 读取主题中对应的颜色。
            pub fn get(self, palette: &Palette) -> Color {
                match self { $(Self::$variant => palette.$($field)+,)+ }
            }

            /// 改写主题中对应的颜色。
            pub fn set(self, palette: &mut Palette, color: Color) {
                match self { $(Self::$variant => palette.$($field)+ = color,)+ }
            }
        }
    };
}

color_keys! {
    (FrameBg, "frame_bg", Background, (frame_bg)),
    (SidebarBg, "sidebar_bg", Background, (sidebar_bg)),
    (EditorBg, "editor_bg", Background, (editor_bg)),
    (PopupBg, "popup_bg", Background, (popup_bg)),
    (TabFill, "tab_fill", Background, (tab_fill)),
    (GroupBg, "group_bg", Background, (group_bg)),
    (TabEdge, "tab_edge", Lines, (tab_edge)),
    (Border, "border", Lines, (border)),
    (PopupBorder, "popup_border", Lines, (popup_border)),
    (Shadow, "shadow", Lines, (shadow)),
    (TabDivider, "tab_divider", Lines, (tab_divider)),
    (Scrim, "scrim", Lines, (scrim)),
    (ScrimStrong, "scrim_strong", Lines, (scrim_strong)),
    (Separator, "separator", Lines, (separator)),
    (Text, "text", Text, (text)),
    (TextMuted, "text_muted", Text, (text_muted)),
    (TextDim, "text_dim", Text, (text_dim)),
    (TextOnAccent, "text_on_accent", Text, (text_on_accent)),
    (Error, "error", Text, (error)),
    (Warning, "warning", Text, (warning)),
    (StatusMessage, "status_message", Text, (status_message)),
    (Folder, "folder", Text, (folder)),
    (Accent, "accent", Interaction, (accent)),
    (AccentFill, "accent_fill", Interaction, (accent_fill)),
    (Hover, "hover", Interaction, (hover)),
    (Selected, "selected", Interaction, (selected)),
    (SelectedInactive, "selected_inactive", Interaction, (selected_inactive)),
    (SelectedUnfocused, "selected_unfocused", Interaction, (selected_unfocused)),
    (SwitchOff, "switch_off", Interaction, (switch_off)),
    (SwitchKnob, "switch_knob", Interaction, (switch_knob)),
    (DropTarget, "drop_target", Interaction, (drop_target)),
    (ModifiedDot, "modified_dot", Interaction, (modified_dot)),
    (GutterText, "gutter_text", Editor, (gutter_text)),
    (GutterTextCurrent, "gutter_text_current", Editor, (gutter_text_current)),
    (CurrentLine, "current_line", Editor, (current_line)),
    (Selection, "selection", Editor, (selection)),
    (SelectionInactive, "selection_inactive", Editor, (selection_inactive)),
    (Caret, "caret", Editor, (caret)),
    (IndentGuide, "indent_guide", Editor, (indent_guide)),
    (IndentGuideActive, "indent_guide_active", Editor, (indent_guide_active)),
    (SearchMatch, "search_match", Editor, (search_match)),
    (SearchCurrent, "search_current", Editor, (search_current)),
    (MatchBrace, "match_brace", Editor, (match_brace)),
    (Occurrence, "occurrence", Editor, (occurrence)),
    (Scrollbar, "scrollbar", Editor, (scrollbar)),
    (RulerOccurrence, "ruler_occurrence", Editor, (ruler_occurrence)),
    (RulerCaret, "ruler_caret", Editor, (ruler_caret)),
    (ScrollbarActive, "scrollbar_active", Editor, (scrollbar_active)),
    (GitModified, "git_modified", Git, (git_modified)),
    (GitAdded, "git_added", Git, (git_added)),
    (GitDeleted, "git_deleted", Git, (git_deleted)),
    (GitConflict, "git_conflict", Git, (git_conflict)),
    (DiffModifiedLine, "diff_modified_line", Git, (diff_modified.line)),
    (DiffModifiedWord, "diff_modified_word", Git, (diff_modified.word)),
    (DiffModifiedEdge, "diff_modified_edge", Git, (diff_modified.edge)),
    (DiffModifiedMark, "diff_modified_mark", Git, (diff_modified.mark)),
    (DiffAddedLine, "diff_added_line", Git, (diff_added.line)),
    (DiffAddedWord, "diff_added_word", Git, (diff_added.word)),
    (DiffAddedEdge, "diff_added_edge", Git, (diff_added.edge)),
    (DiffAddedMark, "diff_added_mark", Git, (diff_added.mark)),
    (DiffDeletedLine, "diff_deleted_line", Git, (diff_deleted.line)),
    (DiffDeletedWord, "diff_deleted_word", Git, (diff_deleted.word)),
    (DiffDeletedEdge, "diff_deleted_edge", Git, (diff_deleted.edge)),
    (DiffDeletedMark, "diff_deleted_mark", Git, (diff_deleted.mark)),
    (SyntaxText, "syntax_text", Syntax, (syntax_text)),
    (SyntaxKeyword, "syntax_keyword", Syntax, (syntax_keyword)),
    (SyntaxBuiltin, "syntax_builtin", Syntax, (syntax_builtin)),
    (SyntaxString, "syntax_string", Syntax, (syntax_string)),
    (SyntaxNumber, "syntax_number", Syntax, (syntax_number)),
    (SyntaxComment, "syntax_comment", Syntax, (syntax_comment)),
    (SyntaxFunction, "syntax_function", Syntax, (syntax_function)),
    (SyntaxDecorator, "syntax_decorator", Syntax, (syntax_decorator)),
    (SyntaxProperty, "syntax_property", Syntax, (syntax_property)),
    (Badge1Bg, "badge_1_bg", Badges, (badges[0].0)),
    (Badge1Text, "badge_1_text", Badges, (badges[0].1)),
    (Badge2Bg, "badge_2_bg", Badges, (badges[1].0)),
    (Badge2Text, "badge_2_text", Badges, (badges[1].1)),
    (Badge3Bg, "badge_3_bg", Badges, (badges[2].0)),
    (Badge3Text, "badge_3_text", Badges, (badges[2].1)),
    (Badge4Bg, "badge_4_bg", Badges, (badges[3].0)),
    (Badge4Text, "badge_4_text", Badges, (badges[3].1)),
    (Badge5Bg, "badge_5_bg", Badges, (badges[4].0)),
    (Badge5Text, "badge_5_text", Badges, (badges[4].1)),
    (Badge6Bg, "badge_6_bg", Badges, (badges[5].0)),
    (Badge6Text, "badge_6_text", Badges, (badges[5].1)),
    (Badge7Bg, "badge_7_bg", Badges, (badges[6].0)),
    (Badge7Text, "badge_7_text", Badges, (badges[6].1)),
    (Badge8Bg, "badge_8_bg", Badges, (badges[7].0)),
    (Badge8Text, "badge_8_text", Badges, (badges[7].1)),
    (Badge9Bg, "badge_9_bg", Badges, (badges[8].0)),
    (Badge9Text, "badge_9_text", Badges, (badges[8].1)),
    (Badge10Bg, "badge_10_bg", Badges, (badges[9].0)),
    (Badge10Text, "badge_10_text", Badges, (badges[9].1)),
    (AnsiBlack, "ansi_black", Terminal, (ansi[0])),
    (AnsiRed, "ansi_red", Terminal, (ansi[1])),
    (AnsiGreen, "ansi_green", Terminal, (ansi[2])),
    (AnsiYellow, "ansi_yellow", Terminal, (ansi[3])),
    (AnsiBlue, "ansi_blue", Terminal, (ansi[4])),
    (AnsiMagenta, "ansi_magenta", Terminal, (ansi[5])),
    (AnsiCyan, "ansi_cyan", Terminal, (ansi[6])),
    (AnsiWhite, "ansi_white", Terminal, (ansi[7])),
    (AnsiBrightBlack, "ansi_bright_black", Terminal, (ansi[8])),
    (AnsiBrightRed, "ansi_bright_red", Terminal, (ansi[9])),
    (AnsiBrightGreen, "ansi_bright_green", Terminal, (ansi[10])),
    (AnsiBrightYellow, "ansi_bright_yellow", Terminal, (ansi[11])),
    (AnsiBrightBlue, "ansi_bright_blue", Terminal, (ansi[12])),
    (AnsiBrightMagenta, "ansi_bright_magenta", Terminal, (ansi[13])),
    (AnsiBrightCyan, "ansi_bright_cyan", Terminal, (ansi[14])),
    (AnsiBrightWhite, "ansi_bright_white", Terminal, (ansi[15])),
}

impl ColorKey {
    /// 当前语言下的颜色名称；每个颜色和语言各缓存一份。
    pub fn name(self) -> &'static str {
        COLOR_INFO[self as usize].name_slot.get(self.name_key())
    }

    /// 当前语言下的用途说明；不与其他颜色共用消息缓存。
    pub fn description(self) -> &'static str {
        COLOR_INFO[self as usize]
            .description_slot
            .get(self.description_key())
    }

    /// 解析稳定的配置键；不认识的键留在配置里，但不参与当前版本的主题合成。
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|color| color.key() == key)
    }
}

/// 将非预乘 sRGB 颜色打包成配置使用的 `0xRRGGBBAA`。
pub fn pack_color(color: Color) -> u32 {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(color.r) << 24) | (byte(color.g) << 16) | (byte(color.b) << 8) | byte(color.a)
}

/// 从配置中的 `0xRRGGBBAA` 还原颜色，保留不透明度。
pub fn unpack_color(color: u32) -> Color {
    Color::hex(color >> 8).alpha((color & 0xff) as f32 / 255.0)
}

impl Palette {
    /// 把指定主题自己的配置覆盖应用到副本；未知键不影响内置配色。
    pub fn apply_colors(&mut self, colors: &BTreeMap<String, u32>) {
        for (key, value) in colors {
            if let Some(key) = ColorKey::from_key(key) {
                key.set(self, unpack_color(*value));
            }
        }
    }
}

/// 按稳定 id 查找内置主题；返回的配色始终是未经定制的默认值。
pub fn palette_by_id(id: &str) -> Option<&'static Palette> {
    super::LIGHT_THEMES
        .iter()
        .chain(super::DARK_THEMES.iter())
        .find(|theme| theme.id == id)
        .map(|theme| theme.palette)
}
