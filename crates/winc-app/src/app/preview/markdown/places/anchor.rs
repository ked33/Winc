//! 视口顶边对应的原文位置；只检查所在块，不保留排版或图片资源。

use std::ops::Range;

use super::super::laid::{Laid, line_box};

/// 一处文字行及其屏幕偏移；没有文字的位置按所在块的相对位置恢复。
#[derive(Debug, Clone, Copy)]
pub(in crate::app::preview::markdown) struct Anchor {
    pub(super) source: usize,
    block_start: usize,
    block: usize,
    offset: f32,
    share: f32,
    kind: Position,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Top,
    Before,
    Text {
        chars: usize,
        count: usize,
        content: u64,
    },
    Toc {
        chars: usize,
        content: u64,
    },
    Block,
    Gap,
}

impl Anchor {
    /// 记录自然排版中的顶行，不把吸顶表头或动画插值当作正文位置。
    pub(in crate::app::preview::markdown) fn capture(laid: &Laid, scroll: f32) -> Option<Self> {
        if !scroll.is_finite() {
            return None;
        }
        let y = scroll - laid.pad;
        let block = laid.place_at(y).map_or(0, |(block, _)| block);
        let range = laid.ranges.get(block)?;
        let top = *laid.tops.get(block)?;
        let height = laid.blocks.get(block)?.block.height;
        let mut anchor = Self {
            source: range.start,
            block_start: range.start,
            block,
            offset: 0.0,
            share: (y - top) / height.max(1.0),
            kind: Position::Block,
        };
        // 顶部留白和块间距没有可映射的文字；保持相对位置，不吸附到临近行。
        if scroll <= 0.0 {
            anchor.kind = Position::Top;
            return Some(anchor);
        }
        if y < top {
            anchor.kind = Position::Before;
            anchor.offset = y - top;
            return Some(anchor);
        }
        if y >= top + height {
            anchor.kind = Position::Gap;
            anchor.share = (y - top - height) / (room(laid, block) - height).max(1.0);
            return Some(anchor);
        }
        // 生成目录的文字没有原文字节位置；记录条目字符起点和项内偏移，不能按整块
        // 高度比例恢复，否则新条目补排改变总高时会覆盖 refresh_tocs 的阅读锚点。
        if let Some(toc) = laid.virtual_tocs.get(&block) {
            let chars = toc.offset_at_y(y - top);
            anchor.offset = y - top - toc.offset_top(chars);
            anchor.kind = Position::Toc {
                chars,
                content: laid.blocks[block].content,
            };
            return Some(anchor);
        }
        let mut best: Option<(f32, f32)> = None;
        for (top, _, x, baseline, size, span, _, text) in laid.spans(block..block + 1) {
            let Some(source) = span.source_of(text, 0) else {
                continue;
            };
            let source = range.start.saturating_add(source);
            if source > range.end {
                continue;
            }
            let (line, height) = line_box(top + baseline, size);
            let distance = (line - y).max(y - (line + height)).max(0.0);
            let score = (distance, x);
            if best.is_some_and(|best| best <= score) {
                continue;
            }
            best = Some(score);
            anchor.source = source;
            anchor.offset = laid.pad + line - scroll;
            anchor.kind = Position::Text {
                chars: span.start,
                count: laid.blocks[block].block.chars,
                content: laid.blocks[block].content,
            };
        }
        Some(anchor)
    }

    /// 按当前排版恢复位置，不读写供文字光标使用的单项缓存。
    pub(in crate::app::preview::markdown) fn scroll(&self, laid: &Laid) -> Option<f32> {
        if self.kind == Position::Top {
            return Some(0.0);
        }
        let block = self.block(&laid.ranges)?;
        let top = *laid.tops.get(block)?;
        let source = self.source.saturating_sub(laid.ranges[block].start);
        if let Position::Toc { chars, content } = self.kind
            && laid.blocks.get(block)?.content == content
            && let Some(toc) = laid.virtual_tocs.get(&block)
        {
            return Some((laid.pad + top + toc.offset_top(chars) + self.offset).max(0.0));
        }
        if let Position::Text {
            chars,
            count,
            content,
        } = self.kind
        {
            // 图片替代文字和解码实体可能把多行映射到同一原文位置。内容未变时用块内
            // 字符位置区分这些行；文字或替代文字变化后仍按原文字节位置恢复。
            let logical = (laid.blocks[block].content == content
                && laid.blocks[block].block.chars == count)
                .then_some(chars);
            let mut before: Option<(usize, usize, f32)> = None;
            let mut first: Option<(usize, f32)> = None;
            for (top, _, _, baseline, size, span, _, text) in laid.spans(block..block + 1) {
                let Some(at) = span.source_of(text, 0) else {
                    continue;
                };
                let (y, _) = line_box(top + baseline, size);
                if first.is_none_or(|(first, _)| at < first) {
                    first = Some((at, y));
                }
                let rank = logical
                    .filter(|&chars| span.start <= chars)
                    .map_or(0, |chars| usize::MAX - (chars - span.start));
                if at <= source
                    && before.is_none_or(|(before, old_rank, _)| {
                        at > before || (at == before && rank > old_rank)
                    })
                {
                    before = Some((at, rank, y));
                }
            }
            if let Some(y) = before.map(|(_, _, y)| y).or(first.map(|(_, y)| y)) {
                return Some((laid.pad + y - self.offset).max(0.0));
            }
        }
        let height = laid.blocks.get(block)?.block.height;
        let offset = match self.kind {
            Position::Before => self.offset,
            Position::Gap => height + self.share * (room(laid, block) - height).max(1.0),
            _ => self.share * height,
        };
        Some((laid.pad + top + offset).max(0.0))
    }

