//! Markdown 排版颜色。未覆盖的槽沿用段落上下文或当前主题的默认值。

use winc_preview::markdown::Alert;
use winc_render::Color;

use crate::DiagramOverrides;

/// Markdown 排版所用的颜色。
#[derive(Clone, Copy)]
pub struct Colors {
    /// 正文的默认文字颜色。
    pub text: Color,
    /// 预览中使用的次要文字颜色。
    pub muted: Color,
    /// 六级标题的独立字色，未指定时继承标题所在块的颜色。
    pub headings: [Option<Color>; 6],
    /// 链接文字颜色。
    pub link: Color,
    /// 正文脚注编号的颜色。
    pub footnote_link: Color,
    /// 脚注说明及其编号颜色。
    pub footnote: Color,
    /// 普通引用的正文颜色。
    pub quote_text: Color,
    /// 普通引用的竖线颜色。
    pub quote_line: Color,
    /// 水平分割线颜色，包括光标所在的分割线。
    pub rule: Color,
    /// 原文编辑区与图形之间的分隔线。
    pub border: Color,
    /// 行内代码底色。
    pub code_inline: Color,
    /// 行内代码的独立字色。
    pub code_inline_text: Option<Color>,
    /// 代码块及其原文编辑框的底色。
    pub code_block: Color,
    /// 代码语言名称的字色。
    pub code_label: Color,
    /// 代码行号的字色。
    pub code_number: Color,
    /// 编辑时显示的代码围栏标记颜色。
    pub code_fence: Color,
    /// 行内高亮的底色。
    pub mark: Color,
    /// 行内高亮的独立字色。
    pub mark_text: Option<Color>,
    /// 表格表头底色。
    pub table_head: Color,
    /// 表头的独立字色。
    pub table_head_text: Option<Color>,
    /// 表格外框颜色。
    pub table_frame: Color,
    /// 表格行列分隔线的颜色。
    pub table_line: Color,
    /// 提示块标题与竖线颜色，按 Note、Tip、Important、Warning、Caution 排列。
    pub alerts: [Color; 5],
    /// 行内和独立公式的默认字色，公式可自己指定颜色。
    pub math: Option<Color>,
    /// 无法识别的公式命令的文字颜色。
    pub math_error: Color,
    /// 无序列表圆点和有序列表序号的独立颜色。
    pub list_marker: Option<Color>,
    /// Mermaid 对其继承颜色和内置色板的覆盖。
    pub diagram: DiagramOverrides,
}

impl Colors {
    /// 使用当前主题的正文色、次要文字和强调色生成默认颜色。
    pub fn new(text: Color, muted: Color, accent: Color, dark: bool) -> Self {
        let border = text.alpha(if dark { 0.2 } else { 0.16 });
        let alerts = [
            (0x0969da, 0x4493f8),
            (0x1a7f37, 0x3fb950),
            (0x8250df, 0xab7df8),
            (0x9a6700, 0xd29922),
            (0xd1242f, 0xf85149),
        ];
        Self {
            text,
            muted,
            headings: [None; 6],
            link: accent,
            footnote_link: accent,
            footnote: muted,
            quote_text: muted,
            quote_line: border,
            rule: border,
            border,
            code_inline: text.alpha(if dark { 0.12 } else { 0.08 }),
            code_inline_text: None,
            code_block: text.alpha(if dark { 0.05 } else { 0.04 }),
            code_label: muted,
            code_number: muted.alpha(muted.a * 0.6),
            code_fence: muted,
            mark: if dark {
                Color::hex(0xbb8009).alpha(0.3)
            } else {
                Color::hex(0xfff8c5)
            },
            mark_text: None,
            table_head: text.alpha(if dark { 0.06 } else { 0.04 }),
            table_head_text: None,
            table_frame: text.alpha(if dark { 0.14 } else { 0.11 }),
            table_line: text.alpha(if dark { 0.09 } else { 0.07 }),
            alerts: alerts.map(|(light, night)| Color::hex(if dark { night } else { light })),
            math: None,
            math_error: Color::hex(if dark { 0xff7b72 } else { 0xcf222e }),
            list_marker: None,
            diagram: DiagramOverrides::default(),
        }
    }

    /// 读取对应提示块的竖线和标题颜色。
    pub(crate) fn alert(&self, alert: Alert) -> Color {
        self.alerts[match alert {
            Alert::Note => 0,
            Alert::Tip => 1,
            Alert::Important => 2,
            Alert::Warning => 3,
            Alert::Caution => 4,
        }]
    }
}
