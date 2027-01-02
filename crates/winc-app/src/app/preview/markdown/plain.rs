//! Markdown 预览中复制选中的可见文字，以及与其对应的富文本和 Markdown 原文。
//!
//! 只读预览已有预览选区（渲染文字）；可编辑预览的选区在源文档上，需要经排版结果的原文映射
//! 取出实际显示的字，隐藏的 Markdown 标记不进入剪贴板。复制不修改文档和选区。

use winc_editor::COPY_LIMIT;

use super::*;

mod fragment;

impl App {
    /// 普通复制。无选区时沿用整行复制，显式选择代码块内容时沿用代码框的复制语义。
    pub(in crate::app) fn copy_markdown_rich(&mut self) -> bool {
        let live = self.markdown_live();
        if !live && !self.markdown_focused() {
            return false;
        }
        if live {
            let Some(doc) = self.editor.active() else {
                return false;
            };
            if doc.has_cursors() {
                return self.copy_markdown_plain();
            }
            if doc.selection.is_empty() || self.live_selected_code().is_some() {
                return false;
            }
            self.parse_markdown_inline();
        }
        let Some(part) = self.markdown_fragment(live) else {
            if !live
                && let Some(text) = self.markdown_selected_text()
                && let Some(html) = self.markdown_selected_html()
            {
                if self.clipboard.set_rich(text, html, None) {
                    self.forget_remote_copy();
                    self.flash(t!("editor-selection-copied"));
                }
                return true;
            }
            // 排版或原文映射尚未就绪时，不把原始标记作为普通复制的替代文本。
            self.copy_markdown_plain();
            return true;
        };
        if self.clipboard.set_rich(part.plain, part.html, part.source) {
            self.forget_remote_copy();
            self.flash(t!("editor-selection-copied"));
        }
        true
    }

    fn markdown_fragment(&self, live: bool) -> Option<fragment::Fragment> {
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id)
            || md.checked != Some(doc.revision)
            || doc.preview_kind() != Some(PreviewKind::Markdown)
        {
            return None;
        }
        let parsed = md.parsed.as_ref()?;
        let rope = doc.text().rope()?;
        let bytes = if live {
            if doc.has_cursors() || doc.selection.to() > rope.len_chars() {
                return None;
            }
            rope.char_to_byte(doc.selection.from())..rope.char_to_byte(doc.selection.to())
        } else {
            let (a, b) = md.selection?;
            let laid = md.layout.as_ref()?;
            if !self.markdown_selection_ready() || laid.ranges != parsed.ranges {
                return None;
            }
            laid.selected_bytes(a.min(b)..a.max(b))?
        };
        let mut part = fragment::fragment(parsed, rope, bytes)?;
        if !live {
            // 只读预览可能有目录、折叠内容或生成的文字。偏移不能精确对应时绝不扩大选区。
            let text = self.markdown_selected_text()?;
            let visible = |c: &char| !c.is_whitespace();
            if !text
                .chars()
                .filter(visible)
                .eq(part.plain.chars().filter(visible))
            {
                return None;
            }
            part.plain = text;
        }
        Some(part)
    }

    /// 「复制为 Markdown」也只取选中的文字。局部选区用裁剪后的 HTML 补齐行内标记。
    pub(crate) fn markdown_selected_source(&self) -> Option<String> {
        let part = self.markdown_fragment(self.markdown_live())?;
        if let Some((source, _)) = part.source {
            return Some(source);
        }
        let converted = markdown::from_html::from_html(&part.html);
        Some(if converted.rich {
            converted.text.trim_end_matches('\n').to_owned()
        } else {
            part.plain
        })
    }

    /// 把当前 Markdown 预览选区对应的纯文本写入剪贴板，返回是否复制了。
    ///
    /// 没有选区、选区中没有可见文字或排版尚未完成时不覆盖剪贴板。
    pub(in crate::app) fn copy_markdown_plain(&mut self) -> bool {
        if self.markdown_focused() {
            let Some(text) = self.markdown_selected_text() else {
                if !self.markdown_selection_ready() {
                    self.request_markdown_full_layout();
                }
                return false;
            };
            self.set_clipboard(text, false);
            self.flash(t!("editor-selection-copied"));
            return true;
        }
        if !self.markdown_live() {
            return false;
        }
        if !self.markdown_selection_ready() {
            self.request_markdown_full_layout();
            return false;
        }
        let mut too_large = false;
        let content = {
            let Some(doc) = self.editor.active() else {
                return false;
            };
            let Some(rope) = doc.text().rope() else {
                return false;
            };
            let Some(laid) = self.preview.markdown.layout.as_ref() else {
                return false;
            };
            let ending = doc.line_ending.as_str();
            let mut copied = 0usize;
            let mut parts = Vec::new();
            let (selections, _) = doc.selections();
            for selection in selections {
                if selection.is_empty() {
                    continue;
                }
                let Some(part) = laid.plain_text(rope, selection) else {
                    continue;
                };
                copied += part.len();
                if !parts.is_empty() {
                    copied += ending.len();
                }
                if copied as u64 > COPY_LIMIT {
                    too_large = true;
                    break;
                }
                parts.push(part);
            }
            (!parts.is_empty()).then(|| parts.join(ending))
        };
        if too_large {
            self.flash(t!(
                "editor-selection-too-large-to-copy",
                size = COPY_LIMIT >> 20
            ));
            return true;
        }
        let Some(text) = content else {
            return false;
        };
        self.set_clipboard(text, false);
        self.flash(t!("editor-selection-copied"));
        true
    }
}
