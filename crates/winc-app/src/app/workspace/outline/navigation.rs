//! Markdown 大纲标题定位：一次跳转到视口顶部，文末只补此次定位所需的空间。
//!
//! 内容、选区、标签或显示模式变化后撤销；用户滚动后不再自动对齐。仍停在标题顶部时，图片加载
//! 或分帧排版改变前文高度，只随标题保持原位置，避免分栏同步把它拉回视口中间。

use winc_core::Selection;
use winc_editor::PreviewMode;

use super::*;
use crate::app::preview::markdown::laid::Laid;

/// 当前 Markdown 大纲定位；不写入会话，也不改变其他文档的滚动范围。
pub(super) struct HeadingJump {
    doc: DocumentId,
    revision: u64,
    selection: Selection,
    line: usize,
    mode: PreviewMode,
    /// 首次排版后还没有对齐。
    pending: bool,
    /// 上次已对齐的预览位置；用户滚动后清除，随后重排不再强制跳回标题。
    top: Option<f32>,
}

impl App {
    /// 只在定位的文档、版本、选区和显示模式均未改变时使用文末扩展。
    fn outline_heading(&self) -> Option<&HeadingJump> {
        let jump = self.panels.outline.heading_jump.as_ref()?;
        let doc = self.editor.active()?;
        (doc.id == jump.doc
            && doc.revision == jump.revision
            && doc.selection == jump.selection
            && doc.preview_mode() == jump.mode)
            .then_some(jump)
    }

    /// 失效状态真正删除，切回旧标签或撤销后不会重新激活此前的定位。
    pub(super) fn sync_outline_heading(&mut self) {
        if self.outline_heading().is_none() {
            self.panels.outline.heading_jump = None;
        }
    }

    /// 保留符号跳转的名字选择、源码折叠展开，只把 Markdown 标题改为顶部定位。
    pub(super) fn jump_to_outline_heading(&mut self, line: usize, col: usize, len: usize) {
        self.set_focus(Focus::Editor);
        self.when_loaded(move |app| {
            app.go_to(line, col, len);
            let Some(doc) = app.editor.active() else {
                return;
            };
            let row = doc.row_of(line) as f64;
            let mode = doc.preview_mode();
            app.panels.outline.heading_jump = Some(HeadingJump {
                doc: doc.id,
                revision: doc.revision,
                selection: doc.selection,
                line,
                mode,
                pending: mode != PreviewMode::Source,
                top: None,
            });
            // 原有 go_to 会启动三分之一屏的跳转过渡，取消后再写入精确标题行。
            app.scroll.glide = None;
            app.scroll.wheel.glide = None;
            app.scroll.fling = None;
            app.set_active_scroll(row);
            app.request_redraw();
        });
    }

    /// 源码标题对应的显示行；滚动上限、滚动条和缩略图共用。
    pub(in crate::app) fn outline_heading_row(&self) -> Option<f64> {
        let jump = self.outline_heading()?;
        Some(self.editor.active()?.row_of(jump.line) as f64)
    }

    /// 标题的内容坐标，包含文档上边留白；直接作为滚动位置时标题恰好位于视口上沿。
    pub(crate) fn outline_heading_top(&self, laid: &Laid) -> Option<f32> {
        let jump = self.outline_heading()?;
        let block = laid.lines.binary_search(&jump.line).ok()?;
        Some(laid.pad + laid.tops[block])
    }

    /// 解析完成、排版之前处理折叠，并判断本帧是否仍应保持本次定位。
    pub(crate) fn prepare_outline_heading(&mut self) -> bool {
        // 后台窗格临时换入自己的文档，不能使前台的大纲定位失效。
        if self.panes.drawing_background {
            return false;
        }
        self.sync_outline_heading();
        let Some(jump) = self.outline_heading() else {
            return false;
        };
        let (pending, line) = (jump.pending, jump.line);
        // 绘制时滚动位置会对齐到逻辑像素，允许最多半像素的舍入误差。
        let held = jump.top.is_some_and(|top| {
            (self.preview.markdown.scroll() - top).abs() <= 0.5
                && self.editor.active().is_some_and(|doc| {
                    ((doc.scroll_line - doc.row_of(line) as f64)
                        * f64::from(self.fonts.line_height))
                    .abs()
                        <= 0.5
                })
        });
        if !pending && !held {
            if let Some(jump) = &mut self.panels.outline.heading_jump {
                jump.top = None;
            }
            return false;
        }
        if pending {
            let key = self.preview.markdown.parsed.as_ref().and_then(|parsed| {
                let block = parsed.lines.binary_search(&line).ok()?;
                parsed.heading_keys().into_iter().nth(block).flatten()
            });
            if let Some(key) = key {
                self.unfold_to_anchor(&key);
            }
        }
        true
    }

    /// 光标跟随和分栏同步都处理完后对齐；只在首次定位或此前仍停在标题上时执行。
    pub(crate) fn align_outline_heading(&mut self, align: bool) {
        if !align {
            return;
        }
        let top = self
            .preview
            .markdown
            .layout
            .as_ref()
            .and_then(|laid| self.outline_heading_top(laid));
        let Some(top) = top else {
            return;
        };
        // 待跳转锚点可能反向同步了源码，恢复源码的标题行再更新分栏同步基准。
        if let Some(row) = self.outline_heading_row() {
            self.set_active_scroll(row);
        }
        self.align_markdown_heading(top);
        if let Some(jump) = &mut self.panels.outline.heading_jump {
            jump.pending = false;
            jump.top = Some(top);
        }
    }
}
