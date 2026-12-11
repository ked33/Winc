//! 先建立稳定的块槽位，再按视口优先级推进有时间预算的排版。

use std::collections::HashMap;
use std::sync::Arc;

use winc_preview::markdown::Markdown;
use winc_typeset::{Cx, Env, LaidBlock, margins};

use super::block::{LiveRaw, has_toggles, lay_block};
use super::{BlockEntry, Key, Later, Near, Work, estimate};

pub(super) struct Batch {
    pub blocks: Vec<BlockEntry>,
    pub tops: Vec<f32>,
    pub starts: Vec<usize>,
    pub chars: usize,
    pub height: f32,
    pub stale: Vec<bool>,
    pub unresolved: Vec<bool>,
    pub repeats: Vec<u32>,
    pub gaps: Vec<f32>,
    pub virtual_tocs: HashMap<usize, winc_typeset::VirtualToc>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    cx: &mut Cx<'_, '_>,
    env: Env,
    parsed: &Markdown,
    key: Key,
    raw: Option<&LiveRaw>,
    reuse: &HashMap<u64, Arc<LaidBlock>>,
    later: Option<&Later<'_>>,
    near: Option<&Near>,
    restore: Option<&std::ops::Range<usize>>,
    hidden: &[bool],
    work: &mut Work,
    mut retained_tocs: HashMap<usize, winc_typeset::VirtualToc>,
    stop_offscreen: bool,
    numbers: Option<&winc_preview::markdown::numbers::HeadingNumbers>,
) -> Batch {
    let len = parsed.blocks.len();
    let mut blocks = Vec::with_capacity(len);
    let mut virtual_tocs = HashMap::new();
    let mut hashes = Vec::with_capacity(len);
    let mut repeats = Vec::with_capacity(len);
    let mut stale = vec![false; len];
    let mut unresolved = vec![false; len];
    let mut priority = vec![false; len];
    let mut scheduled = vec![true; len];
    let mut repeat_counts: HashMap<u64, u32> = HashMap::new();
    let (mut y, mut below) = (0.0, None);
    // 先建槽位与廉价高度估计，才能直接处理文档中间的视口/光标。
    for (i, (block, &hash)) in parsed.blocks.iter().zip(&parsed.hashes).enumerate() {
        let repeat = if has_toggles(block) {
            *repeat_counts
                .entry(hash)
                .and_modify(|n| *n += 1)
                .or_insert(0)
        } else {
            0
        };
        repeats.push(repeat);
        let hash = if repeat == 0 {
            hash
        } else {
            winc_typeset::memo_key(|h| std::hash::Hash::hash(&(hash, repeat), h))
        };
        let hash = numbers.map_or(hash, |n| n.layout_hash(i, hash));
        let block = numbers.and_then(|n| n.contents(i)).unwrap_or(block);
        let raw = raw.filter(|r| r.block == i);
        let hash = match raw {
            Some(raw) => winc_typeset::memo_key(|h| std::hash::Hash::hash(&(hash, raw), h)),
            None => hash,
        };
        hashes.push(hash);
        if hidden[i] {
            blocks.push(BlockEntry {
                hash: !hash,
                content: parsed.hashes[i],
                block: Arc::new(LaidBlock::default()),
            });
            work.remove(&i);
            continue;
        }
        let old = later
            .and_then(|l| l.old.get(i))
            .filter(|entry| entry.hash == hash);
        let reused = reuse.get(&hash);
        let virtual_toc = (raw.is_none() && parsed.toc_blocks.binary_search(&i).is_ok())
            .then(|| {
                retained_tocs
                    .remove(&i)
                    .filter(|_| old.is_some() || reused.is_some())
                    .or_else(|| winc_typeset::VirtualToc::new(block, key.width, key.base))
            })
            .flatten();
        let laid = if let Some(toc) = virtual_toc {
            let laid = Arc::new(toc.snapshot());
            virtual_tocs.insert(i, toc);
            work.remove(&i);
            laid
        } else {
            reused
                .or_else(|| old.map(|entry| &entry.block))
                .cloned()
                .unwrap_or_else(|| Arc::new(estimate::placeholder(block, key.width, key.base)))
        };
        unresolved[i] = !virtual_tocs.contains_key(&i)
            && reused.is_none()
            && (old.is_none()
                || later.is_some_and(|l| l.unresolved.get(i).copied().unwrap_or(false)));
        let (before, after) = margins(block, key.base, false);
        let top = y + below.map_or(0.0, |below: f32| below.max(before));
        priority[i] = raw.is_some()
            || restore.is_some_and(|r| r.contains(&i))
            || later.is_none_or(|l| {
                l.window.contains(&i) || (top < l.rows.1 && top + laid.height > l.rows.0)
            });
        let needs_items = near.is_none_or(|near| near.holds(i, top, laid.height));
        scheduled[i] = !stop_offscreen
            || needs_items
            || raw.is_some()
            || restore.is_some_and(|r| r.contains(&i));
        stale[i] =
            !virtual_tocs.contains_key(&i) && (reused.is_none() || (needs_items && laid.is_shed()));
        y = top + laid.height;
        below = Some(after);
        blocks.push(BlockEntry {
            hash,
            content: parsed.hashes[i],
            block: laid,
        });
    }
    // 视口先行；每帧至少推进一个单元，防止极小预算永远无法完成。
    let order: Vec<_> = (0..len)
        .filter(|&i| priority[i])
        .chain((0..len).filter(|&i| !priority[i]))
        .collect();
    let mut worked = false;
    for i in order {
        if !stale[i] || hidden[i] || !scheduled[i] {
            continue;
        }
        let expired = later.is_some_and(|l| std::time::Instant::now() >= l.deadline);
        // 首次占位即使在视口内也遵守预算；已有准确布局时仍允许立即刷新可见的小块。
        // 当前输入的叶段优先保证光标和文字在同一帧更新。
        if expired && worked && (!priority[i] || unresolved[i]) && raw.is_none_or(|r| r.block != i)
        {
            continue;
        }
        let number = numbers.and_then(|n| n.heading(i));
        let block = numbers
            .and_then(|n| n.contents(i))
            .unwrap_or(&parsed.blocks[i]);
        let raw = raw.filter(|r| r.block == i);
        let hash = hashes[i];
        cx.repeat = repeats[i];
        if work.get(&i).is_some_and(|(h, _)| *h != hash) || raw.is_some() {
            work.remove(&i);
        }
        if raw.is_none()
            && !work.contains_key(&i)
            && let Some(staged) = winc_typeset::StagedBlock::new(block)
        {
            work.insert(i, (hash, staged));
        }
        let complete = if let Some((_, staged)) = work.get_mut(&i) {
            // 长目录/表格内部也让出线程，不能因处于视口而绕过预算。
            cx.raw = None;
            cx.cell = None;
            let deadline = later.map_or_else(
                || std::time::Instant::now() + std::time::Duration::from_secs(3600),
                |l| l.deadline,
            );
            staged.advance(cx, block, key.width, env, deadline)
        } else {
            Some(lay_block(cx, block, key.width, env, raw, number))
        };
        worked = true;
        if let Some(laid) = complete {
            blocks[i].block = Arc::new(laid);
            stale[i] = false;
            unresolved[i] = false;
            work.remove(&i);
        }
    }
    work.retain(|i, (hash, _)| *i < len && stale[*i] && hashes[*i] == *hash);
    let mut tops = Vec::with_capacity(len);
    let mut starts = Vec::with_capacity(len);
    let mut gaps = Vec::with_capacity(len);
    let (mut y, mut below, mut chars) = (0.0, None, 0);
    for (i, (entry, block)) in blocks.iter_mut().zip(&parsed.blocks).enumerate() {
        let laid = &mut entry.block;
        starts.push(chars);
        if hidden[i] {
            tops.push(y);
            gaps.push(0.0);
            continue;
        }
        let (before, after) = margins(block, key.base, false);
        let gap = below.map_or(0.0, |below: f32| below.max(before));
        let top = y + gap;
        gaps.push(gap);
        if unresolved[i]
            && let Some((_, staged)) = work.get(&i)
            && let Some(later) = later
        {
            // 只发布已完成且位于视口内的只读草稿；准确文字偏移仍等整块完成。
            *laid = Arc::new(staged.preview(laid.height, later.rows.0 - top, later.rows.1 - top));
        }
        chars += laid.chars;
        tops.push(top);
        y = top + laid.height;
        below = Some(after);
    }
    if !stale.iter().any(|&value| value) {
        stale.clear();
    }
    if !unresolved.iter().any(|&value| value) {
        unresolved.clear();
    }
    Batch {
        blocks,
        tops,
        starts,
        chars,
        height: y,
        stale,
        unresolved,
        repeats,
        gaps,
        virtual_tocs,
    }
}
