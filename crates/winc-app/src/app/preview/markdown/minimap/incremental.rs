//! Fit 只更新已提交块的标记。整数栅格聚合与输入顺序无关，因此不需要全场景纵向排序。

use cpui_render::Frame;
use std::ops::Range;
use winc_preview::markdown::Markdown;

use super::{Kind, Mark, Minimap, outline};
use crate::app::preview::markdown::laid::Laid;

/// 与 scene 一一对应，按文档块序号排列；不为零配额或空轮廓的块分配槽位。
pub(super) struct Origin {
    pub(super) block: u32,
    pub(super) local_y: f32,
}

struct Patch {
    range: Range<usize>,
    marks: Vec<Mark>,
    origins: Vec<Origin>,
}

impl Minimap {
    /// 返回是否走完整重建。增量路径不会推进摘要缓存代次或淘汰未访问的块。
    pub(crate) fn update(
        &mut self,
        laid: &Laid,
        parsed: &Markdown,
        completed: &[usize],
        height_from: Option<usize>,
        frame: &mut Frame<'_>,
        fit_mode: bool,
    ) -> bool {
        if !fit_mode
            || !self.incremental
            || self.revision == 0
            || self.cold_drafts
            || self.key != Some(laid.key)
            || self.blocks != laid.blocks.len()
        {
            self.rebuild(laid, parsed, frame, fit_mode);
            return true;
        }
        if height_from.is_some() {
            // 高度变化保守全量重建，避免逐个后缀标记投影到即将失效的旧几何。
            self.fit.get_mut().invalidate();
        } else {
            // 在覆盖任何旧轮廓前核对位图版本；连续多次更新会合并到下一次绘制的脏行。
            self.fit.get_mut().begin_update(self.revision);
        }
        // 处理顺序与全量 add 一致，重复 hash 的摘要复用也遵守文档次序。
        let mut completed = completed.to_vec();
        completed.sort_unstable();
        completed.dedup();
        let mut changed = false;
        let mut patches = Vec::new();
        for i in completed {
            if self.quota(i) == 0 {
                continue;
            }
            let entry = &laid.blocks[i];
            let block = &entry.block;
            if !laid.resolved(i) || block.height <= 0.0 {
                changed |= self.replace(i, laid.tops[i], &[], &mut patches);
                continue;
            }
            let marks = self.summarize(i, entry.hash, block, Kind::of(&parsed.blocks[i]), frame);
            changed |= self.replace(i, laid.tops[i], &marks, &mut patches);
        }
        self.apply(patches);
        if let Some(first) = height_from {
            changed |= self.reposition(first, &laid.tops);
        }
        if changed {
            self.revision = self.revision.wrapping_add(1);
            // 后续完整重建仍能在 begin 前按需计算旧指纹；本路径不遍历未变标记做哈希。
            self.scene_stamp = None;
        }
        self.fit.get_mut().end_update(self.revision);
        false
    }