    /// 优先验证原块序号；结构变化时查找原文起点，末尾乱序脚注用反向查找兜底。
    pub(super) fn block(&self, ranges: &[Range<usize>]) -> Option<usize> {
        let same = |range: &Range<usize>| {
            range.start == self.block_start
                && range.start <= self.source
                && self.source <= range.end
        };
        if ranges.get(self.block).is_some_and(same) {
            return Some(self.block);
        }
        // 正文范围有序；二分的结果仍需核对，尾部脚注不按原文先后时不接受错误候选。
        if let Ok(block) = ranges.binary_search_by_key(&self.block_start, |range| range.start)
            && same(&ranges[block])
        {
            return Some(block);
        }
        ranges.iter().rposition(same).or_else(|| {
            // 原块被合并或拆分后，文字锚点仍能落到包含它的新块。范围采用半开语义，避免
            // 块首位置误归给前一块；文末没有后继时才允许匹配终点。
            ranges
                .iter()
                .rposition(|range| range.contains(&self.source))
                .or_else(|| ranges.iter().rposition(|range| range.end == self.source))
        })
    }

    /// 根据一次汇总编辑更新字节位置；被替换的文字落到新片段开头，其后按净变化平移。
    pub(super) fn remap(&mut self, old: Range<usize>, new: Range<usize>) {
        let moved = |at: usize| {
            if at < old.start {
                at
            } else if at < old.end {
                new.start
            } else {
                new.end.saturating_add(at - old.end)
            }
        };
        self.source = moved(self.source);
        self.block_start = moved(self.block_start);
    }
}

