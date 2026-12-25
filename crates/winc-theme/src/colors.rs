//! 可定制主题颜色的唯一登记表：配置键、分类、说明和 [`Palette`] 读写保持一致。

use std::collections::BTreeMap;

use cpui_render::Color;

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
    /// 底部状态栏的文字、图标和按钮状态。
    StatusBar,
    /// 编辑器、选区、光标与查找。
    Editor,
    /// Git 状态与差异。
    Git,
    /// 代码语法高亮。
    Syntax,
    /// Markdown 预览的文字、底色及交互颜色。
    Markdown,
    /// Mermaid 图形与序列色。
    Mermaid,
    /// 文件和语言图标色。
    Icons,
    /// 徽标的底色与文字。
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
        Self::StatusBar,
        Self::Editor,
        Self::Git,
        Self::Syntax,
        Self::Markdown,
        Self::Mermaid,
        Self::Icons,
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
    (
        $(($variant:ident, $key:literal, $group:ident, ($($field:tt)+))),+ $(,)?
        ;
        $(($derived:ident, $derived_key:literal, $derived_group:ident, |$defaults:ident| $fallback:expr)),+ $(,)?
    ) => {
        /// [`Palette`] 中一个可定制的颜色槽。
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ColorKey {
            $(#[doc = concat!("`", $key, "`")] $variant,)+
            $(#[doc = concat!("`", $derived_key, "`")] $derived,)+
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
            $(ColorInfo {
                key: $derived_key,
                group: ColorGroup::$derived_group,
                name: concat!("theme-color-", $derived_key, "-name"),
                description: concat!("theme-color-", $derived_key, "-description"),
                name_slot: winc_i18n::Slot::new(),
                description_slot: winc_i18n::Slot::new(),
            },)+
        ];

        impl ColorKey {
            /// 按用途分类排列的全部颜色槽。
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+ $(Self::$derived,)+];
            const FIRST_INHERITED: usize = [$(Self::$variant,)+].len();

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
                Defaults { palette, saved: None }.color(self)
            }

            /// 改写主题中对应的颜色。
            pub fn set(self, palette: &mut Palette, color: Color) {
                match self {
                    $(Self::$variant => palette.$($field)+ = color,)+
                    _ => palette.color_overrides[self as usize - Self::FIRST_INHERITED] = Some(color),
                }
            }

            fn inherited(self, defaults: &Defaults<'_>) -> Color {
                match self {
                    $(Self::$variant => defaults.palette.$($field)+,)+
                    $(Self::$derived => {
                        let $defaults = defaults;
                        $fallback
                    },)+
                }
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
    (StatusMessage, "status_message", StatusBar, (status_message)),
    (Folder, "folder", Text, (folder)),
    (Accent, "accent", Interaction, (accent)),
    (AccentFill, "accent_fill", Interaction, (accent_fill)),
    (Hover, "hover", Interaction, (hover)),
    (Selected, "selected", Interaction, (selected)),
    (SelectedInactive, "selected_inactive", Interaction, (selected_inactive)),
    (SelectedUnfocused, "selected_unfocused", Interaction, (selected_unfocused)),
    (CurrentFile, "current_file", Interaction, (current_file)),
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
    (DiffModifiedHead, "diff_modified_head", Git, (diff_modified.head)),
    (DiffModifiedEdge, "diff_modified_edge", Git, (diff_modified.edge)),
    (DiffModifiedMark, "diff_modified_mark", Git, (diff_modified.mark)),
    (DiffAddedLine, "diff_added_line", Git, (diff_added.line)),
    (DiffAddedWord, "diff_added_word", Git, (diff_added.word)),
    (DiffAddedHead, "diff_added_head", Git, (diff_added.head)),
    (DiffAddedEdge, "diff_added_edge", Git, (diff_added.edge)),
    (DiffAddedMark, "diff_added_mark", Git, (diff_added.mark)),
    (DiffDeletedLine, "diff_deleted_line", Git, (diff_deleted.line)),
    (DiffDeletedWord, "diff_deleted_word", Git, (diff_deleted.word)),
    (DiffDeletedHead, "diff_deleted_head", Git, (diff_deleted.head)),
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
    (SyntaxInterpolation, "syntax_interpolation", Syntax, (syntax_interpolation)),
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
    ;
    (StatusLockBg, "status_lock_bg", StatusBar, |d| d.color(ColorKey::Hover)),
    (StatusLockIcon, "status_lock_icon", StatusBar, |d| d.color(ColorKey::Text)),
    (StatusSelectedBg, "status_selected_bg", StatusBar, |d| d.color(ColorKey::SelectedInactive)),
    (StatusSelectedIcon, "status_selected_icon", StatusBar, |d| d.color(ColorKey::Text)),
    (StatusBg, "status_bg", StatusBar, |d| d.color(ColorKey::FrameBg)),
    (StatusHoverBg, "status_hover_bg", StatusBar, |d| d.color(ColorKey::Hover)),
    (StatusPressedBg, "status_pressed_bg", StatusBar, |d| d.color(ColorKey::SelectedInactive)),
    (StatusIcon, "status_icon", StatusBar, |d| d.color(ColorKey::TextMuted)),
    (StatusHoverIcon, "status_hover_icon", StatusBar, |d| d.color(ColorKey::Text)),
    (StatusText, "status_text", StatusBar, |d| d.color(ColorKey::TextMuted)),
    (StatusCurrentFile, "status_current_file", StatusBar, |d| d.color(ColorKey::Text)),
    (StatusSeparator, "status_separator", StatusBar, |d| d.color(ColorKey::TextDim)),
    (StatusBadgeBg, "status_badge_bg", StatusBar, |d| d.color(ColorKey::SelectedInactive)),
    (SyntaxVariable, "syntax_variable", Syntax, |d| d.color(ColorKey::SyntaxProperty)),
    (SyntaxType, "syntax_type", Syntax, |d| d.color(ColorKey::SyntaxBuiltin)),
    (SyntaxEscape, "syntax_escape", Syntax, |d| d.color(ColorKey::SyntaxNumber)),
    (SyntaxTag, "syntax_tag", Syntax, |d| d.color(ColorKey::SyntaxKeyword)),
    (SyntaxAttribute, "syntax_attribute", Syntax, |d| d.color(ColorKey::SyntaxProperty)),
    (SyntaxHeading, "syntax_heading", Syntax, |d| d.color(ColorKey::SyntaxDecorator)),
    (SyntaxEmphasis, "syntax_emphasis", Syntax, |d| d.color(ColorKey::SyntaxBuiltin)),
    (SyntaxStrong, "syntax_strong", Syntax, |d| d.color(ColorKey::SyntaxKeyword)),
    (SyntaxLink, "syntax_link", Syntax, |d| d.color(ColorKey::SyntaxFunction)),
    (SyntaxInserted, "syntax_inserted", Syntax, |d| d.color(ColorKey::SyntaxString)),
    (SyntaxDeleted, "syntax_deleted", Syntax, |d| d.color(ColorKey::Error)),
    (SyntaxWarning, "syntax_warning", Syntax, |d| d.color(ColorKey::Warning)),
    (SyntaxSeparator, "syntax_separator", Syntax, |d| d.color(ColorKey::TextDim)),
    (MarkdownBg, "markdown_bg", Markdown, |d| d.color(ColorKey::EditorBg)),
    (MarkdownText, "markdown_text", Markdown, |d| d.color(ColorKey::Text)),
    (SearchCurrentOutline, "search_current_outline", Editor, |_d| Color::hex(0xffff00)),
    (MarkdownSelection, "markdown_selection", Markdown, |d| d.color(ColorKey::Selection)),
    (MarkdownSearchMatch, "markdown_search_match", Markdown, |d| d.color(ColorKey::SearchMatch)),
    (MarkdownSearchCurrent, "markdown_search_current", Markdown, |d| d.color(ColorKey::SearchCurrent)),
    (MarkdownSearchOutline, "markdown_search_outline", Markdown, |d| d.color(ColorKey::SearchCurrentOutline)),
    (MarkdownCaret, "markdown_caret", Markdown, |d| d.color(ColorKey::Caret)),
    (MarkdownH1, "markdown_h1", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownH2, "markdown_h2", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownH3, "markdown_h3", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownH4, "markdown_h4", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownH5, "markdown_h5", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownH6, "markdown_h6", Markdown, |d| d.color(ColorKey::TextMuted)),
    (MarkdownHighlightBg, "markdown_highlight_bg", Markdown, |d| d.markdown().mark),
    (MarkdownHighlightText, "markdown_highlight_text", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownInlineCodeBg, "markdown_inline_code_bg", Markdown, |d| d.markdown().code_inline),
    (MarkdownInlineCodeText, "markdown_inline_code_text", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownCodeBlockBg, "markdown_code_block_bg", Markdown, |d| d.markdown().code_block),
    (MarkdownCodeLabel, "markdown_code_label", Markdown, |d| d.color(ColorKey::TextMuted)),
    (MarkdownCodeNumber, "markdown_code_number", Markdown, |d| d.markdown().code_number),
    (MarkdownCodeFence, "markdown_code_fence", Markdown, |d| d.color(ColorKey::TextMuted)),
    (MarkdownLink, "markdown_link", Markdown, |d| d.color(ColorKey::Accent)),
    (MarkdownFootnoteLink, "markdown_footnote_link", Markdown, |d| d.color(ColorKey::Accent)),
    (MarkdownFootnote, "markdown_footnote", Markdown, |d| d.color(ColorKey::TextMuted)),
    (MarkdownQuoteText, "markdown_quote_text", Markdown, |d| d.color(ColorKey::TextMuted)),
    (MarkdownQuoteLine, "markdown_quote_line", Markdown, |d| d.markdown().quote_line),
    (MarkdownRule, "markdown_rule", Markdown, |d| d.markdown().rule),
    (MarkdownListMarker, "markdown_list_marker", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownTableHeadBg, "markdown_table_head_bg", Markdown, |d| d.markdown().table_head),
    (MarkdownTableHeadText, "markdown_table_head_text", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownTableFrame, "markdown_table_frame", Markdown, |d| d.markdown().table_frame),
    (MarkdownTableLine, "markdown_table_line", Markdown, |d| d.markdown().table_line),
    (MarkdownAlertNote, "markdown_alert_note", Markdown, |d| d.markdown().alerts[0]),
    (MarkdownAlertTip, "markdown_alert_tip", Markdown, |d| d.markdown().alerts[1]),
    (MarkdownAlertImportant, "markdown_alert_important", Markdown, |d| d.markdown().alerts[2]),
    (MarkdownAlertWarning, "markdown_alert_warning", Markdown, |d| d.markdown().alerts[3]),
    (MarkdownAlertCaution, "markdown_alert_caution", Markdown, |d| d.markdown().alerts[4]),
    (MarkdownMath, "markdown_math", Markdown, |d| d.color(ColorKey::MarkdownText)),
    (MarkdownMathError, "markdown_math_error", Markdown, |d| d.markdown().math_error),
    (MarkdownTaskChecked, "markdown_task_checked", Markdown, |d| d.color(ColorKey::Accent)),
    (MarkdownTaskTick, "markdown_task_tick", Markdown, |d| d.color(ColorKey::TextOnAccent)),
    (MarkdownTaskBorder, "markdown_task_border", Markdown, |d| d.color(ColorKey::TextMuted).alpha(0.6)),
    (MermaidText, "mermaid_text", Mermaid, |d| d.diagram().text),
    (MermaidSoftText, "mermaid_soft_text", Mermaid, |d| d.diagram().soft_text),
    (MermaidFill, "mermaid_fill", Mermaid, |d| d.diagram().fill),
    (MermaidBorder, "mermaid_border", Mermaid, |d| d.diagram().border),
    (MermaidLine, "mermaid_line", Mermaid, |d| d.diagram().line),
    (MermaidLabelBg, "mermaid_label_bg", Mermaid, |d| d.diagram().label_bg),
    (MermaidGroupFill, "mermaid_group_fill", Mermaid, |d| d.diagram().group_fill),
    (MermaidGroupBorder, "mermaid_group_border", Mermaid, |d| d.diagram().group_border),
    (MermaidTitle, "mermaid_title", Mermaid, |d| d.diagram().title),
    (MermaidNoteFill, "mermaid_note_fill", Mermaid, |d| d.diagram().note_fill),
    (MermaidNoteBorder, "mermaid_note_border", Mermaid, |d| d.diagram().note_border),
    (MermaidHead, "mermaid_head", Mermaid, |d| d.diagram().head),
    (MermaidPieText, "mermaid_pie_text", Mermaid, |d| d.diagram().pie_text),
    (MermaidCritical, "mermaid_critical", Mermaid, |d| d.diagram().critical),
    (MermaidSeries1, "mermaid_series_1", Mermaid, |d| d.diagram().series[0]),
    (MermaidSeries2, "mermaid_series_2", Mermaid, |d| d.diagram().series[1]),
    (MermaidSeries3, "mermaid_series_3", Mermaid, |d| d.diagram().series[2]),
    (MermaidSeries4, "mermaid_series_4", Mermaid, |d| d.diagram().series[3]),
    (MermaidSeries5, "mermaid_series_5", Mermaid, |d| d.diagram().series[4]),
    (MermaidSeries6, "mermaid_series_6", Mermaid, |d| d.diagram().series[5]),
    (MermaidSeries7, "mermaid_series_7", Mermaid, |d| d.diagram().series[6]),
    (MermaidSeries8, "mermaid_series_8", Mermaid, |d| d.diagram().series[7]),
    (MermaidSeries9, "mermaid_series_9", Mermaid, |d| d.diagram().series[8]),
    (MermaidSeries10, "mermaid_series_10", Mermaid, |d| d.diagram().series[9]),
    (IconGrey, "icon_grey", Icons, |d| super::kinds::default_icon_color(super::kinds::GREY, d.palette.dark)),
    (IconDim, "icon_dim", Icons, |d| super::kinds::default_icon_color(super::kinds::DIM, d.palette.dark)),
    (IconShell, "icon_shell", Icons, |d| super::kinds::default_icon_color(super::kinds::SHELL, d.palette.dark)),
    (IconYellow, "icon_yellow", Icons, |d| super::kinds::default_icon_color(super::kinds::YELLOW, d.palette.dark)),
    (IconOrange, "icon_orange", Icons, |d| super::kinds::default_icon_color(super::kinds::ORANGE, d.palette.dark)),
    (IconBlue, "icon_blue", Icons, |d| super::kinds::default_icon_color(super::kinds::BLUE, d.palette.dark)),
    (IconPurple, "icon_purple", Icons, |d| super::kinds::default_icon_color(super::kinds::PURPLE, d.palette.dark)),
    (IconRed, "icon_red", Icons, |d| super::kinds::default_icon_color(super::kinds::RED, d.palette.dark)),
    (IconGreen, "icon_green", Icons, |d| super::kinds::default_icon_color(super::kinds::GREEN, d.palette.dark)),
    (IconTeal, "icon_teal", Icons, |d| super::kinds::default_icon_color(super::kinds::TEAL, d.palette.dark)),
    (IconPink, "icon_pink", Icons, |d| super::kinds::default_icon_color(super::kinds::PINK, d.palette.dark)),
    (IconDoc, "icon_doc", Icons, |d| super::kinds::default_icon_color(super::kinds::DOC, d.palette.dark)),
    (IconDocker, "icon_docker", Icons, |d| super::kinds::default_icon_color(super::kinds::DOCKER, d.palette.dark)),
    (IconGit, "icon_git", Icons, |d| super::kinds::default_icon_color(super::kinds::GIT, d.palette.dark)),
    (IconToml, "icon_toml", Icons, |d| super::kinds::default_icon_color(super::kinds::TOML, d.palette.dark)),
    (IconNpm, "icon_npm", Icons, |d| super::kinds::default_icon_color(super::kinds::NPM, d.palette.dark)),
    (IconRust, "icon_rust", Icons, |d| super::kinds::default_icon_color(super::kinds::RUST, d.palette.dark)),
    (IconGo, "icon_go", Icons, |d| super::kinds::default_icon_color(super::kinds::GO, d.palette.dark)),
    (IconReact, "icon_react", Icons, |d| super::kinds::default_icon_color(super::kinds::REACT, d.palette.dark)),
    (IconPython, "icon_python", Icons, |d| super::kinds::default_icon_color(super::kinds::PYTHON, d.palette.dark)),
    (IconSwift, "icon_swift", Icons, |d| super::kinds::default_icon_color(super::kinds::SWIFT, d.palette.dark)),
    (IconDart, "icon_dart", Icons, |d| super::kinds::default_icon_color(super::kinds::DART, d.palette.dark)),
    (IconJulia, "icon_julia", Icons, |d| super::kinds::default_icon_color(super::kinds::JULIA, d.palette.dark)),
    (IconC, "icon_c", Icons, |d| super::kinds::default_icon_color(super::kinds::C, d.palette.dark)),
    (IconDotnet, "icon_dotnet", Icons, |d| super::kinds::default_icon_color(super::kinds::DOTNET, d.palette.dark)),
    (IconProject, "icon_project", Icons, |d| super::kinds::default_icon_color(super::kinds::PROJECT, d.palette.dark)),
    (IconPlain, "icon_plain", Icons, |d| super::kinds::default_icon_color(super::kinds::PLAIN, d.palette.dark)),
    (IconJavaScript, "icon_javascript", Icons, |d| super::kinds::default_icon_color(super::kinds::JAVASCRIPT, d.palette.dark)),
    (IconTypeScript, "icon_typescript", Icons, |d| super::kinds::default_icon_color(super::kinds::TYPESCRIPT, d.palette.dark)),
    (IconJava, "icon_java", Icons, |d| super::kinds::default_icon_color(super::kinds::JAVA, d.palette.dark)),
    (IconPhp, "icon_php", Icons, |d| super::kinds::default_icon_color(super::kinds::PHP, d.palette.dark)),
    (IconLua, "icon_lua", Icons, |d| super::kinds::default_icon_color(super::kinds::LUA, d.palette.dark)),
    (IconArchive, "icon_archive", Icons, |d| super::kinds::default_icon_color(super::kinds::ARCHIVE, d.palette.dark)),
}

struct Defaults<'a> {
    palette: &'a Palette,
    saved: Option<&'a BTreeMap<String, u32>>,
}

impl Defaults<'_> {
    fn color(&self, key: ColorKey) -> Color {
        self.saved
            .and_then(|colors| colors.get(key.key()))
            .map(|&value| unpack_color(value))
            .or_else(|| key.override_color(self.palette))
            .unwrap_or_else(|| key.inherited(self))
    }

    fn markdown(&self) -> winc_typeset::Colors {
        winc_typeset::Colors::new(
            self.color(ColorKey::MarkdownText),
            self.color(ColorKey::TextMuted),
            self.color(ColorKey::Accent),
            self.palette.dark,
        )
    }

    fn diagram(&self) -> winc_typeset::DiagramColors {
        winc_typeset::DiagramColors::defaults(
            self.color(ColorKey::MarkdownText),
            self.color(ColorKey::MarkdownBg),
            self.color(ColorKey::Accent),
            self.palette.dark,
        )
    }
}

