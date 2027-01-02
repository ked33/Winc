//! 预览中的文字与图片边界：命中、光标位置和图片行范围。

use super::*;

impl Laid {
    /// 图片光标所在行的上下边缘，量法与 `caret_point` 相同。上下键一次越过整张高图。
    pub(crate) fn image_row(&self, source: usize) -> Option<(f32, f32)> {
        let block = self
            .ranges
            .iter()
            .rposition(|r| r.start <= source && source <= r.end)?;
        if !self.resolved(block) {
            return None;
        }
        let upstream = self.upstream.get() == Some(source);
        let source = source - self.ranges[block].start;
        let k = image_at_source(self, block, source, upstream)?;
        let Item::Image { rect, caret, .. } = &self.blocks[block].block.items[k] else {
            return None;
        };
        let origin = self.pad + self.tops[block];
        let (top, _) = line_box(caret.0, caret.1);
        let (bottom, height) = line_box(rect.bottom(), caret.1);
        Some((
            origin + top.min(rect.y),
            origin + (bottom + height).max(rect.bottom()),
        ))
    }
}

/// 相邻图片或图后的文字可以共用同一个原文边界；与文字折行一样，用 affinity 区分两行。
fn image_at_source(laid: &Laid, block: usize, source: usize, upstream: bool) -> Option<usize> {
    let items = &laid.blocks[block].block;
    let mut image = None;
    for &k in items.image_items.iter().rev() {
        let Item::Image {
            rect,
            at: Some((_, start)),
            source_end: Some(end),
            ..
        } = &items.items[k as usize]
        else {
            continue;
        };
        let (start, end) = (*start as usize, *end as usize);
        if rect.w > 0.0 && rect.h > 0.0 && (start..=end).contains(&source) {
            image = Some((k as usize, start, end));
            if !upstream || start < source {
                break;
            }
        }
    }
    let (k, start, end) = image?;
    if upstream && source == start {
        // 保留文字原有的上一显示行亲和性；图片内部和图片末尾则应定位在图片上。
        if laid
            .spans(block..block + 1)
            .filter(|(.., span, _, _)| span.source.is_some_and(|s| (s as usize) < source))
            .max_by_key(|(.., span, _, _)| span.source)
            .is_some_and(|(.., span, _, text)| {
                span.source_of(text, span.advances.len()) == Some(source)
            })
        {
            return None;
        }
    } else if !upstream
        && source == end
        && laid
            .spans(block..block + 1)
            .any(|(.., span, _, _)| span.source.is_some_and(|s| s as usize == source))
    {
        return None;
    }
    Some(k)
}

