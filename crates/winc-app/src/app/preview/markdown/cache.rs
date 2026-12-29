//! 打开标签的预览缓存：只保存可复用的数据，不保存图片像素、后台队列或交互动画。

use super::*;
use winc_preview::markdown::Block;

/// 同一窗口的各窗格共用后台标签缓存；不随窗格焦点交换，不写入磁盘。
#[derive(Default)]
pub(crate) struct PreviewCache {
    entries: HashMap<DocumentId, Entry>,
}

struct Entry {
    revision: u64,
    path: Option<PathBuf>,
    parsed: Arc<Markdown>,
    cost: Option<std::time::Duration>,
    height: f32,
    layout: Option<laid::Laid>,
    memo: laid::Memo,
    minimap: minimap::Minimap,
    folds: HashSet<String>,
    toggled: HashSet<u64>,
}

impl PreviewCache {
    pub(in crate::app) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(in crate::app) fn forget(&mut self, id: DocumentId) {
        self.entries.remove(&id);
    }

    /// 字体、主题等改变后仍可复用解析，含旧度量或颜色的数据全部释放。
    pub(in crate::app) fn clear_layouts(&mut self) {
        for entry in self.entries.values_mut() {
            entry.clear_layout();
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(in crate::app) fn contains(&self, id: DocumentId) -> bool {
        self.entries.contains_key(&id)
    }
}

impl Entry {
    fn clear_layout(&mut self) {
        self.layout = None;
        self.memo = Default::default();
        self.minimap.clear();
    }

    fn take(md: &mut MarkdownPreview, doc: &winc_editor::Document) -> Option<Self> {
        if !eligible(doc) || md.checked != Some(doc.revision) {
            return None;
        }
        let parsed = md.parsed.take()?;
        // 全文尚未排完时也保留已完成的块；trim_for_cache 释放续排工作和占位草稿，
        // 只留下稳定槽位及待办，恢复后继续补齐，而不是重做已经完成的排版。
        let mut layout = md.layout.take().filter(|laid| {
            laid.source == md.parse_serial && !md.refold && md.toggled_now.is_none()
        });
        if let Some(laid) = &mut layout {
            laid.trim_for_cache(&mut md.memo);
            // 未完成布局的摘要可能包含已释放草稿；恢复时从保留的完整块重新建立。
            if laid.incomplete() {
                md.minimap.clear();
            }
        }
        let (memo, minimap) = if layout.is_some() {
            (
                std::mem::take(&mut md.memo),
                std::mem::take(&mut md.minimap),
            )
        } else {
            (Default::default(), Default::default())
        };
        Some(Self {
            revision: doc.revision,
            path: doc.path.clone(),
            parsed,
            cost: md.cost,
            height: md.height,
            layout,
            memo,
            minimap,
            folds: md.folds.get(&doc.id).cloned().unwrap_or_default(),
            toggled: md.toggled.clone(),
        })
    }

    fn restore(mut self, md: &mut MarkdownPreview) {
        let folds = md.doc.and_then(|id| md.folds.get(&id));
        let same_folds = folds.map_or(self.folds.is_empty(), |folds| folds == &self.folds);
        if !same_folds || md.toggled != self.toggled {
            self.clear_layout();
        }
        md.options = self.parsed.options();
        md.checked = Some(self.revision);
        md.cost = self.cost;
        if let Some(laid) = &mut self.layout {
            laid.source = md.parse_serial;
            // reset 已清图片槽位并换代；旧任务不再能向当前预览交付结果。
            laid::rebind_memo_images(&mut self.memo, laid.key, md.images_version);
            laid.key.images = md.images_version;
            self.minimap.rebind_images(md.images_version);
            // Failed 图片没有绘制项，必须从解析结构找依赖，不能只查 LaidBlock 的图片索引。
            let images: Vec<_> = self
                .parsed
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(i, block)| has_images(block).then_some(i))
                .collect();
            laid.reload_image_blocks(&images);
            md.catch_up.pending = laid.pending();
            md.height = self.height;
        }
        md.parsed = Some(self.parsed);
        md.layout = self.layout;
        md.memo = self.memo;
        md.minimap = self.minimap;
    }
}

/// 转换阅读、LaTeX 和图片标签仍沿用各自生命周期。
fn eligible(doc: &winc_editor::Document) -> bool {
    doc.preview_kind() == Some(PreviewKind::Markdown)
        && !doc.terminal
        && doc.picture.is_none()
        && doc.reading.is_none()
        && doc.unsupported.is_none()
        && doc.table.is_none()
        && doc.diff.is_none()
        && doc.log.is_none()
        && doc.hex.is_none()
}

fn has_images(block: &Block) -> bool {
    match block {
        Block::Paragraph(inline) | Block::Heading(_, inline) => !inline.images.is_empty(),
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) => blocks.iter().any(has_images),
        Block::List(_, items) => items.iter().any(|item| item.blocks.iter().any(has_images)),
        Block::Table(_, rows, _) => rows.iter().flatten().any(|cell| !cell.images.is_empty()),
        Block::Details {
            summary, blocks, ..
        } => !summary.images.is_empty() || blocks.iter().any(has_images),
        Block::Code { .. } | Block::Math(..) | Block::Rule(_) => false,
    }
}

impl App {
    /// 关闭开关立即释放后台缓存；前台仍保留正常绘制所需的数据。
    pub(crate) fn sync_markdown_preview_cache(&mut self) {
        if self.config.markdown_keep_preview_cache == Some(false) {
            self.preview.markdown_cache.clear();
        }
    }

    pub(super) fn switch_markdown_document(&mut self, next: Option<DocumentId>) {
        let keep = self.config.markdown_keep_preview_cache != Some(false);
        let md = &mut self.preview.markdown;
        // 在移走 Laid 之前捕获阅读锚点；reset 仍负责清理其他临时状态。
        md.leave_place();
        if keep {
            if let Some(doc) = md
                .doc
                .and_then(|id| self.editor.documents.iter().find(|d| d.id == id))
                && let Some(entry) = Entry::take(md, doc)
            {
                self.preview.markdown_cache.entries.insert(doc.id, entry);
            }
        } else {
            self.preview.markdown_cache.clear();
        }
        // 源码模式会卸下预览。选区仍属于活动文档，独立于是否缓存排版；
        // 只在同一标签的模式往返时保留，切换文档仍清空全部交互状态。
        let list = self
            .editor
            .active()
            .filter(|doc| next.or(md.doc) == Some(doc.id))
            .and_then(|doc| md.list_scope_for(doc));
        md.reset(next);
        md.scoped_selection = list;
        let mut outcome = if keep { "miss" } else { "disabled" };
        if keep
            && let Some(doc) = next.and_then(|id| self.editor.documents.iter().find(|d| d.id == id))
            && let Some(entry) = self.preview.markdown_cache.entries.remove(&doc.id)
            && eligible(doc)
            && entry.revision == doc.revision
            && entry.path == doc.path
        {
            entry.restore(md);
            outcome = "hit";
        }
        if next.is_some()
            && let Some(diagnostics) = &mut md.diagnostics
        {
            diagnostics.preview_cache(
                outcome,
                md.layout.is_some(),
                self.preview.markdown_cache.entries.len(),
            );
        }
        self.clear_markdown_toc();
    }
}

#[cfg(test)]
mod tests;
