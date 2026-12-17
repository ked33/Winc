//! Markdown 预览中复制选中的可见文字为纯文本。
//!
//! 只读预览已有预览选区（渲染文字）；可编辑预览的选区在源文档上，需要经排版结果的原文映射
//! 取出实际显示的字，隐藏的 Markdown 标记不进入剪贴板。复制不修改文档和选区。

use winc_editor::COPY_LIMIT;

use super::*;

impl App {
    /// 把当前 Markdown 预览选区对应的纯文本写入剪贴板，返回是否复制了。
    ///
    /// 没有选区、选区中没有可见文字或排版尚未完成时不覆盖剪贴板，让同一按键上的普通「复制」
    /// 接着处理；复制成功或超过上限时返回 `true`。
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