/// 返回预览内容中 `(x, y)` 处最近的字（`x` 相对 [`Laid::left`]，`y` 相对内容顶部的留白之下）。
pub(super) fn hit_in(laid: &Laid, x: f32, y: f32, character: bool) -> Option<Hit> {
    let threshold = if character { 1.0 } else { 0.5 };
    let mut best: Option<((f32, f32), Hit)> = None;
    // 只看鼠标所在的块和上下各一块。
    let i = laid.tops.partition_point(|&t| t <= y).saturating_sub(1);
    if !laid.resolved(i)
        || laid
            .blocks
            .get(i)
            .is_some_and(|entry| entry.block.is_shed())
    {
        return None;
    }
    if laid
        .virtual_tocs
        .get(&i)
        .is_some_and(|toc| !toc.ready_at(y - laid.tops[i]))
    {
        return None;
    }
    let blocks = i.saturating_sub(1)..(i + 2).min(laid.blocks.len());
    // 点击表格单元格时只在该单元格内查找文字，使光标不会进入相邻单元格；
    // 空单元格中有一段空的原文，可供定位。
    let table = table_cell(laid, blocks.clone(), x, y);
    let mut inside: Option<((f32, f32), Hit)> = None;
    for (top, start, ix, baseline, size, span, block, text) in laid.spans(blocks.clone()) {
        let (y0, h) = line_box(top + baseline, size);
        let width: f32 = span.advances.iter().sum();
        let dy = (y0 - y).max(y - (y0 + h)).max(0.0);
        let dx = (ix - x).max(x - (ix + width)).max(0.0);
        let here = table.as_ref().is_some_and(|(b, cell)| {
            *b == block && cell.contains(ix, y0 + h / 2.0 - laid.tops[*b])
        });
        let slot = if here { &mut inside } else { &mut best };
        if slot.as_ref().is_some_and(|(d, _)| *d <= (dy, dx)) {
            continue;
        }
        // 找离 `x` 最近的字缝。
        let mut pen = ix;
        let mut at = span.advances.len();
        for (k, w) in span.advances.iter().enumerate() {
            if x < pen + w * threshold {
                at = k;
                break;
            }
            pen += w;
        }
        let hit = Hit {
            offset: start + at,
            block,
            source: span.source_of(text, at),
        };
        *slot = Some(((dy, dx), hit));
    }
    // 图片占据整行高度，两端都是可定位边界；两侧留白与文字按同一距离规则竞争。
    // 只读缓存的图片索引，不为命中建立字符、候选列表或扫描整篇文档。
    for block in blocks.clone() {
        let top = laid.tops[block];
        let items = &laid.blocks[block].block;
        for &k in &items.image_items {
            let k = k as usize;
            let Item::Image {
                rect,
                at: Some((start, source)),
                source_end,
                ..
            } = &items.items[k]
            else {
                continue;
            };
            if rect.w <= 0.0 || rect.h <= 0.0 {
                continue;
            }
            let (off, strip) = laid.shift(block, k);
            let rect = Rect::new(rect.x - off, rect.y, rect.w, rect.h);
            let shown = strip.map_or(rect, |strip| rect.intersect(strip));
            if shown.w <= 0.0 || shown.h <= 0.0 {
                continue;
            }
            let dy = (shown.y + top - y).max(y - (shown.bottom() + top)).max(0.0);
            let dx = (shown.x - x).max(x - shown.right()).max(0.0);
            let here = table.as_ref().is_some_and(|(b, cell)| {
                let overlap = cell.intersect(shown);
                *b == block && overlap.w > 0.0 && overlap.h > 0.0
            });
            let slot = if here { &mut inside } else { &mut best };
            if slot
                .as_ref()
                .is_some_and(|(distance, _)| *distance <= (dy, dx))
            {
                continue;
            }
            let source = if x > rect.x + rect.w / 2.0 {
                source_end.unwrap_or(*source)
            } else {
                *source
            };
            *slot = Some((
                (dy, dx),
                Hit {
                    offset: laid.starts[block] + start,
                    block,
                    source: Some(source as usize),
                },
            ));
        }
    }
    if inside.is_some() {
        return inside.map(|(_, hit)| hit);
    }
    // 公式等没有文字的块仍按其显式命中范围定位。
    for block in blocks {
        let top = laid.tops[block];
        for (k, item) in laid.blocks[block].block.items.iter().enumerate() {
            let Item::Spot {
                rect,
                at: (start, source),
            } = item
            else {
                continue;
            };
            let off = laid.shift(block, k).0;
            if rect.contains(x + off, y - top) {
                return Some(Hit {
                    offset: laid.starts[block] + start,
                    block,
                    source: Some(*source as usize),
                });
            }
        }
    }
    best.map(|(_, hit)| hit)
}

/// 原文第 `source` 个字节在预览上的位置：左边缘（相对内容左边）、所在那一行铺底色的上边缘
/// （和滚动位置同一个量法）和高度；图片的原文映射到该图片所在的显示行。
///
/// 取原文位置不超过 `source` 的最后一个字之前；落在标记里（`**`、链接地址）时就是标记前面
/// 那个字之后。
pub(crate) fn point_of(laid: &Laid, source: usize) -> Option<Point> {
    point_with_affinity(laid, source, laid.upstream.get() == Some(source))
}

