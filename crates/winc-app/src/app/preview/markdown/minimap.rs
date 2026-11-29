//! 预览结构概览：有界的块摘要与固定分辨率场景缓存，不绘制文字或解码图片。

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use winc_render::Rect;
use winc_typeset::{Item, LaidBlock};

use super::laid::Key;
use crate::app::{App, Drag, ScrollTarget};

const COLUMNS: usize = 48;
const ROWS: usize = 512;
const BLOCKS_MAX: usize = 4096;
const MARKS_MAX: usize = 16384;
const BLOCK_MARKS: usize = 64;

/// 概览中的语义类别，不依赖配色；主题切换只重新着色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Code,
    Table,
    Image,
}

impl Kind {
    /// 远处块已释放细节时仍保留代码、表格或图片的语义颜色。
    pub(crate) fn of(block: &winc_preview::markdown::Block) -> Self {
        use winc_preview::markdown::Block;
        match block {
            Block::Code { .. } => Self::Code,
            Block::Table(..) => Self::Table,
            Block::Paragraph(inline) if !inline.images.is_empty() => Self::Image,
            _ => Self::Text,
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::Text => 0,
            Self::Code => 1,
            Self::Table => 2,
            Self::Image => 3,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Mark {
    pub(crate) rect: Rect,
    pub(crate) kind: Kind,
}

pub(crate) enum Summary {
    Kept(Arc<[Mark]>),
    Simple(Mark),
}

impl Summary {
    fn marks(&self) -> &[Mark] {
        match self {
            Self::Kept(marks) => marks,
            Self::Simple(mark) => std::slice::from_ref(mark),
        }
    }
}

struct Cached {
    block: Weak<LaidBlock>,
    height: f32,
    marks: Arc<[Mark]>,
    generation: u64,
}

/// 当前文档的缓存。只在重排时更新摘要和场景，滚动只读取已压缩的场景。
#[derive(Default)]
pub(crate) struct Minimap {
    key: Option<Key>,
    cached: HashMap<u64, Cached>,
    marks: usize,
    generation: u64,
    scene: Vec<Mark>,
    /// 已合成场景的次数；也可用于回归检查滚动没有重新扫描整篇。
    pub(crate) revision: u64,
}

impl Minimap {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn begin(&mut self, key: Key) {
        if self.key != Some(key) {
            self.cached.clear();
            self.marks = 0;
            self.key = Some(key);
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// 在远处块释放绘制项之前抽取摘要；最多查看 128 项，不扫描大表格的全部文字。
    pub(crate) fn summarize(&mut self, hash: u64, block: &Arc<LaidBlock>, kind: Kind) -> Summary {
        if let Some(kept) = self.cached.get_mut(&hash)
            && kept.height == block.height
            && (block.is_shed() || kept.block.ptr_eq(&Arc::downgrade(block)))
        {
            kept.generation = self.generation;
            return Summary::Kept(Arc::clone(&kept.marks));
        }
        let fallback = || {
            Summary::Simple(Mark {
                rect: Rect::new(
                    0.0,
                    0.0,
                    self.key.map_or(1.0, |key| key.width) * 0.72,
                    block.height,
                ),
                kind,
            })
        };
        if self.cached.len() >= BLOCKS_MAX || self.marks >= MARKS_MAX || block.is_shed() {
            return fallback();
        }
        let mut marks = Vec::new();
        let count = block.items.len();
        let stride = count.div_ceil(BLOCK_MARKS * 2).max(1);
        for item in block.items.iter().step_by(stride) {
            let mark = match item {
                Item::Text {
                    x,
                    baseline,
                    size,
                    span,
                    text,
                    ..
                } if !text.is_empty() => {
                    // 概览只需近似行长；不重复排字或逐个累加很长的字宽数组。
                    let chars = span
                        .as_ref()
                        .map_or_else(|| text.len().min(100), |s| s.advances.len());
                    Mark {
                        rect: Rect::new(
                            *x,
                            baseline - size * 0.8,
                            chars as f32 * size * 0.55,
                            size * 0.6,
                        ),
                        kind: Kind::Text,
                    }
                }
                Item::Code { rect, .. } => Mark {
                    rect: *rect,
                    kind: Kind::Code,
                },
                Item::Table { rect, .. } => Mark {
                    rect: *rect,
                    kind: Kind::Table,
                },
                Item::Image { rect, .. } => Mark {
                    rect: *rect,
                    kind: Kind::Image,
                },
                _ => continue,
            };
            if mark.rect.w > 0.0 && mark.rect.h > 0.0 {
                marks.push(mark);
            }
            if marks.len() == BLOCK_MARKS {
                break;
            }
        }
        if marks.is_empty() && block.height > 0.0 {
            return fallback();
        }
        let marks: Arc<[Mark]> = marks.into();
        if self.marks + marks.len() <= MARKS_MAX {
            if let Some(old) = self.cached.remove(&hash) {
                self.marks -= old.marks.len();
            }
            self.marks += marks.len();
            self.cached.insert(
                hash,
                Cached {
                    block: Arc::downgrade(block),
                    height: block.height,
                    marks: Arc::clone(&marks),
                    generation: self.generation,
                },
            );
        }
        Summary::Kept(marks)
    }

    /// 合成 48×512 的结构栅格，每行每类只保留一个范围，最终绘制不超过 2048 个小矩形。
    pub(crate) fn finish(&mut self, blocks: Vec<(f32, Summary)>, width: f32, height: f32) {
        let mut grid = vec![[None::<(usize, usize)>; 4]; ROWS];
        for (top, marks) in blocks {
            for mark in marks.marks() {
                let rect = mark.rect;
                let left = (rect.x / width.max(1.0) * COLUMNS as f32)
                    .floor()
                    .clamp(0.0, COLUMNS as f32) as usize;
                let right = (rect.right() / width.max(1.0) * COLUMNS as f32)
                    .ceil()
                    .clamp(0.0, COLUMNS as f32) as usize;
                let first = ((top + rect.y) / height.max(1.0) * ROWS as f32)
                    .floor()
                    .clamp(0.0, ROWS as f32) as usize;
                let end = ((top + rect.bottom()) / height.max(1.0) * ROWS as f32)
                    .ceil()
                    .clamp(0.0, ROWS as f32) as usize;
                if left >= right {
                    continue;
                }
                for row in &mut grid[first..end] {
                    let range = &mut row[mark.kind.slot()];
                    *range =
                        Some(range.map_or((left, right), |(a, b)| (a.min(left), b.max(right))));
                }
            }
        }
        self.scene.clear();
        for (y, row) in grid.into_iter().enumerate() {
            for (slot, range) in row.into_iter().enumerate() {
                if let Some((left, right)) = range {
                    self.scene.push(Mark {
                        rect: Rect::new(
                            left as f32 / COLUMNS as f32,
                            y as f32 / ROWS as f32,
                            (right - left) as f32 / COLUMNS as f32,
                            1.0 / ROWS as f32,
                        ),
                        kind: [Kind::Text, Kind::Code, Kind::Table, Kind::Image][slot],
                    });
                }
            }
        }
        self.cached
            .retain(|_, cached| cached.generation == self.generation);
        self.marks = self.cached.values().map(|cached| cached.marks.len()).sum();
        self.revision = self.revision.wrapping_add(1);
    }

    /// 启用概览后正文宽度可能没变，直接借现有布局初始化，远处空块不重新排版。
    pub(crate) fn ensure(
        &mut self,
        laid: &super::laid::Laid,
        parsed: &winc_preview::markdown::Markdown,
    ) {
        if self.revision != 0 {
            return;
        }
        self.begin(laid.key);
        let blocks = laid
            .blocks
            .iter()
            .zip(&laid.tops)
            .zip(&parsed.blocks)
            .filter(|(((_, block), _), _)| block.height > 0.0)
            .map(|(((hash, block), &top), source)| {
                (top, self.summarize(*hash, block, Kind::of(source)))
            })
            .collect();
        self.finish(blocks, laid.key.width, laid.height);
    }

    pub(crate) fn scene(&self) -> &[Mark] {
        &self.scene
    }
}

impl App {
    /// 当前预览概览中的视口滑块；整篇已在屏幕内时铺满概览。
    pub(crate) fn markdown_minimap_view(&self) -> Option<Rect> {
        let area = self.layout.markdown_minimap;
        if area.w <= 0.0 || area.h <= 0.0 || self.preview.markdown.layout.is_none() {
            return None;
        }
        let viewport = self.layout.markdown_content().h;
        let content = self.preview.markdown.height.max(viewport).max(1.0);
        let height = (area.h * viewport / content).clamp(12.0f32.min(area.h), area.h);
        let max = (content - viewport).max(0.0);
        let y = if max > 0.0 {
            self.preview.markdown.scroll().clamp(0.0, max) / max * (area.h - height)
        } else {
            0.0
        };
        Some(Rect::new(area.x, area.y + y, area.w, height))
    }

    pub(crate) fn press_markdown_minimap(&mut self, y: f32) {
        self.settle_glide_of(ScrollTarget::Markdown);
        let Some(slider) = self.markdown_minimap_view() else {
            return;
        };
        let grab = if (slider.y..slider.bottom()).contains(&y) {
            y - slider.y
        } else {
            slider.h / 2.0
        };
        self.pointer.drag = Drag::MarkdownMinimap { grab };
        self.drag_markdown_minimap(y, grab);
    }

    pub(crate) fn drag_markdown_minimap(&mut self, y: f32, grab: f32) {
        let Some(slider) = self.markdown_minimap_view() else {
            return;
        };
        let area = self.layout.markdown_minimap;
        let room = area.h - slider.h;
        if room > 0.0 {
            // 手动滚动优先于尚未绘制的光标移动；保留编辑状态，后续输入仍正常跟随。
            if self.markdown_live() {
                self.live_editing();
                self.preview.markdown.followed = self
                    .live_caret_source()
                    .zip(self.editor.active())
                    .map(|(source, doc)| (doc.id, source, doc.revision));
            }
            let max = self.preview.markdown.max_scroll();
            self.scroll_markdown_to(((y - area.y - grab) / room).clamp(0.0, 1.0) * max);
            self.request_redraw();
        }
    }
}
