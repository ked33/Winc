//! 预览插入表格：复用表单对话框，确认前不修改文档，确认后一次修改即可撤销。

use std::ops::Range;

use winc_core::Selection;
use winc_editor::DocumentId;
use winc_i18n::t;
use winc_preview::markdown::paragraph;

use super::App;
use crate::app::TextField;
use crate::app::git::form::{FormDialog, FormKind, FormPlan};
use crate::app::preview::line_text;
use crate::layout::DialogPart;

/// 打开尺寸对话框时的插入位置；异步编辑或切换文档后不能插入到另一处。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableInsert {
    doc: DocumentId,
    revision: u64,
    selection: Selection,
    slash: Option<Range<usize>>,
}

impl TableInsert {
    fn current(&self, app: &App) -> bool {
        app.markdown_live()
            && app.editor.active().is_some_and(|doc| {
                doc.id == self.doc
                    && doc.revision == self.revision
                    && doc.selection == self.selection
                    && doc.extra_selections().is_empty()
                    && doc.readonly_reason().is_none()
            })
    }
}

/// 不构造表格即可检查输入；只接受 ASCII 正整数，拒绝负号、小数及溢出。
fn dimensions(dialog: &FormDialog) -> Option<(usize, usize)> {
    let number = |text: &str| {
        let text = text.trim();
        (!text.is_empty() && text.bytes().all(|c| c.is_ascii_digit()))
            .then(|| text.parse::<usize>().ok())
            .flatten()
    };
    let rows = number(dialog.name.text())?;
    let columns = number(dialog.second.text())?;
    ((1..=paragraph::MAX_TABLE_ROWS).contains(&rows)
        && (1..=paragraph::MAX_TABLE_COLUMNS).contains(&columns)
        && rows.checked_mul(columns)? <= paragraph::MAX_TABLE_CELLS)
        .then_some((rows, columns))
}

impl App {
    /// 打开表格尺寸对话框；`slash` 只在确认时移除，用字符范围记录原触发文本。
    pub(in crate::app) fn open_markdown_table_dialog(&mut self, slash: Option<Range<usize>>) {
        if self.overlays.form_dialog.is_some() || !self.markdown_live() {
            return;
        }
        self.parse_markdown_inline();
        if self.live_leaf().is_some_and(|leaf| !leaf.prose) {
            return;
        }
        let Some(doc) = self.editor.active() else {
            return;
        };
        if !doc.extra_selections().is_empty() || doc.readonly_reason().is_some() {
            return;
        }
        let form = TableInsert {
            doc: doc.id,
            revision: doc.revision,
            selection: doc.selection,
            slash,
        };
        let mut rows = TextField::with_filter(|c| c.is_ascii_digit());
        rows.set_text("2");
        self.show_form_dialog(FormKind::MarkdownTable(form), rows, DialogPart::Branch);
        if let Some(dialog) = &mut self.overlays.form_dialog {
            dialog.second = TextField::with_filter(|c| c.is_ascii_digit());
            dialog.second.set_text("2");
        }
    }

    /// 数字或原文位置无效时禁用确认，并使用现有表单错误提示。
    pub(in crate::app) fn markdown_table_plan(
        &self,
        dialog: &FormDialog,
        form: &TableInsert,
    ) -> FormPlan {
        let problem = if !form.current(self) {
            Some(t!("preview-table-insert-stale").to_owned())
        } else if dimensions(dialog).is_none() {
            Some(t!("preview-table-insert-invalid").to_owned())
        } else {
            None
        };
        FormPlan {
            enabled: problem.is_none(),
            problem,
            problem_in: None,
            confirm: t!("preview-table-insert-confirm"),
            base: String::new(),
            base_enabled: false,
            dir: None,
        }
    }

    /// 再次验证位置和尺寸后关闭对话框，并把触发文本与表格作为一个编辑事务替换。
    pub(in crate::app) fn submit_markdown_table(&mut self) {
        let Some(dialog) = &self.overlays.form_dialog else {
            return;
        };
        let FormKind::MarkdownTable(form) = &dialog.kind else {
            return;
        };
        if !form.current(self) {
            return;
        }
        let Some((rows, columns)) = dimensions(dialog) else {
            return;
        };
        let slash = form.slash.clone();
        self.close_form_dialog();
        self.insert_markdown_table(rows, columns, slash);
    }

    /// 插入已确认的表格；源码默认插入和预览确认共用，斜杠触发不产生额外删除事务。
    pub(super) fn insert_markdown_table(
        &mut self,
        rows: usize,
        columns: usize,
        slash: Option<Range<usize>>,
    ) {
        let Some((first, _, _)) = self.selected_lines() else {
            return;
        };
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            return;
        };
        let mut content = line_text(rope, first);
        if let Some(range) = slash {
            let line_start = rope.line_to_byte(first);
            if range.start > range.end
                || range.end > rope.len_chars()
                || rope.char_to_line(range.start) != first
                || rope.char_to_line(range.end) != first
            {
                return;
            }
            let from = rope.char_to_byte(range.start) - line_start;
            let to = rope.char_to_byte(range.end) - line_start;
            if to > content.len() {
                return;
            }
            content.replace_range(from..to, "");
        }
        let Some((table, at)) = paragraph::table_size(rows, columns) else {
            return;
        };
        if content.trim().is_empty() {
            self.replace_lines(first, first, &table, at..at);
        } else {
            let at = content.len() + 2 + at;
            let text = format!("{content}\n\n{table}");
            self.replace_lines(first, first, &text, at..at);
        }
    }
}