impl ColorKey {
    pub(super) const INHERITED_COUNT: usize = Self::ALL.len() - Self::FIRST_INHERITED;

    /// 此颜色有默认继承逻辑，主题可以只覆盖这一槽。
    pub fn is_inherited(self) -> bool {
        self as usize >= Self::FIRST_INHERITED
    }

    /// 读取当前槽的继承值，包括目标主题已自定义的基础色。
    pub fn default_color(self, palette: &Palette, saved: Option<&BTreeMap<String, u32>>) -> Color {
        self.inherited(&Defaults { palette, saved })
    }

    /// 只返回该槽的明确覆盖，供还需要考虑段落上下文的渲染使用。
    pub fn override_color(self, palette: &Palette) -> Option<Color> {
        let index = (self as usize).checked_sub(Self::FIRST_INHERITED)?;
        palette.color_overrides[index]
    }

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
    /// Markdown 预览与缩略图、图表查看器共用的页面底色。
    pub fn markdown_bg(&self) -> Color {
        ColorKey::MarkdownBg.get(self)
    }

    /// 合成预览正文、行内格式和 Mermaid 使用的颜色。
    pub fn markdown_colors(&self) -> winc_typeset::Colors {
        let mut colors = Defaults {
            palette: self,
            saved: None,
        }
        .markdown();
        colors.headings[0] = ColorKey::MarkdownH1.override_color(self);
        colors.headings[1] = ColorKey::MarkdownH2.override_color(self);
        colors.headings[2] = ColorKey::MarkdownH3.override_color(self);
        colors.headings[3] = ColorKey::MarkdownH4.override_color(self);
        colors.headings[4] = ColorKey::MarkdownH5.override_color(self);
        colors.headings[5] = ColorKey::MarkdownH6.override_color(self);
        if let Some(color) = ColorKey::MarkdownHighlightBg.override_color(self) {
            colors.mark = color;
        }
        colors.mark_text = ColorKey::MarkdownHighlightText.override_color(self);
        if let Some(color) = ColorKey::MarkdownInlineCodeBg.override_color(self) {
            colors.code_inline = color;
        }
        colors.code_inline_text = ColorKey::MarkdownInlineCodeText.override_color(self);
        if let Some(color) = ColorKey::MarkdownCodeBlockBg.override_color(self) {
            colors.code_block = color;
        }
        if let Some(color) = ColorKey::MarkdownCodeLabel.override_color(self) {
            colors.code_label = color;
        }
        if let Some(color) = ColorKey::MarkdownCodeNumber.override_color(self) {
            colors.code_number = color;
        }
        if let Some(color) = ColorKey::MarkdownCodeFence.override_color(self) {
            colors.code_fence = color;
        }
        if let Some(color) = ColorKey::MarkdownLink.override_color(self) {
            colors.link = color;
        }
        if let Some(color) = ColorKey::MarkdownFootnoteLink.override_color(self) {
            colors.footnote_link = color;
        }
        if let Some(color) = ColorKey::MarkdownFootnote.override_color(self) {
            colors.footnote = color;
        }
        if let Some(color) = ColorKey::MarkdownQuoteText.override_color(self) {
            colors.quote_text = color;
        }
        if let Some(color) = ColorKey::MarkdownQuoteLine.override_color(self) {
            colors.quote_line = color;
        }
        if let Some(color) = ColorKey::MarkdownRule.override_color(self) {
            colors.rule = color;
        }
        colors.list_marker = ColorKey::MarkdownListMarker.override_color(self);
        if let Some(color) = ColorKey::MarkdownTableHeadBg.override_color(self) {
            colors.table_head = color;
        }
        colors.table_head_text = ColorKey::MarkdownTableHeadText.override_color(self);
        if let Some(color) = ColorKey::MarkdownTableFrame.override_color(self) {
            colors.table_frame = color;
        }
        if let Some(color) = ColorKey::MarkdownTableLine.override_color(self) {
            colors.table_line = color;
        }
        if let Some(color) = ColorKey::MarkdownAlertNote.override_color(self) {
            colors.alerts[0] = color;
        }
        if let Some(color) = ColorKey::MarkdownAlertTip.override_color(self) {
            colors.alerts[1] = color;
        }
        if let Some(color) = ColorKey::MarkdownAlertImportant.override_color(self) {
            colors.alerts[2] = color;
        }
        if let Some(color) = ColorKey::MarkdownAlertWarning.override_color(self) {
            colors.alerts[3] = color;
        }
        if let Some(color) = ColorKey::MarkdownAlertCaution.override_color(self) {
            colors.alerts[4] = color;
        }
        colors.math = ColorKey::MarkdownMath.override_color(self);
        if let Some(color) = ColorKey::MarkdownMathError.override_color(self) {
            colors.math_error = color;
        }
        colors.diagram.text = ColorKey::MermaidText.override_color(self);
        colors.diagram.soft_text = ColorKey::MermaidSoftText.override_color(self);
        colors.diagram.fill = ColorKey::MermaidFill.override_color(self);
        colors.diagram.border = ColorKey::MermaidBorder.override_color(self);
        colors.diagram.line = ColorKey::MermaidLine.override_color(self);
        colors.diagram.label_bg = ColorKey::MermaidLabelBg.override_color(self);
        colors.diagram.group_fill = ColorKey::MermaidGroupFill.override_color(self);
        colors.diagram.group_border = ColorKey::MermaidGroupBorder.override_color(self);
        colors.diagram.title = ColorKey::MermaidTitle.override_color(self);
        colors.diagram.note_fill = ColorKey::MermaidNoteFill.override_color(self);
        colors.diagram.note_border = ColorKey::MermaidNoteBorder.override_color(self);
        colors.diagram.head = ColorKey::MermaidHead.override_color(self);
        colors.diagram.pie_text = ColorKey::MermaidPieText.override_color(self);
        colors.diagram.critical = ColorKey::MermaidCritical.override_color(self);
        colors.diagram.series[0] = ColorKey::MermaidSeries1.override_color(self);
        colors.diagram.series[1] = ColorKey::MermaidSeries2.override_color(self);
        colors.diagram.series[2] = ColorKey::MermaidSeries3.override_color(self);
        colors.diagram.series[3] = ColorKey::MermaidSeries4.override_color(self);
        colors.diagram.series[4] = ColorKey::MermaidSeries5.override_color(self);
        colors.diagram.series[5] = ColorKey::MermaidSeries6.override_color(self);
        colors.diagram.series[6] = ColorKey::MermaidSeries7.override_color(self);
        colors.diagram.series[7] = ColorKey::MermaidSeries8.override_color(self);
        colors.diagram.series[8] = ColorKey::MermaidSeries9.override_color(self);
        colors.diagram.series[9] = ColorKey::MermaidSeries10.override_color(self);
        colors
    }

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
#[cfg(test)]
pub fn palette_by_id(id: &str) -> Option<&'static Palette> {
    super::list::BuiltIn::by_id(id).map(|theme| theme.palette)
}