    fn replace(
        &mut self,
        index: usize,
        top: f32,
        marks: &[Mark],
        patches: &mut Vec<Patch>,
    ) -> bool {
        let count = marks.len().min(self.quota(index));
        let start = self
            .origins
            .partition_point(|origin| (origin.block as usize) < index);
        let end =
            start + self.origins[start..].partition_point(|origin| origin.block as usize == index);
        let sample = |i| marks[outline::sample(i, count, marks.len())];
        let absolute = |i| {
            let mut mark = sample(i);
            mark.rect.y += top;
            mark
        };
        let same = end - start == count
            && self.scene[start..end]
                .iter()
                .enumerate()
                .all(|(i, old)| same_mark(old, &absolute(i)));
        if same {
            // 即使绝对坐标恰好相同，后续高度变化也必须使用新摘要的局部坐标。
            for (i, origin) in self.origins[start..end].iter_mut().enumerate() {
                origin.local_y = sample(i).rect.y;
            }
            return false;
        }
        // 同数量修改直接写原位置，不搬动任何未变标记；增删才移动有界 Vec 的后缀。
        if end - start == count {
            let fit = self.fit.get_mut();
            for (i, (mark, origin)) in self.scene[start..end]
                .iter_mut()
                .zip(&mut self.origins[start..end])
                .enumerate()
            {
                let next = absolute(i);
                if !same_mark(mark, &next) {
                    fit.dirty_mark(mark);
                    fit.dirty_mark(&next);
                    *mark = next;
                }
                origin.local_y = sample(i).rect.y;
            }
        } else {
            let fit = self.fit.get_mut();
            for mark in &self.scene[start..end] {
                fit.dirty_mark(mark);
            }
            for i in 0..count {
                fit.dirty_mark(&absolute(i));
            }
            // 首次分帧常连续新增数百块，把相邻插入合成一次，避免每个块都搬动后缀。
            if patches.last().is_none_or(|patch| patch.range.end != start) {
                patches.push(Patch {
                    range: start..end,
                    marks: Vec::new(),
                    origins: Vec::new(),
                });
            }
            let patch = patches.last_mut().expect("刚加入或沿用补丁");
            patch.range.end = end;
            patch.marks.extend((0..count).map(absolute));
            patch.origins.extend((0..count).map(|i| Origin {
                block: index as u32,
                local_y: sample(i).rect.y,
            }));
        }
        true
    }

    fn apply(&mut self, patches: Vec<Patch>) {
        if patches.is_empty() {
            return;
        }
        // 不同块各自遵守 quota，因此把所有增长先算入仍不超过 MARKS_MAX。
        // 显式按有界的二次幂预留，防止 splice 从非二次幂容量翻倍后长期超出索引上限。
        let peak = self.scene.len()
            + patches
                .iter()
                .map(|patch| patch.marks.len().saturating_sub(patch.range.len()))
                .sum::<usize>();
        let capacity = peak.next_power_of_two().min(super::MARKS_MAX);
        if capacity > self.scene.capacity() {
            self.scene.reserve_exact(capacity - self.scene.len());
        }
        if capacity > self.origins.capacity() {
            self.origins.reserve_exact(capacity - self.origins.len());
        }
        // 逆序提交，旧范围下标仍有效；相邻块已合并，单个图片变化最多搬动一次后缀。
        for patch in patches.into_iter().rev() {
            self.scene.splice(patch.range.clone(), patch.marks);
            self.origins.splice(patch.range, patch.origins);
        }
    }

    fn reposition(&mut self, first: usize, tops: &[f32]) -> bool {
        let start = self
            .origins
            .partition_point(|origin| (origin.block as usize) < first);
        let mut changed = false;
        let fit = self.fit.get_mut();
        for (mark, origin) in self.scene[start..].iter_mut().zip(&self.origins[start..]) {
            // 与完整 add 保持完全相同的 f32 加法；不能对旧绝对 y 反复累加高度差。
            let y = origin.local_y + tops[origin.block as usize];
            if mark.rect.y.to_bits() != y.to_bits() {
                fit.dirty_mark(mark);
                mark.rect.y = y;
                fit.dirty_mark(mark);
                changed = true;
            }
        }
        changed
    }
}