/// 块高包含其后的间距，末块则使用自身高度。
fn room(laid: &Laid, block: usize) -> f32 {
    laid.tops
        .get(block + 1)
        .map_or(laid.blocks[block].block.height, |next| {
            next - laid.tops[block]
        })
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::app::preview::markdown::laid::{BlockEntry, Key};
    use cpui_render::{Color, Font};
    use winc_typeset::{Item, LaidBlock, Span};

    use super::*;

    fn layout(top: f32, height: f32, lines: &[(u32, f32, f32)]) -> Laid {
        let color = Color::hex(0);
        let items = lines
            .iter()
            .map(|&(source, baseline, x)| Item::Text {
                x,
                baseline,
                text: "text".into(),
                font: Font::ui(16.0),
                color,
                span: Some(Span {
                    start: 0,
                    advances: Arc::from([8.0; 4]),
                    source: Some(source),
                    jumps: None,
                }),
            })
            .collect();
        let block = |height, items| {
            Arc::new(LaidBlock::new(
                height,
                items,
                Vec::new(),
                "".into(),
                0,
                Box::default(),
            ))
        };
        Laid {
            key: Key {
                width: 600.0,
                base: 16.0,
                text: color,
                background: color,
                images: 0,
                numbers: false,
                code_wrap: true,
                tall: 600.0,
                bleed: (0.0, 0.0),
                headings: false,
            },
            source: 0,
            sections_source: 0,
            parsed_revision: None,
            toc: Vec::new(),
            blocks: vec![
                BlockEntry {
                    hash: 0,
                    content: 0,
                    block: block(top - 20.0, Vec::new()),
                },
                BlockEntry {
                    hash: 1,
                    content: 1,
                    block: block(height, items),
                },
            ],
            tops: vec![0.0, top],
            starts: vec![0, 0],
            chars: 0,
            lines: vec![0, 1],
            ranges: vec![0..10, 10..100],
            live: None,
            caret: Default::default(),
            upstream: Default::default(),
            height: top + height,
            left: 0.0,
            pad: 32.0,
            bottom_pad: 32.0,
            hscroll: Default::default(),
            followed: None,
            stale: Vec::new(),
            unresolved: Vec::new(),
            work: Default::default(),
            virtual_tocs: Default::default(),
            toc_pending: false,
            stop_offscreen: false,
            full_layout_requested: false,
            progress: Default::default(),
            near: None,
            sections: vec![None, None],
        }
    }

    #[test]
    fn text_anchor_keeps_its_line_after_image_growth_and_rewrapping() {
        // 同一行右侧的 span 先出现时也选左侧，且不受光标缓存中的其他位置影响。
        let old = layout(100.0, 100.0, &[(44, 60.0, 80.0), (40, 60.0, 0.0)]);
        let scroll = 100.0 + old.pad + 60.0 - 16.0 * 1.05 + 5.0;
        let place = Anchor::capture(&old, scroll).unwrap();
        assert_eq!(place.source, 50);
        assert!((place.scroll(&old).unwrap() - scroll).abs() < 0.001);
        let new = layout(300.0, 160.0, &[(40, 100.0, 0.0)]);
        new.caret.set(Some((77, None)));
        assert!((place.scroll(&new).unwrap() - scroll - 240.0).abs() < 0.001);
        assert_eq!(new.caret.get(), Some((77, None)));
    }

    fn repeated_source_layout(top: f32, lines: &[(usize, f32)]) -> Laid {
        let spans: Vec<_> = lines.iter().map(|&(_, y)| (40, y, 0.0)).collect();
        let mut laid = layout(top, 160.0, &spans);
        let block = Arc::get_mut(&mut laid.blocks[1].block).unwrap();
        for (item, &(start, _)) in block.items.iter_mut().zip(lines) {
            if let Item::Text {
                span: Some(span), ..
            } = item
            {
                span.start = start;
            }
        }
        block.text = "texttexttext".into();
        block.chars = 12;
        laid.chars = 12;
        laid
    }

    #[test]
    fn repeated_source_offsets_keep_the_same_text_line_after_reflow() {
        // 图片的替代文字每个字都映射到同一图片标记；视口可能停在其后续折行。
        let old = repeated_source_layout(100.0, &[(0, 20.0), (4, 60.0), (8, 100.0)]);
        let scroll = old.pad + old.tops[1] + 100.0 - 16.0 * 1.05 + 3.0;
        let anchor = Anchor::capture(&old, scroll).unwrap();
        assert!((anchor.scroll(&old).unwrap() - scroll).abs() < 0.001);

        let shifted = repeated_source_layout(300.0, &[(0, 20.0), (4, 60.0), (8, 100.0)]);
        assert!((anchor.scroll(&shifted).unwrap() - scroll - 200.0).abs() < 0.001);
        let rewrapped = repeated_source_layout(300.0, &[(0, 20.0), (8, 80.0)]);
        assert!((anchor.scroll(&rewrapped).unwrap() - scroll - 180.0).abs() < 0.001);
    }

    #[test]
    fn changed_text_does_not_reuse_a_repeated_source_character_offset() {
        let old = repeated_source_layout(100.0, &[(0, 20.0), (4, 60.0), (8, 100.0)]);
        let scroll = old.pad + old.tops[1] + 100.0 - 16.0 * 1.05 + 3.0;
        let anchor = Anchor::capture(&old, scroll).unwrap();
        for changed_content in [false, true] {
            let mut new = repeated_source_layout(300.0, &[(0, 20.0), (4, 60.0), (8, 100.0)]);
            if changed_content {
                new.blocks[1].content ^= 1;
            } else {
                Arc::get_mut(&mut new.blocks[1].block).unwrap().chars = 11;
            }
            let expected = new.pad + new.tops[1] + 20.0 - 16.0 * 1.05 + 3.0;
            assert!((anchor.scroll(&new).unwrap() - expected).abs() < 0.001);
        }
    }

    #[test]
    fn only_an_applied_place_from_the_checked_revision_guides_layout() {
        use super::super::{DocumentId, MarkdownPreview, Saved};

        let old = layout(100.0, 100.0, &[]);
        let new = layout(300.0, 200.0, &[(40, 80.0, 0.0)]);
        // 占位时保存的是块比例，完成后的新锚点是文字；持续补排必须沿用已应用的前者。
        let saved = Anchor::capture(&old, 182.0).unwrap();
        let mut md = MarkdownPreview {
            doc: Some(DocumentId(1)),
            checked: Some(1),
            ..MarkdownPreview::default()
        };
        md.set_scroll(452.0);
        md.places.hold = Some(Saved {
            anchor: saved,
            revision: 1,
            editing: false,
        });
        assert!((md.layout_anchor(&new).unwrap().scroll(&new).unwrap() - 452.0).abs() < 0.001);
        md.places.applied = true;
        assert_eq!(md.layout_anchor(&new).unwrap().scroll(&new), Some(432.0));
        md.checked = Some(2);
        assert!((md.layout_anchor(&new).unwrap().scroll(&new).unwrap() - 452.0).abs() < 0.001);
    }

    #[test]
    fn image_positions_and_gaps_restore_without_snapping_to_text() {
        let old = layout(100.0, 100.0, &[]);
        let new = layout(300.0, 200.0, &[]);
        assert_eq!(Anchor::capture(&old, 0.0).unwrap().scroll(&new), Some(0.0));
        // 图片内的中点仍在图片中点。
        let image = Anchor::capture(&old, 182.0).unwrap();
        assert_eq!(image.scroll(&new), Some(432.0));
        // 前块变高后，20 像素块间距的中点仍在块间距里。
        let gap = Anchor::capture(&old, 122.0).unwrap();
        assert_eq!(gap.scroll(&new), Some(322.0));
    }

    fn toc_layout(width: f32) -> Laid {
        let title = "用于验证目录条目在折行变化后仍保持阅读位置。".repeat(4);
        let mut source = String::from("[TOC]\n\n");
        for i in 0..160 {
            source.push_str(&format!("## Entry {i}: {title}\n\n"));
        }
        let parsed = winc_preview::markdown::parse(&source);
        let toc = winc_typeset::VirtualToc::new(&parsed.blocks[0], width, 16.0).unwrap();
        let block = toc.placeholder();
        let mut laid = layout(100.0, block.height, &[]);
        laid.blocks[1].content = parsed.hashes[0];
        laid.blocks[1].block = Arc::new(block);
        laid.virtual_tocs.insert(1, toc);
        laid
    }

    #[test]
    fn virtual_toc_anchor_keeps_the_same_entry_and_its_inner_offset() {
        let old = toc_layout(600.0);
        let toc = &old.virtual_tocs[&1];
        let chars = toc.offset_at_y(toc.height() * 0.65);
        let within = 7.0;
        let scroll = old.pad + old.tops[1] + toc.offset_top(chars) + within;
        let place = Anchor::capture(&old, scroll).unwrap();
        assert!(matches!(place.kind, Position::Toc { .. }));
        assert!((place.scroll(&old).unwrap() - scroll).abs() < 0.001);

        let new = toc_layout(240.0);
        let expected = new.pad + new.tops[1] + new.virtual_tocs[&1].offset_top(chars) + within;
        assert!((place.scroll(&new).unwrap() - expected).abs() < 0.001);
        let by_share = new.pad + new.tops[1] + place.share * new.blocks[1].block.height;
        assert!(
            (expected - by_share).abs() > 1.0,
            "条目定位不能退回整块比例"
        );
    }

    #[test]
    fn changed_or_replaced_toc_falls_back_to_the_saved_block_position() {
        let old = toc_layout(600.0);
        let scroll = old.pad + old.tops[1] + old.blocks[1].block.height * 0.4;
        let place = Anchor::capture(&old, scroll).unwrap();
        let mut new = toc_layout(240.0);
        new.blocks[1].content ^= 1;
        let expected = new.pad + new.tops[1] + place.share * new.blocks[1].block.height;
        assert!((place.scroll(&new).unwrap() - expected).abs() < 0.001);
        new.virtual_tocs.clear();
        assert!((place.scroll(&new).unwrap() - expected).abs() < 0.001);
    }

    fn anchor(block: usize, block_start: usize, source: usize) -> Anchor {
        Anchor {
            source,
            block_start,
            block,
            offset: -7.0,
            share: 0.25,
            kind: Position::Text {
                chars: 0,
                count: 0,
                content: 0,
            },
        }
    }

    #[test]
    fn source_anchor_follows_insertions_and_replaced_content() {
        let mut place = anchor(1, 10, 20);
        place.remap(5..5, 5..12);
        assert_eq!((place.block_start, place.source), (17, 27));
        assert_eq!(place.block(&[0..8, 8..17, 17..40]), Some(2));
        place.remap(22..30, 22..23);
        assert_eq!((place.block_start, place.source), (17, 22));
        place.remap(0..25, 0..0);
        assert_eq!((place.block_start, place.source), (0, 0));
        assert_eq!(place.block(std::slice::from_ref(&(0..0))), Some(0));
    }

    #[test]
    fn remapped_blocks_and_unordered_footnotes_find_the_same_source() {
        let place = anchor(1, 20, 25);
        assert_eq!(place.block(&[0..10, 10..20, 20..30, 30..40]), Some(2));
        // 脚注集中在尾部，按引用顺序排列，原文范围不一定递增。
        let place = anchor(4, 20, 25);
        assert_eq!(
            place.block(&[0..10, 40..50, 50..50, 30..40, 10..20, 20..30]),
            Some(5)
        );
        // 原块被合并；精确的文字位置仍在新块中。
        assert_eq!(place.block(&[0..15, 15..50]), Some(1));
    }
}