/// 副光标的折行方向独立于主光标的单点缓存。
pub(in crate::app::preview::markdown) fn point_with_affinity(
    laid: &Laid,
    source: usize,
    upstream: bool,
) -> Option<Point> {
    // 脚注排在最后，原文范围不按先后，从后往前找第一个包含它的块。
    let block = laid
        .ranges
        .iter()
        .rposition(|r| r.start <= source && source <= r.end)?;
    if !laid.resolved(block) {
        return None;
    }
    let live = laid
        .live
        .as_ref()
        .filter(|key| key.0 == block && key.3 == Some(source));
    let source = source - laid.ranges[block].start;
    // 隐藏的单元格前缀没有文字项，光标应停在该格开头，避免落在前一格的末尾。
    let source = live
        .and_then(|_| {
            laid.blocks[block]
                .block
                .items
                .iter()
                .rev()
                .find_map(|item| match item {
                    Item::Table {
                        caret_prefix: Some((at, start)),
                        ..
                    } if *at == source => Some(*start),
                    _ => None,
                })
        })
        .unwrap_or(source);
    if let Some(i) = image_at_source(laid, block, source, upstream)
        && let Item::Image {
            rect,
            at: Some((_, start)),
            source_end: Some(end),
            caret,
            ..
        } = &laid.blocks[block].block.items[i]
    {
        let (x, baseline) = if source > *start as usize && source == *end as usize {
            (rect.right(), rect.bottom())
        } else {
            (rect.x, caret.0)
        };
        let x = x - laid.shift(block, i).0;
        let (y, h) = line_box(laid.tops[block] + baseline, caret.1);
        return Some((x, laid.pad + y, h));
    }
    // 光标应画在上一显示行末尾：只有原文边界完全相同才使用前一段的末尾。
    // char_at_source 会把之后的位置钳制到段尾，不能据此跨过表格分隔符移到相邻单元格。
    if upstream
        && let Some((top, x, baseline, size, span, text)) = laid
            .spans(block..block + 1)
            .filter(|(.., span, _, _)| span.source.is_some_and(|s| (s as usize) < source))
            .max_by_key(|(.., span, _, _)| span.source)
            .map(|(top, _, x, baseline, size, span, _, text)| (top, x, baseline, size, span, text))
        && span.source_of(text, span.advances.len()) == Some(source)
    {
        let x = x + span.advances.iter().sum::<f32>();
        let (y, h) = line_box(top + baseline, size);
        return Some((x, laid.pad + y, h));
    }
    // 先按每段第一个字找（每段只看一次），再在找到的那段里逐字找：长列表、长代码块是一个
    // 顶层块，每帧都要找，不逐字看整块。
    let text_span = laid
        .spans(block..block + 1)
        .filter(|(.., span, _, _)| span.source.is_some_and(|s| s as usize <= source))
        .max_by_key(|(.., span, _, _)| span.source)
        // 标题、行首粗体等的开标记隐藏后，光标落在标记内时仍定位到首个可见字之前。
        .or_else(|| {
            laid.spans(block..block + 1)
                .filter(|(.., span, _, _)| span.source.is_some())
                .min_by_key(|(.., span, _, _)| span.source)
        })
        .map(|(top, _, x, baseline, size, span, _, text)| (top, x, baseline, size, span, text));
    // 分隔线、公式等无文字节点用显式原文锚点定位；嵌套容器中不能退回此前段落的文字。
    let spot = laid.blocks[block]
        .block
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Spot {
                rect,
                at: (_, start),
            } if *start as usize <= source => Some((i, *rect, *start as usize)),
            _ => None,
        })
        .max_by_key(|(_, _, start)| *start);
    if let Some((i, rect, start)) = spot
        && text_span.as_ref().is_none_or(|(_, _, _, _, span, _)| {
            span.source
                .is_none_or(|at| (at as usize) < start || (at as usize) > source)
        })
    {
        let h = laid.key.base * 1.5;
        let x = rect.x - laid.shift(block, i).0;
        let y = laid.pad + laid.tops[block] + rect.y + (rect.h - h) / 2.0;
        return Some((x, y, h));
    }
    let (top, x, baseline, size, span, text) = text_span?;
    let k = span.char_at_source(text, source).unwrap_or(0);
    let x = x + span.advances[..k].iter().sum::<f32>();
    let (y, h) = line_box(top + baseline, size);
    Some((x, laid.pad + y, h))
}