fn same_mark(a: &Mark, b: &Mark) -> bool {
    let bits = |mark: &Mark| {
        let r = mark.rect;
        let c = mark.color;
        [r.x, r.y, r.w, r.h, c.r, c.g, c.b, c.a].map(f32::to_bits)
    };
    bits(a) == bits(b) && a.kind == b.kind && a.outline == b.outline
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_render::{Color, Rect};

    fn mark(y: f32, color: u32) -> Mark {
        Mark {
            rect: Rect::new(1.0, y, 10.0, 7.0),
            color: Color::hex(color),
            kind: Kind::Text,
            outline: false,
        }
    }

    fn replace(map: &mut Minimap, index: usize, top: f32, marks: &[Mark]) -> bool {
        let mut patches = Vec::new();
        let changed = map.replace(index, top, marks, &mut patches);
        map.apply(patches);
        changed
    }

    #[test]
    fn batch_insertions_removals_and_in_place_changes_keep_other_slots() {
        let mut map = Minimap {
            blocks: 8,
            incremental: true,
            ..Default::default()
        };
        let ink = [mark(3.0, 0x123456)];
        for i in [1, 3, 5, 7] {
            assert!(replace(&mut map, i, i as f32 * 20.0, &ink));
        }
        let mut patches = Vec::new();
        // 相邻空槽与删除可合并，中间未变块必须原样保留；修改数量相同的块不进补丁。
        assert!(map.replace(0, 0.0, &ink, &mut patches));
        assert!(map.replace(1, 20.0, &[], &mut patches));
        assert!(map.replace(2, 40.0, &ink, &mut patches));
        assert!(map.replace(3, 60.0, &[mark(-0.5, 0xff8800)], &mut patches));
        assert!(map.replace(6, 120.0, &ink, &mut patches));
        map.apply(patches);
        assert_eq!(
            map.origins
                .iter()
                .map(|origin| origin.block)
                .collect::<Vec<_>>(),
            [0, 2, 3, 5, 6, 7]
        );
        assert_eq!(
            map.scene.iter().map(|mark| mark.rect.y).collect::<Vec<_>>(),
            [3.0, 43.0, 59.5, 103.0, 123.0, 143.0]
        );
        assert_eq!(map.scene[2].color, Color::hex(0xff8800));
        assert!(!replace(&mut map, 5, 100.0, &ink));
        assert!(!replace(&mut map, 1, 20.0, &[]));
        let mut changed = ink[0];
        changed.outline = true;
        assert!(replace(&mut map, 5, 100.0, &[changed]));
        changed.kind = Kind::Image;
        assert!(replace(&mut map, 5, 100.0, &[changed]));
    }

    #[test]
    fn suffix_positions_use_local_coordinates_without_accumulated_rounding() {
        let mut map = Minimap {
            blocks: 4,
            incremental: true,
            ..Default::default()
        };
        let locals = [0.125, -0.375, 1.234567, 3.333333];
        for (i, y) in locals.into_iter().enumerate() {
            replace(&mut map, i, 0.0, &[mark(y, 0)]);
        }
        for tops in [
            [0.0, 1_000_000.0, 1_000_064.0, 1_000_128.0],
            [0.0, 0.1, 10.2, 20.3],
        ]
        .into_iter()
        .cycle()
        .take(20)
        {
            map.reposition(1, &tops);
            for (i, item) in map.scene.iter().enumerate() {
                assert_eq!(item.rect.y.to_bits(), (locals[i] + tops[i]).to_bits());
            }
            assert!(!map.reposition(1, &tops), "相同坐标重算必须幂等");
        }
    }

    #[test]
    fn sparse_origins_follow_the_full_document_quota_and_cover_the_tail() {
        let blocks = super::super::MARKS_MAX * 3;
        let mut map = Minimap {
            blocks,
            incremental: true,
            ..Default::default()
        };
        let ink = [mark(0.0, 0xffffff)];
        let mut patches = Vec::new();
        for i in 0..blocks {
            map.replace(i, i as f32, &ink, &mut patches);
        }
        // 全部新增标记只需一次插入，零配额块不占归属槽位。
        assert_eq!(patches.len(), 1);
        map.apply(patches);
        assert_eq!(map.scene.len(), super::super::MARKS_MAX);
        assert_eq!(map.origins.len(), map.scene.len());
        assert!(map.origins.capacity() <= super::super::MARKS_MAX);
        assert_eq!(map.origins.last().unwrap().block as usize, blocks - 1);
        assert_eq!(std::mem::size_of::<Origin>(), 8);
    }
}
