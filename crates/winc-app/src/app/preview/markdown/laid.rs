//! Markdown 预览的排版结果与位置查询。
//!
//! [`Laid`] 是整篇文档的排版结果，由 [`lay_out`] 按顶层块生成并缓存：文字变化时只重排变化的块，
//! 宽度、字号、配色或图片大小变化时整篇重排。位置查询在预览坐标与原文位置之间换算，
//! 供点击、选择、滚动同步和可编辑的预览使用。绘制在 `view::preview::markdown` 中。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cpui_render::{Color, Frame, Rect};
use winc_typeset::{Item, LaidBlock, Span};

pub(crate) use winc_typeset::{CODE_FOLD, DETAILS, Memo};

use crate::app::{App, Focus};

mod batch;
mod block;
mod caret;
mod estimate;
mod idle;
mod progress;
mod rows;
mod virtual_toc;
pub(crate) use block::has_toggles;
pub(super) use block::rebind_memo_images;
use block::{lay_block, live_raw, with_cx};
use caret::hit_in;
pub(crate) use caret::point_of;
pub(super) use caret::point_with_affinity;
pub(crate) use progress::Progress;
pub(super) use rows::Row;

/// 尚未提交的大块排版；只属于当前文档和排版条件，不跨模式保留。
pub(crate) type Work = HashMap<usize, (u64, winc_typeset::StagedBlock)>;

/// 返回预览正文的字号（逻辑像素）：`markdown.size`，未设置时与编辑区字号一致。
pub(crate) fn body_size(app: &App) -> f32 {
    app.config.markdown_size.unwrap_or(app.fonts.code)
}
/// 正文宽度为「标准」（`markdown.textWidth`）时正文的最大宽度（逻辑像素）：更宽时居中、
/// 两侧留白。
pub(crate) const MAX_WIDTH: f32 = 880.0;
/// 正文宽度为「较宽」时正文的最大宽度（逻辑像素）：约为标准的 1.4 倍，1440 逻辑像素宽的屏幕上
/// 隐藏侧栏后两侧仍各留约 100。
pub(crate) const WIDE_WIDTH: f32 = 1240.0;
/// 区域不窄于 600 逻辑像素时文档四周的留白（逻辑像素，取自调参）。
pub(crate) const PAD: f32 = 32.0;
/// 窄的时候（分栏，区域宽不足 600 逻辑像素）两边的留白（逻辑像素，取自调参）。
pub(crate) const PAD_NARROW: f32 = 20.0;

/// 一个顶层块的排版结果和两种哈希。
#[derive(Clone)]
pub(crate) struct BlockEntry {
    /// 排版哈希，包含光标所在块是否显示原文，用来判断外观是否改变、排版缓存是否命中。
    pub(crate) hash: u64,
    /// 解析结果中的内容哈希（`Markdown::hashes`），包含块的原文形状，用来在换序前后找到同一块。
    pub(crate) content: u64,
    /// 排版结果。
    pub(crate) block: Arc<LaidBlock>,
}

/// 目录索引与绘制它的布局版本一起保留，供命中测试和高度补偿共用。
#[derive(PartialEq)]
pub(super) struct TocLayout {
    pub(super) block: usize,
    source: std::ops::Range<usize>,
    height: f32,
}

/// 排版完成的文档。
pub(crate) struct Laid {
    pub(crate) key: Key,
    /// 排版依据的解析结果的序号（`MarkdownPreview::parse_serial`），变了说明文字改了。
    pub(crate) source: usize,
    /// 解析结果的文档版本，后台解析时可能早于排入光标附近的文字。
    pub(super) parsed_revision: Option<u64>,
    /// 正文目录的索引、解析字节范围和排版高度，按原文顺序。
    pub(super) toc: Vec<TocLayout>,
    /// 各顶层块：排版哈希、排版结果和解析内容哈希。
    pub(crate) blocks: Vec<BlockEntry>,
    /// 各顶层块的上边缘（相对内容顶部）。
    pub(crate) tops: Vec<f32>,
    /// 各顶层块的文字在整份文字（各块的 [`LaidBlock::text`] 连起来）里从第几个字符开始。
    pub(crate) starts: Vec<usize>,
    /// 整份文字的字符数。
    pub(crate) chars: usize,
    /// 各顶层块在原文里从第几行开始（见 `Markdown::lines`），分栏对齐滚动用。
    pub(crate) lines: Vec<usize>,
    /// 各顶层块在原文中的字节范围（见 `Markdown::ranges`），预览与原文互相定位用。
    pub(crate) ranges: Vec<std::ops::Range<usize>>,
    /// 排版时光标所在的叶子块，见 [`LiveKey`]。
    ///
    /// 不能编辑时为 `None`；光标换了叶子块（表格里换了一格）、或者打了字，这一块要重排。
    pub(crate) live: Option<LiveKey>,
    /// 上一次找的光标位置和结果（见 [`point_of`]）：滚动时光标不动，不必每帧在大块里再找。
    pub(crate) caret: std::cell::Cell<Option<(usize, Option<Point>)>>,
    /// 应画在上一显示行末尾的光标位置（原文字节偏移），见 [`Laid::set_upstream`]。
    pub(crate) upstream: std::cell::Cell<Option<usize>>,
    /// 内容总高度。
    pub(crate) height: f32,
    /// 上一次画的时候内容的左边缘（窗口坐标，逻辑像素），鼠标定位用。
    pub(crate) left: f32,
    /// 上一次画的时候内容顶部的留白（逻辑像素），鼠标定位用。
    pub(crate) pad: f32,
    /// 内容底部的留白（逻辑像素），独立于顶部的查找条避让。
    pub(crate) bottom_pad: f32,
    /// 比正文宽的表格的横向滚动位置（逻辑像素）：键为（顶层块序号，块中表格的序号，见
    /// [`LaidBlock::scrolls`]）。重排后按序号沿用。
    pub(crate) hscroll: HashMap<(usize, usize), f32>,
    /// 上一次横向滚动使其可见的光标位置（原文字节偏移），见 [`Laid::follow_caret`]。文字和
    /// 光标都未变时重排后沿用。
    pub(crate) followed: Option<usize>,
    /// 各顶层块是否仍待排版（旧结果、首次占位或大块续排）；全部排好时为空。
    pub(crate) stale: Vec<bool>,
    /// 还没有精确排版的占位块；不能拿它的高度或字符数做命中和全文查找。
    pub(crate) unresolved: Vec<bool>,
    /// 大目录、表格已经完成的排版步骤；条件改变时丢弃。
    pub(crate) work: Work,
    /// 生成目录的条目索引与有界视口排版；屏外条目不进入全文待办。
    pub(crate) virtual_tocs: HashMap<usize, winc_typeset::VirtualToc>,
    /// 仅表示当前目录视口尚有条目等待预算，不包含屏外估高条目。
    pub(crate) toc_pending: bool,
    /// 开启后只推进当前保留范围内的待办；离屏占位仍保留在队列中。
    pub(crate) stop_offscreen: bool,
    /// 查找、全选等需要准确全文文字时临时完成剩余占位。
    pub(crate) full_layout_requested: bool,
    /// 稳定排版条件下的待办队列与块间距；续帧原位推进，不重建整篇数据。
    pub(crate) progress: Progress,
    /// 排版时保留了排版结果的范围（见 [`Near`]）；文档不长、全部保留时为 `None`。
    pub(crate) near: Option<Near>,
    /// 各顶层块作为标题时下面可以收起的一节（见 `Markdown::sections`）。
    pub(crate) sections: Vec<Option<winc_preview::markdown::Section>>,
    /// 分节信息适用的解析序号，局部编辑未改变标题和块数时随解析结果更新。
    pub(crate) sections_source: usize,
}

/// 当前吸顶的表头；原位置和显示位置均为窗口坐标，内容与原表格共用。
#[derive(Debug, Clone)]
pub(crate) struct StickyHeader {
    pub(crate) block: usize,
    pub(crate) item: usize,
    pub(crate) items: std::ops::Range<u32>,
    /// 已裁剪到预览和表格横向显示范围的吸顶区域。
    pub(crate) rect: Rect,
    /// 表头未吸顶时的完整范围，已应用横向滚动。
    pub(crate) source: Rect,
    /// 从自然位置到吸顶位置的纵向偏移（含块动画）。
    pub(crate) delta: f32,
}

impl StickyHeader {
    /// 自然排版中的光标是否属于表头；返回其显示时应加的纵向偏移。
    pub(crate) fn caret_shift(&self, (x, y, h): Point, left: f32, origin: f32) -> f32 {
        if self.source.contains(left + x, origin + y + h / 2.0) {
            self.delta
        } else {
            0.0
        }
    }
}

/// 分帧排版的依据：首次以估计高度占位，后续沿用已完成结果；视口优先，超时后继续下一帧。
pub(crate) struct Later<'a> {
    /// 旧的各顶层块，与本次排版的各块一一对应。
    pub(crate) old: &'a [BlockEntry],
    /// 旧槽位中尚未排版的占位块。
    pub(crate) unresolved: &'a [bool],
    /// 必须按当前条件重排的块，即视口内的块。
    pub(crate) window: std::ops::Range<usize>,
    /// 首次没有旧块坐标时，按估计高度选出视口内的块。
    pub(crate) rows: (f32, f32),
    /// 截止时刻：此后 `window` 之外的块沿用旧结果。
    pub(crate) deadline: std::time::Instant,
}

/// 顶层块超过该数量（块）的文档只保留 [`Near`] 范围内的块的排版结果，其余的块释放要画的项
/// （见 [`LaidBlock::shed`]），排版缓存也只保留这些块用到的条目。
///
/// 取自调参：512 块以内的文档全部保留时，排版结果与缓存合计不超过几 MB。在 Apple M 系列芯片上
/// 实测，2 万段、4 MB 的文档全部保留时二者占用 91 MB 堆内存。
pub(crate) const SHED_BLOCKS: usize = 512;

/// 需要保留排版结果的块：内容坐标在 `rows` 范围内的块，以及序号在 `blocks` 范围内的块（光标和
/// 选区所在的块及其前后）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Near {
    pub(crate) rows: (f32, f32),
    pub(crate) blocks: Vec<std::ops::Range<usize>>,
}

/// 光标所在的块前后各保留排版结果的块数。取自调参：32 块超过一屏能显示的段数，光标上下移动、
/// 翻页时落到的块都已排好。
pub(crate) const NEAR_BLOCKS: usize = 32;

impl Near {
    /// 按本范围保留的排版结果是否够 `wanted` 使用：`wanted` 的各块都在其中，视口（高 `view`）
    /// 前后各有半屏以上。
    pub(crate) fn covers(&self, wanted: &Near, view: f32) -> bool {
        let rows = (wanted.rows.0 + view * 1.5, wanted.rows.1 - view * 1.5);
        let inside = |want: &std::ops::Range<usize>| {
            (self.blocks.iter()).any(|kept| kept.start <= want.start && want.end <= kept.end)
        };
        self.rows.0 <= rows.0 && rows.1 <= self.rows.1 && wanted.blocks.iter().all(inside)
    }

    /// 上边缘在 `top`、高 `height` 的第 `i` 块是否在范围内。
    fn holds(&self, i: usize, top: f32, height: f32) -> bool {
        (top < self.rows.1 && top + height > self.rows.0)
            || self.blocks.iter().any(|blocks| blocks.contains(&i))
    }
}

/// 一帧的协作式排版预算：4 毫秒；在块、列表叶段、表格测量单元和行之间让出。
pub(crate) const LAYOUT_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

/// 预览上的一个位置：左边缘（相对内容左边）、所在那一行铺底色的上边缘（和滚动位置同一个
/// 量法）和高度，均为逻辑像素；见 [`point_of`]。
pub(crate) type Point = (f32, f32, f32);

/// 决定排版结果的外部条件：任何一项变了都要整份重排。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Key {
    /// 正文宽度（逻辑像素，已减去两侧留白）。
    pub(crate) width: f32,
    /// 正文字号（逻辑像素）。
    pub(crate) base: f32,
    /// 正文颜色。
    pub(crate) text: Color,
    /// 底色，决定差异色、强调色混在白底还是黑底上。
    pub(crate) background: Color,
    /// 图片的版本号，有图片读好后就加一。
    pub(crate) images: u64,
    /// 代码块是否显示从 1 起的行号（见 `Cx::line_numbers`）。
    pub(crate) numbers: bool,
    /// 代码块是否自动换行（见 `Cx::code_wrap`）。
    pub(crate) code_wrap: bool,
    /// mermaid 图的高度上限（逻辑像素，见 `Cx::tall`）。
    pub(crate) tall: f32,
    /// 比正文宽的表格可以占用的两侧留白（逻辑像素，见 `Cx::bleed`）。
    ///
    /// 变化时重新分配表格列宽；单元格缓存按实际列宽复用。
    pub(crate) bleed: (f32, f32),
    /// 是否为标题显示编号（`markdown.numberHeadings`）。
    pub(crate) headings: bool,
}

/// 重排之前各顶层块的排版和绘制位置，重排后据此计算过渡动画（见 `BlockMotion`）。
pub(crate) struct Before {
    /// 各块的内容哈希、排版哈希、排版结果和绘制时的上边缘（相对内容顶部、已减去滚动位置，
    /// 含滑动偏移）。
    pub(crate) blocks: Vec<BeforeBlock>,
    /// 排版时的文档版本（见 [`LiveKey`]）；版本未变表示只移动了光标。
    pub(crate) revision: Option<u64>,
    /// 刚点击的代码块标识，以及在上次动画尚未结束时的可见高度。
    code_fold: Option<(u64, Option<f32>)>,
}

/// 重排之前的一块：排版结果、两种哈希和绘制位置。
pub(crate) struct BeforeBlock {
    pub(crate) entry: BlockEntry,
    /// 绘制时的上边缘（相对内容顶部、已减去滚动位置，含滑动偏移）。
    pub(crate) top: f32,
}

impl Before {
    pub(crate) fn of(app: &App, laid: &Laid, code_id: Option<u64>) -> Before {
        let scroll = app.preview.markdown.scroll();
        let motion = app.preview.markdown.motion.as_ref();
        let code_fold = code_id.map(|id| {
            let height = motion.and_then(|m| {
                m.code_fold
                    .as_ref()
                    .filter(|fold| fold.id == id)
                    .map(|fold| fold.height(&m.clock))
            });
            (id, height)
        });
        let blocks = laid
            .blocks
            .iter()
            .zip(&laid.tops)
            .enumerate()
            .map(|(i, (entry, top))| {
                let offset = motion.map_or(0.0, |m| m.offset(i));
                BeforeBlock {
                    entry: entry.clone(),
                    top: top + offset - scroll,
                }
            })
            .collect();
        // 排版中没有光标时（未在预览中编辑）取文档当前的版本号。
        let current = app.editor.active().map(|d| d.revision);
        Before {
            blocks,
            revision: laid.live.as_ref().map(|k| k.2).or(current),
            code_fold,
        }
    }

    /// 计算重排为 `laid`（滚动位置 `scroll`）后各块的起始偏移（见 `BlockMotion::from`）和淡入的项。
    ///
    /// 拖动换序后（`reordered`）按内容哈希对应各块；块数不变时按序号对应，块数变化时按首尾哈希
    /// 相同的块对应，中间新增的块随前一块移动。仅移动光标时，次要色 `muted` 中新增的标记淡入；
    /// 文字已修改时偏移全为 0，`slide` 为真（表格工具增删行列、拖动块）时仍然滑动。
    pub(crate) fn motion(
        &self,
        laid: &Laid,
        scroll: f32,
        muted: Color,
        slide: bool,
        reordered: bool,
    ) -> crate::app::preview::markdown::Moves {
        let (old, new) = (&self.blocks, &laid.blocks);
        let matched: Vec<Option<usize>> = if reordered && old.len() == new.len() {
            // 拖动块之后文字只是换了顺序：按内容找到各块原来的位置，被拖的块从原处滑到
            // 新位置，其余的块让位。内容相同的块按原来的先后取用，重复的段落不会互换位置。
            let mut old_by_content: HashMap<u64, Vec<usize>> = HashMap::new();
            for (j, block) in old.iter().enumerate() {
                old_by_content
                    .entry(block.entry.content)
                    .or_default()
                    .push(j);
            }
            for indices in old_by_content.values_mut() {
                indices.reverse();
            }
            let by_content: Vec<Option<usize>> = (0..laid.blocks.len())
                .map(|i| {
                    old_by_content
                        .get_mut(&laid.blocks[i].content)
                        .and_then(Vec::pop)
                })
                .collect();
            if by_content.iter().all(Option::is_some) {
                by_content
            } else {
                (0..new.len()).map(Some).collect()
            }
        } else if old.len() == new.len() {
            (0..new.len()).map(Some).collect()
        } else {
            let same = |i: usize, j: usize| new[i].hash == old[j].entry.hash;
            let short = old.len().min(new.len());
            let head = (0..short).take_while(|&i| same(i, i)).count();
            let tail = (0..short - head)
                .take_while(|&k| same(new.len() - 1 - k, old.len() - 1 - k))
                .count();
            (0..new.len())
                .map(|i| {
                    if i < head {
                        Some(i)
                    } else if i >= new.len() - tail {
                        Some(i + old.len() - new.len())
                    } else {
                        None
                    }
                })
                .collect()
        };
        let mut from = Vec::with_capacity(new.len());
        let mut last = 0.0;
        let mut code_fold = None;
        for (i, j) in matched.iter().enumerate() {
            if let Some(j) = j {
                last = old[*j].top - (laid.tops[i] - scroll);
                if code_fold.is_none()
                    && let Some((id, height)) = self.code_fold
                    && !Arc::ptr_eq(&old[*j].entry.block, &new[i].block)
                {
                    code_fold =
                        CodeFold::between(id, height, i, &old[*j].entry.block, &new[i].block);
                }
            }
            from.push(last);
        }
        let moved = laid.live.as_ref().map(|k| k.2) == self.revision && self.revision.is_some();
        if !moved && !slide {
            from.fill(0.0);
        }
        // 原文与排版互换的块：渲染结果随下方的块一起滑动。
        let (mut inner, mut leaving) = (Vec::new(), Vec::new());
        for (i, j) in matched.iter().enumerate() {
            let Some(j) = *j else { continue };
            if !moved && !slide {
                break;
            }
            match (old[j].entry.block.preview, new[i].block.preview) {
                // 显示原文：渲染结果从原位置下移。
                (None, Some((first, top))) => inner.push((i, first, -top)),
                // 恢复排版：排版从原来渲染结果的位置上移，原文淡出。
                (Some((first, top)), None) => {
                    leaving.push(Leaving {
                        block: i,
                        old: Arc::clone(&old[j].entry.block),
                        items: first,
                        offset: from[i],
                    });
                    from[i] += top;
                }
                _ => {}
            }
        }
        let mut fading = Vec::new();
        for (i, j) in matched.iter().enumerate() {
            let Some(j) = *j else { continue };
            if !moved || new[i].hash == old[j].entry.hash {
                continue;
            }
            let mut seen: HashMap<&str, usize> = HashMap::new();
            for (_, text) in marks(&old[j].entry.block, muted) {
                *seen.entry(text).or_default() += 1;
            }
            let fresh: Box<[usize]> = marks(&new[i].block, muted)
                .into_iter()
                .filter(|(_, text)| match seen.get_mut(text) {
                    Some(n) if *n > 0 => {
                        *n -= 1;
                        false
                    }
                    _ => true,
                })
                .map(|(k, _)| k)
                .collect();
            if !fresh.is_empty() {
                fading.push((i, fresh));
            }
        }
        crate::app::preview::markdown::Moves {
            from,
            matched,
            fading,
            inner,
            leaving,
            code_fold,
        }
    }
}

/// 工具栏固定在代码框顶部，底边随高度改变；收起时保留旧排版以绘制尚未隐藏的行。
pub(crate) struct CodeFold {
    pub(super) block: usize,
    pub(crate) id: u64,
    pub(crate) old: Arc<LaidBlock>,
    /// 旧代码框对齐到首行后的范围，跳过编辑时临时显示的开围栏。
    pub(crate) old_body: Rect,
    pub(crate) rect: Rect,
    pub(crate) folded: bool,
    from: f32,
}

impl CodeFold {
    fn between(
        id: u64,
        height: Option<f32>,
        block: usize,
        old: &Arc<LaidBlock>,
        new: &LaidBlock,
    ) -> Option<Self> {
        let find = |laid: &LaidBlock| {
            laid.items.iter().find_map(|item| match item {
                Item::Code {
                    rect,
                    source,
                    fold: Some((code_id, folded)),
                    ..
                } if *code_id == id => Some((*rect, *folded, *source)),
                _ => None,
            })
        };
        let (mut old_body, was_folded, old_source) = find(old)?;
        let (rect, folded, source) = find(new)?;
        let from = height.unwrap_or(old_body.h);
        if folded == was_folded || (from - rect.h).abs() < 0.5 {
            return None;
        }
        if folded
            && old_source != source
            && let Some(at) = source
        {
            // 光标在开围栏时，旧排版会多出围栏本身的行高（也可能折行）。
            let baseline = |block: &LaidBlock| {
                block.items.iter().find_map(|item| match item {
                    Item::Text {
                        baseline,
                        span: Some(span),
                        ..
                    } if span.source == Some(at) => Some(*baseline),
                    _ => None,
                })
            };
            if let Some((before, after)) = baseline(old).zip(baseline(new)) {
                let extra = (before - old_body.y) - (after - rect.y);
                old_body.y += extra;
                old_body.h -= extra;
            }
        }
        Some(Self {
            block,
            id,
            old: Arc::clone(old),
            old_body,
            rect,
            folded,
            from,
        })
    }

    pub(super) fn height(&self, clock: &crate::app::Clock) -> f32 {
        clock.between(self.from, self.rect.h)
    }
}

/// 刚恢复排版的块原来显示的原文。
pub(crate) struct Leaving {
    /// 块序号（新排版中）。
    pub(crate) block: usize,
    /// 原来的排版。
    pub(crate) old: Arc<LaidBlock>,
    /// 原文所占的项数（其后为渲染结果）。
    pub(crate) items: u32,
    /// 起始时相对新位置向下的偏移（逻辑像素）。
    pub(crate) offset: f32,
}

/// 可编辑的预览中显示原文的块的缓存键；各字段均不变时沿用上一次的排版。
///
/// 包含顶层块、叶子块和文档版本；位于表格或正文中时还包含光标位置（切换单元格需要重排，
/// 正文中光标接触的标记需要显示）；位于代码块的首尾几行时包含所在的行（围栏行需要显示，
/// 见 `LiveLeaf::edge`）。
pub(crate) type LiveKey = (usize, std::ops::Range<usize>, u64, Option<usize>, String);

/// `preedit` 是输入法正在组合的文字，在正文中排入光标所在的行，因此其变化同样需要重排。
pub(crate) fn live_key(live: &crate::app::preview::markdown::LiveLeaf, preedit: &str) -> LiveKey {
    (
        live.block,
        live.leaf.clone(),
        live.revision,
        (live.table || live.prose).then_some(live.at).or(live.edge),
        if live.prose || live.table {
            preedit.to_owned()
        } else {
            String::new()
        },
    )
}

/// 重排之前光标所在的那一行的高度（相对内容顶部，不含留白），重排后据此保持它在屏幕上不动。
///
/// `clicked` 是刚单击放下的光标，与现在的光标相同时返回 `None`。
pub(crate) fn old_caret(
    app: &App,
    old: Option<&Laid>,
    source: usize,
    live: Option<&LiveKey>,
    clicked: Option<usize>,
) -> Option<(usize, f32)> {
    let old = old.filter(|old| {
        old.source == source && old.live.as_ref().map(|k| k.2) == live.map(|k| k.2)
    })?;
    let source = app
        .markdown_live()
        .then(|| app.live_layout_source())
        .flatten()?;
    if clicked == Some(source) && !app.scroll.keyed {
        return None;
    }
    if !app.live_caret_shown() {
        return None;
    }
    let (_, y, h) = old.caret_point(source)?;
    let md = &app.preview.markdown;
    if y + h < md.scroll() || y > md.scroll() + md.area.h {
        return None;
    }
    if let Some(head) = old.sticky_header(md.area, md.scroll(), md.motion.as_ref())
        && old
            .caret_point(source)
            .is_some_and(|point| head.caret_shift(point, old.left, md.area.y - md.scroll()) > 0.0)
    {
        return None;
    }
    old.caret_point(source)
        .map(|(_, y, _)| (source, y - old.pad))
}

/// 重排后光标所在的那一行在屏幕上不动：光标换了叶子块时，上面的块从原文换回排版（或反过来），
/// 高度变了，内容整体上下错开；按光标的新旧高度之差滚动。
pub(crate) fn keep_caret_still(app: &mut App, still: Option<(usize, f32)>, laid: &Laid) {
    let Some((source, before)) = still else {
        return;
    };
    let Some((_, y, _)) = laid.caret_point(source) else {
        return;
    };
    let dy = y - laid.pad - before;
    if dy.abs() >= 0.5 {
        let scroll = app.preview.markdown.scroll();
        app.preview.markdown.scroll_to(scroll + dy);
    }
}

impl Laid {
    /// 输入引发目录重排时，只补偿光标上方未被编辑的目录的高度差。标题自身折行或另起一行仍按
    /// 原来的布局和光标跟随处理。目录的顶层外边距与占位段落相同，直接比较块高即可。
    pub(crate) fn toc_scroll_delta(&self, app: &App, old: &Laid) -> f32 {
        if self.source == old.source
            || self.toc.is_empty()
            || old.toc.is_empty()
            || self.toc == old.toc
        {
            return 0.0;
        }
        let md = &app.preview.markdown;
        let (Some(revision), Some(old_revision), Some(doc), Some((id, before, _))) = (
            self.parsed_revision,
            old.parsed_revision,
            app.editor.active(),
            md.followed,
        ) else {
            return 0.0;
        };
        if revision <= old_revision
            || self.live.is_none()
            || self.key.base != old.key.base
            || md.doc != Some(id)
            || doc.id != id
            || md.align.is_some_and(|(doc, _)| doc == id)
            || md
                .pending_anchor
                .as_ref()
                .is_some_and(|(doc, _)| *doc == id)
            || app.live_find_waiting()
            || app.live_dragging()
        {
            return 0.0;
        }
        let (Some(at), Some(rope)) = (app.live_caret_source(), doc.text().rope()) else {
            return 0.0;
        };
        // 旧解析可能已经落后多版。只在未变前缀内配对占位，跳过改动本身插入或移除的目录。
        let unchanged = rope.char_to_byte(
            doc.unchanged_chars_since(old_revision)
                .min(rope.len_chars()),
        );
        let limit = unchanged.min(before).min(at);
        let dy: f32 = old
            .toc
            .iter()
            .zip(&self.toc)
            .take_while(|(old, new)| old.source == new.source && new.source.end <= limit)
            .map(|(old, new)| new.height - old.height)
            .sum();
        if dy.abs() < 0.5 {
            return 0.0;
        }
        let scroll = md.scroll().min(md.max_scroll());
        if old
            .caret_point(before)
            .is_some_and(|(_, y, h)| y + h > scroll && y < scroll + md.area.h)
        {
            dy
        } else {
            0.0
        }
    }
}

/// 收起的标题下面不显示的顶层块：`folded` 是收起的标题，光标在 `caret` 块时它所在的一节
/// 始终显示。
pub(crate) fn hidden_blocks(
    sections: &[Option<winc_preview::markdown::Section>],
    folded: Option<&HashSet<String>>,
    caret: Option<usize>,
) -> Vec<bool> {
    let mut hidden = vec![false; sections.len()];
    let Some(folded) = folded.filter(|f| !f.is_empty()) else {
        return hidden;
    };
    for (i, section) in sections.iter().enumerate() {
        let Some(section) = section.as_ref().filter(|s| folded.contains(&s.key)) else {
            continue;
        };
        if caret.is_some_and(|c| c > i && c < section.end) {
            continue;
        }
        hidden[i + 1..section.end].fill(true);
    }
    hidden
}

/// 按 `key` 排整份文档，`reuse` 里有同样内容的块直接沿用。
///
/// 可编辑的预览中光标所在的叶子块（`live`）显示原文，这一块不沿用，排出的结果也不留给其他
/// 时候用。
#[allow(clippy::too_many_arguments)]
pub(crate) fn lay_out(
    app: &mut App,
    frame: &mut Frame<'_>,
    parsed: &winc_preview::markdown::Markdown,
    key: Key,
    source: usize,
    sections: Vec<Option<winc_preview::markdown::Section>>,
    live: Option<&crate::app::preview::markdown::LiveLeaf>,
    reuse: Vec<BlockEntry>,
    later: Option<Later<'_>>,
    near: Option<Near>,
    mut work: Work,
    virtual_tocs: HashMap<usize, winc_typeset::VirtualToc>,
) -> Laid {
    let reuse: HashMap<u64, Arc<LaidBlock>> = reuse
        .into_iter()
        .map(|entry| (entry.hash, entry.block))
        .collect();
    // 概览只在真正重排时合成；refresh_near 仅恢复同高度的绘制项，不碰此缓存。
    let overview_on = app.layout.markdown_minimap.w > 0.0;
    let fit_mode = app.config.minimap_mode.unwrap_or_default() == winc_config::MinimapMode::Fit;
    let mut overview = std::mem::take(&mut app.preview.markdown.minimap);
    if overview_on {
        overview.begin_mode(key, parsed.blocks.len(), fit_mode);
    } else {
        overview.clear();
    }
    // 光标所在顶层块现在的原文，和叶子块在其中的范围。
    let raw = live_raw(app, parsed, live);
    let folded = (app.editor.active()).and_then(|d| app.preview.markdown.folds.get(&d.id));
    let hidden = hidden_blocks(&sections, folded, live.map(|l| l.block));
    let numbers = key.headings.then(|| app.heading_numbers(parsed, source));
    let restore = app.preview.markdown.place_blocks();
    let stop_offscreen = app.config.markdown_stop_offscreen_layout == Some(true);
    let near = near.filter(|_| stop_offscreen || parsed.blocks.len() > SHED_BLOCKS);
    let (batch, wanted) = with_cx(app, frame, key, |cx, env| {
        let mut batch = batch::build(
            cx,
            env,
            parsed,
            key,
            raw.as_ref(),
            &reuse,
            later.as_ref(),
            near.as_ref(),
            restore.as_ref(),
            &hidden,
            &mut work,
            virtual_tocs,
            stop_offscreen,
            numbers.as_deref(),
        );
        for (i, entry) in batch.blocks.iter_mut().enumerate() {
            let laid = &mut entry.block;
            let pending = batch.stale.get(i).copied().unwrap_or(false);
            let unresolved = batch.unresolved.get(i).copied().unwrap_or(false);
            let top = batch.tops[i];
            if overview_on && !unresolved {
                use super::minimap::Kind;
                overview.add(
                    i,
                    entry.hash,
                    top,
                    laid,
                    Kind::of(&parsed.blocks[i]),
                    cx.frame,
                );
            }
            let far = near
                .as_ref()
                .is_some_and(|near| !near.holds(i, top, laid.height));
            if far && !pending && raw.as_ref().is_none_or(|r| r.block != i) && !laid.is_shed() {
                *laid = Arc::new(laid.shed());
            }
        }
        cx.memo.sweep(
            batch
                .blocks
                .iter()
                .map(|entry| &*entry.block.memo)
                .chain(work.values().map(|(_, staged)| staged.memo_keys())),
        );
        (batch, std::mem::take(&mut cx.wanted))
    });
    let batch::Batch {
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
    } = batch;
    let mut progress = Progress::new(&blocks, &stale, &unresolved, repeats, gaps, hidden);
    if stop_offscreen {
        progress.prepare_idle(parsed, &app.preview.markdown.toggled);
    }
    for (path, url) in wanted {
        app.request_markdown_image(&path, &url);
    }
    if overview_on {
        overview.finish();
    }
    app.preview.markdown.minimap = overview;
    let toc = (parsed.toc_blocks.iter())
        .map(|&i| TocLayout {
            block: i,
            source: parsed.ranges[i].clone(),
            height: blocks[i].block.height,
        })
        .collect();
    Laid {
        key,
        source,
        parsed_revision: app.preview.markdown.checked,
        toc,
        blocks,
        tops,
        starts,
        chars,
        lines: parsed.lines.clone(),
        ranges: current_ranges(parsed, live),
        live: live.map(|l| live_key(l, app.preedit_at(Focus::Editor))),
        caret: std::cell::Cell::new(None),
        upstream: std::cell::Cell::new(None),
        height: y,
        left: 0.0,
        pad: 0.0,
        bottom_pad: 0.0,
        hscroll: HashMap::new(),
        followed: None,
        stale,
        unresolved,
        work,
        virtual_tocs,
        toc_pending: false,
        stop_offscreen,
        full_layout_requested: false,
        progress,
        near,
        sections,
        sections_source: source,
    }
}

/// 返回各顶层块在当前文字中的范围：解析结果中的范围按光标所在块的增减换算，该块换成现在的
/// 范围。
fn current_ranges(
    parsed: &winc_preview::markdown::Markdown,
    live: Option<&crate::app::preview::markdown::LiveLeaf>,
) -> Vec<std::ops::Range<usize>> {
    let drift = live.map_or(winc_typeset::Drift::NONE, |live| live.drift);
    let mut ranges: Vec<_> = (parsed.ranges.iter())
        .map(|r| drift.moved_start(r.start)..drift.moved(r.end))
        .collect();
    if let Some(live) = live
        && let Some(range) = ranges.get_mut(live.block)
    {
        *range = live.range.clone();
    }
    ranges
}

/// 返回基线在 `baseline`、字号 `size` 的一行字在选中、查找时铺底色的范围：上边缘和高度
/// （逻辑像素）。
///
/// 上边缘在基线之上 1.05 倍字号处，高度取 1.4 倍字号（能覆盖上下标）。
pub(crate) fn line_box(baseline: f32, size: f32) -> (f32, f32) {
    (baseline - size * 1.05, size * 1.4)
}

impl Laid {
    /// 只滚动、跳转到保留的范围（[`Near`]）之外时就地刷新：离开新范围 `near` 的块释放要画的
    /// 项，进入新范围的已释放的块重新排版，其余的块和各块的位置不变。
    ///
    /// 排版条件和文字都未变，重新排出的块高度与释放前相同。光标所在的块（`live`）总是保留；
    /// 收起的一节里的块不排版，仍是高度为 0 的空块。`parsed` 是本次排版所依据的解析结果。
    pub(crate) fn refresh_near(
        &mut self,
        app: &mut App,
        frame: &mut Frame<'_>,
        parsed: &winc_preview::markdown::Markdown,
        live: Option<&crate::app::preview::markdown::LiveLeaf>,
        near: Near,
    ) {
        if self.stop_offscreen {
            self.resume(app, frame, parsed, live, near, &[]);
            return;
        }
        if self.pending() {
            return;
        }
        let caret = live.map(|l| l.block);
        let folded = (app.editor.active()).and_then(|d| app.preview.markdown.folds.get(&d.id));
        let hidden = hidden_blocks(&self.sections, folded, caret);
        if let Some(kept) = self.near.take() {
            for i in self.near_blocks(&kept) {
                let laid = &self.blocks[i].block;
                let keep = hidden[i]
                    || caret == Some(i)
                    || laid.is_shed()
                    || near.holds(i, self.tops[i], laid.height);
                if !keep {
                    self.blocks[i].block = Arc::new(laid.shed());
                }
            }
        }
        let entering: Vec<usize> = (self.near_blocks(&near).into_iter())
            .filter(|&i| {
                !hidden[i] && !self.virtual_tocs.contains_key(&i) && self.blocks[i].block.is_shed()
            })
            .collect();
        if !entering.is_empty() {
            let key = self.key;
            let deadline = app.preview.markdown.catch_up.deadline();
            let numbers = key
                .headings
                .then(|| app.heading_numbers(parsed, self.source));
            let wanted = with_cx(app, frame, key, |cx, env| {
                let mut worked = false;
                for i in entering {
                    let hash = parsed.hashes[i];
                    let number = numbers.as_ref().and_then(|n| n.heading(i));
                    let block = numbers
                        .as_ref()
                        .and_then(|n| n.contents(i))
                        .unwrap_or(&parsed.blocks[i]);
                    // 再次滚回长目录/表格也按同一预算恢复，保留已知高度和文字。
                    if let Some(staged) = winc_typeset::StagedBlock::new(block) {
                        self.work.insert(i, (self.blocks[i].hash, staged));
                        self.stale.resize(self.blocks.len(), false);
                        self.stale[i] = true;
                        self.progress.queue(i);
                        continue;
                    }
                    if worked && std::time::Instant::now() >= deadline {
                        self.stale.resize(self.blocks.len(), false);
                        self.stale[i] = true;
                        self.progress.queue(i);
                        continue;
                    }
                    // 与整篇排版相同：有开合状态的块取它在内容相同的块中的序号。
                    cx.repeat = match has_toggles(block) {
                        true => parsed.hashes[..i].iter().filter(|&&h| h == hash).count() as u32,
                        false => 0,
                    };
                    let laid = lay_block(cx, block, key.width, env, None, number);
                    self.blocks[i].block = Arc::new(laid);
                    self.progress.track_images(i, &self.blocks[i].block);
                    worked = true;
                }
                std::mem::take(&mut cx.wanted)
            });
            for (path, url) in wanted {
                app.request_markdown_image(&path, &url);
            }
        }
        // 释放了要画的项的块不再使用排版缓存，缓存只保留其余的块用到的条目。
        let used = self
            .blocks
            .iter()
            .map(|entry| &*entry.block.memo)
            .chain(self.work.values().map(|(_, staged)| staged.memo_keys()));
        app.preview.markdown.memo.keep_only(used);
        app.preview.markdown.catch_up.pending = self.pending();
        self.near = Some(near);
        self.caret.set(None);
    }

    /// 返回内容坐标在 `near.rows` 中、或序号在 `near.blocks` 中的块，按序号从小到大排列。
    fn near_blocks(&self, near: &Near) -> Vec<usize> {
        let len = self.blocks.len();
        let rows = self.blocks_in(near.rows.0, near.rows.1);
        let picked = (near.blocks.iter()).flat_map(|r| r.start.min(len)..r.end.min(len));
        let mut blocks: Vec<usize> = rows.chain(picked).collect();
        blocks.sort_unstable();
        blocks.dedup();
        blocks
    }

    /// 是否有尚未提交准确文字与几何的占位块。
    pub(crate) fn incomplete(&self) -> bool {
        !self.unresolved.is_empty()
    }

    /// 此块是否有准确的文字和命中区域。
    pub(crate) fn resolved(&self, block: usize) -> bool {
        !self.unresolved.get(block).copied().unwrap_or(false)
    }

    /// 拖动需要已完成且仍保留绘制项的块；占位和正在更新的尺寸均不用于排序。
    pub(super) fn drag_geometry(&self, i: usize) -> bool {
        self.resolved(i)
            && !self.stale.get(i).copied().unwrap_or(false)
            && self
                .blocks
                .get(i)
                .is_some_and(|entry| !entry.block.is_shed())
    }

    /// 返回内容坐标 `y` 所在的顶层块，以及 `y` 到该块上边缘的距离（逻辑像素）。
    pub(crate) fn place_at(&self, y: f32) -> Option<(usize, f32)> {
        let i = self.tops.partition_point(|&t| t <= y).checked_sub(1)?;
        Some((i, y - self.tops[i]))
    }

    /// 返回与内容坐标 `from` 到 `to` 相交的顶层块。
    pub(crate) fn blocks_in(&self, from: f32, to: f32) -> std::ops::Range<usize> {
        let first = self.tops.partition_point(|&t| t <= from).saturating_sub(1);
        first..self.tops.partition_point(|&t| t < to).max(first)
    }

    /// 查找用的文字是否以没有排版文字段的空行结尾。
    pub(crate) fn has_trailing_empty_line(&self) -> bool {
        self.blocks
            .iter()
            .rev()
            .find(|entry| !entry.block.text.is_empty())
            .is_none_or(|entry| entry.block.text.ends_with('\n'))
    }

    /// 只复用已排好的块。按需排版时，即使视口已排完、`pending()` 为假，
    /// 离屏占位和待更新的块仍在 `stale` 中，不能按内容哈希复用。
    pub(crate) fn fresh(&self) -> Vec<BlockEntry> {
        if self.stale.is_empty() {
            return self.blocks.clone();
        }
        let fresh = |i: &usize| !self.stale.get(*i).copied().unwrap_or(false);
        let blocks = (0..self.blocks.len()).filter(fresh);
        blocks.map(|i| self.blocks[i].clone()).collect()
    }

    /// `blocks` 范围里的各顶层块中能选中的文字，逐段返回：所在块的上边缘（相对内容顶部）、在
    /// 整份文字里的起点、横坐标、基线、字号、各字宽度和原文位置，以及所在的块和文字本身。
    pub(crate) fn spans(
        &self,
        blocks: std::ops::Range<usize>,
    ) -> impl Iterator<Item = (f32, usize, f32, f32, f32, &Span, usize, &str)> {
        let blocks = blocks.start.min(self.blocks.len())..blocks.end.min(self.blocks.len());
        self.blocks[blocks.clone()]
            .iter()
            .zip(blocks)
            .flat_map(move |(entry, i)| {
                entry
                    .block
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(move |(k, item)| match item {
                        Item::Text {
                            x,
                            baseline,
                            font,
                            text,
                            span: Some(span),
                            ..
                        } => Some((
                            self.tops[i],
                            self.starts[i] + span.start,
                            *x - self.shift(i, k).0,
                            *baseline,
                            font.size,
                            span,
                            i,
                            &**text,
                        )),
                        _ => None,
                    })
            })
    }

    /// 视口上边缘穿过表格时返回其表头；表格底部把表头推出视口，不改变自然排版。
    pub(crate) fn sticky_header(
        &self,
        area: Rect,
        scroll: f32,
        motion: Option<&super::BlockMotion>,
    ) -> Option<StickyHeader> {
        let origin = area.y + self.pad - scroll;
        let first = self
            .tops
            .partition_point(|&top| origin + top <= area.y)
            .saturating_sub(1);
        let mut found = None;
        for (i, entry) in self.blocks.iter().enumerate().skip(first.saturating_sub(1)) {
            let block = &entry.block;
            let shift = motion.map_or(0.0, |m| m.offset(i));
            let top = origin + self.tops[i];
            if top + shift > area.bottom() {
                break;
            }
            if top + shift + block.height <= area.y {
                continue;
            }
            for &k in &block.tables {
                let k = k as usize;
                let Item::Table {
                    rect,
                    rows,
                    head: Some(items),
                    ..
                } = &block.items[k]
                else {
                    continue;
                };
                let height = rows.first().copied().unwrap_or(0.0);
                // 过高的表头保持自然滚动，避免窄小视口被整个表头占满。
                if height <= 0.0 || height >= area.h {
                    continue;
                }
                let inner = motion
                    .and_then(|m| m.inner(i))
                    .filter(|(first, _)| k >= *first)
                    .map_or(0.0, |(_, dy)| dy);
                let natural = top + rect.y;
                let bottom = top + rect.bottom() + shift + inner;
                if natural + shift + inner >= area.y || bottom <= area.y {
                    continue;
                }
                let y = area.y.min(bottom - height);
                let (off, strip) = self.shift(i, k);
                let strip = strip.unwrap_or(*rect);
                let shown = Rect::new(self.left + strip.x, y, strip.w, height).intersect(area);
                if shown.w <= 0.0 || shown.h <= 0.0 {
                    continue;
                }
                found = Some(StickyHeader {
                    block: i,
                    item: k,
                    items: items.clone(),
                    rect: shown,
                    source: Rect::new(self.left + rect.x - off, natural, rect.w, height),
                    delta: y - natural,
                });
            }
        }
        found
    }

    /// 第 `block` 块第 `item` 项的横向滚动位置（逻辑像素）和所在表格的显示区域（块里的坐标）；
    /// 不在可横向滚动的表格中时为 `(0.0, None)`。
    pub(crate) fn shift(&self, block: usize, item: usize) -> (f32, Option<Rect>) {
        let Some(entry) = self.blocks.get(block) else {
            return (0.0, None);
        };
        let laid = &entry.block;
        laid.scroller_of(item).map_or((0.0, None), |s| {
            (self.hscroll_of(block, s), Some(laid.scrolls[s].rect))
        })
    }

    /// 第 `block` 块第 `scroller` 个可横向滚动的表格当前的滚动位置，限制在可滚动的范围内。
    pub(crate) fn hscroll_of(&self, block: usize, scroller: usize) -> f32 {
        let max = self
            .blocks
            .get(block)
            .and_then(|entry| entry.block.scrolls.get(scroller))
            .map_or(0.0, |s| s.max());
        self.hscroll
            .get(&(block, scroller))
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, max)
    }

    /// 光标（原文位置 `source`）落在可横向滚动的表格中、位于显示区域之外时，横向滚动该表格使
    /// 光标可见。只在光标移动后对齐一次，不干扰用户自行滚动。
    pub(crate) fn follow_caret(&mut self, source: usize) {
        if self.followed == Some(source) {
            return;
        }
        self.followed = Some(source);
        let Some((x, y, _)) = self.caret_point(source) else {
            return;
        };
        let Some(block) = self
            .ranges
            .iter()
            .rposition(|r| r.start <= source && source <= r.end)
        else {
            return;
        };
        let y = y - self.pad - self.tops[block];
        let Some(s) = self.blocks[block]
            .block
            .scrolls
            .iter()
            .position(|s| (s.rect.y..s.rect.bottom()).contains(&y))
        else {
            return;
        };
        let rect = self.blocks[block].block.scrolls[s].rect;
        let max = self.blocks[block].block.scrolls[s].max();
        // 光标两侧至少留出的距离（逻辑像素），与单元格的内边距相近。
        let margin = (self.key.base * 0.8125).round();
        let now = self.hscroll_of(block, s);
        let next = if x < rect.x + margin {
            now - (rect.x + margin - x)
        } else if x > rect.right() - margin {
            now + (x - (rect.right() - margin))
        } else {
            return;
        };
        self.hscroll.insert((block, s), next.clamp(0.0, max));
        // 光标位置按滚动位置算过，滚动后重新计算。
        self.caret.set(None);
    }

    /// 内容坐标 `(x, y)`（相对内容左上角）是否落在表格上；可横向滚动的表格只算显示区域。
    pub(crate) fn table_at(&self, x: f32, y: f32) -> bool {
        self.table_span(y)
            .is_some_and(|(left, right)| (left..=right).contains(&x))
    }

    /// 内容纵坐标 `y`（相对内容顶部）所在行的表格的左右边缘（相对内容左边）；可横向滚动的表格
    /// 取显示区域。该行没有表格时返回 `None`。
    pub(crate) fn table_span(&self, y: f32) -> Option<(f32, f32)> {
        let i = self.tops.partition_point(|&t| t <= y).checked_sub(1)?;
        let block = &self.blocks.get(i)?.block;
        let y = y - self.tops[i];
        (block.items.iter().enumerate()).find_map(|(k, item)| {
            let Item::Table { rect, .. } = item else {
                return None;
            };
            let shown = block
                .scroller_of(k)
                .map_or(*rect, |s| block.scrolls[s].rect);
            (shown.y..shown.bottom())
                .contains(&y)
                .then_some((shown.x, shown.right()))
        })
    }

    /// 内容坐标 `(x, y)`（相对内容左上角）处可横向滚动的表格：（块序号，表格序号，最大滚动距离）。
    pub(crate) fn scroller_at(&self, x: f32, y: f32) -> Option<(usize, usize, f32)> {
        let i = self.tops.partition_point(|&t| t <= y).checked_sub(1)?;
        let block = &self.blocks.get(i)?.block;
        let y = y - self.tops[i];
        block
            .scrolls
            .iter()
            .position(|s| s.rect.contains(x, y))
            .map(|s| (i, s, block.scrolls[s].max()))
    }

    /// 返回第 `at` 个字符所在行在整份文字中的范围（不含换行符）。块内按换行分行，自动换行显示的
    /// 段落算一行。
    pub(crate) fn line_range(&self, at: usize) -> Option<(usize, usize)> {
        let i = self.starts.partition_point(|&s| s <= at).checked_sub(1)?;
        let start = self.starts[i];
        let text: Vec<char> = self.blocks.get(i)?.block.text.chars().collect();
        let here = (at - start).min(text.len());
        let from = (text[..here].iter().rposition(|&c| c == '\n')).map_or(0, |p| p + 1);
        let to = (text[here..].iter().position(|&c| c == '\n')).map_or(text.len(), |p| here + p);
        Some((start + from, start + to))
    }

    /// 若字符范围 `from..to` 完全位于同一个代码块内，返回该代码块在整份文字中的字符范围。
    pub(crate) fn code_range(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let i = self.starts.partition_point(|&s| s <= from).checked_sub(1)?;
        let start = self.starts[i];
        let block = &self.blocks.get(i)?.block;
        if to > start + block.chars {
            return None;
        }
        let (a, b) = (from - start, to - start);
        block.items.iter().find_map(|item| match item {
            Item::Code {
                diagram: false,
                chars,
                ..
            } if !chars.is_empty() && a >= chars.start && b <= chars.end => {
                Some((start + chars.start, start + chars.end))
            }
            _ => None,
        })
    }

    /// 返回整份文字里第 `from` 到 `to` 个字符。
    pub(crate) fn text(&self, from: usize, to: usize) -> String {
        let mut out = String::new();
        let first = self
            .starts
            .partition_point(|&s| s <= from)
            .saturating_sub(1);
        for (i, entry) in self.blocks.iter().enumerate().skip(first) {
            let block = &entry.block;
            let start = self.starts[i];
            if start >= to {
                break;
            }
            let (a, b) = (from.saturating_sub(start), (to - start).min(block.chars));
            out.extend(block.text.chars().skip(a).take(b.saturating_sub(a)));
        }
        out
    }

    /// 只读预览选区对应的首尾原文位置。右端只需越过最后一个字的起点，
    /// 用来测试原文位置是否在范围内，不能直接用作 UTF-8 切片边界。
    pub(super) fn selected_bytes(
        &self,
        selected: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        let mut first = usize::MAX;
        let mut last = 0;
        for (i, entry) in self.blocks.iter().enumerate() {
            let start = self.starts[i];
            if start >= selected.end {
                break;
            }
            if start + entry.block.chars <= selected.start {
                continue;
            }
            if !self.resolved(i) || entry.block.is_shed() || entry.block.virtualized {
                return None;
            }
            let base = self.ranges.get(i)?.start;
            for item in &entry.block.items {
                let Item::Text {
                    text,
                    span: Some(span),
                    ..
                } = item
                else {
                    continue;
                };
                let offset = start + span.start;
                let lo = selected.start.saturating_sub(offset);
                let hi = selected.end.saturating_sub(offset).min(span.advances.len());
                if lo < hi && span.source.is_some() {
                    first = first.min(base + span.source_of(text, lo)?);
                    last = last.max(base + span.source_of(text, hi - 1)? + 1);
                }
            }
        }
        (first < last).then_some(first..last)
    }

    /// 返回源码选区在排版结果中对应的可见纯文本：不含预览隐藏的 Markdown 标记，保留选中
    /// 文字之间的换行。选区内没有可见文字（例如只选了图片或格式标记），或相关块没有完整的
    /// 绘制项（已释放、仅排了目录视口或尚未精排）而无法准确映射时返回 `None`。
    ///
    /// 选区端点是源码中的字符下标；各段文字按 [`Span`] 映射回当前顶层块的范围。
    pub(crate) fn plain_text(
        &self,
        rope: &ropey::Rope,
        selection: winc_core::Selection,
    ) -> Option<String> {
        let len = rope.len_chars();
        let (from, to) = (selection.from().min(len), selection.to().min(len));
        if from >= to {
            return None;
        }
        let (from_byte, to_byte) = (rope.char_to_byte(from), rope.char_to_byte(to));
        let (mut first, mut last) = (usize::MAX, 0usize);
        for (block, entry) in self.blocks.iter().enumerate() {
            let Some(source_range) = self.ranges.get(block) else {
                continue;
            };
            if source_range.end <= from_byte || to_byte <= source_range.start {
                continue;
            }
            if !self.resolved(block) || entry.block.is_shed() || entry.block.virtualized {
                return None;
            }
            let Some(&start) = self.starts.get(block) else {
                continue;
            };
            for item in &entry.block.items {
                let Item::Text {
                    text,
                    span: Some(span),
                    ..
                } = item
                else {
                    continue;
                };
                if span.source.is_none() {
                    continue;
                }
                for (k, _) in text.char_indices().take(span.advances.len()).enumerate() {
                    let Some(local) = span.source_of(text, k) else {
                        continue;
                    };
                    let at = source_range.start + local;
                    if at < from_byte || to_byte <= at {
                        continue;
                    }
                    let index = start + span.start + k;
                    first = first.min(index);
                    last = last.max(index + 1);
                }
            }
        }
        (first < last).then(|| self.text(first, last))
    }

    /// 返回整份文字的字符数。
    pub(crate) fn chars(&self) -> usize {
        self.chars
    }

    /// 原文的行和预览滚动位置的对应点：文首、各块的开头、文末（原文共 `total` 行），行号和
    /// 位置都递增。
    ///
    /// 两点之间按比例算。
    pub(crate) fn sync_points(&self, total: usize) -> Vec<(f32, f32)> {
        let mut points = vec![(0.0, 0.0)];
        for (line, top) in self.lines.iter().zip(&self.tops) {
            let (line, y) = (*line as f32, self.pad + top);
            if points.last().is_some_and(|&(l, py)| line > l && y >= py) {
                points.push((line, y));
            }
        }
        let end = (total.max(1) as f32, self.height());
        if points.last().is_some_and(|&(l, y)| end.0 > l && end.1 >= y) {
            points.push(end);
        }
        points
    }

    /// 原文第 `line` 行（可以是小数）对应的预览滚动位置。
    pub(crate) fn y_of_line(&self, line: f32, total: usize) -> f32 {
        interpolate(&self.sync_points(total), line, false)
    }

    /// 预览滚到 `y` 时对应原文的第几行（小数）。
    pub(crate) fn line_of_y(&self, y: f32, total: usize) -> f32 {
        interpolate(&self.sync_points(total), y, true)
    }

    /// 返回离 [`Laid::caret_point`] 坐标中的点 `(x, y)` 最近的字在原文中的位置（字节偏移）。
    pub(crate) fn source_near(&self, x: f32, y: f32) -> Option<usize> {
        self.hit_source(&hit_in(self, x, y - self.pad, false)?)
    }

    /// 将命中位置换成原文中的字节偏移；生成的文字没有对应字节时取所在块的开头。
    pub(super) fn hit_source(&self, hit: &Hit) -> Option<usize> {
        if self
            .toc
            .binary_search_by_key(&hit.block, |toc| toc.block)
            .is_ok()
        {
            return None;
        }
        Some(self.ranges.get(hit.block)?.start + hit.source.unwrap_or(0))
    }

    /// 原文第 `source` 个字节在预览上的位置（见 [`point_of`]），按上一次的结果缓存。
    pub(crate) fn caret_point(&self, source: usize) -> Option<Point> {
        if let Some((at, point)) = self.caret.get()
            && at == source
        {
            return point;
        }
        let point = point_of(self, source);
        self.caret.set(Some((source, point)));
        point
    }

    /// 返回原文位置在预览中的纵向落点。目录标记定位到生成目录的顶部。
    pub(super) fn navigation_row(&self, source: usize) -> Option<(f32, f32)> {
        self.caret_point(source)
            .map(|(_, y, h)| (y, h))
            .or_else(|| {
                let index = self
                    .toc
                    .partition_point(|toc| self.ranges[toc.block].start <= source);
                let i = self.toc.get(index.checked_sub(1)?)?.block;
                (source <= self.ranges[i].end && !self.progress.hidden[i])
                    .then_some((self.tops[i] + self.pad, 0.0))
            })
    }

    /// 指定应画在上一显示行末尾的光标位置（原文字节偏移，没有时为 `None`）。
    ///
    /// 折行处的原文位置同时是上一行的末尾和下一行的开头，[`point_of`] 默认取下一行的开头；
    /// 按 End 移到行尾后光标应留在本行。
    pub(crate) fn set_upstream(&self, source: Option<usize>) {
        if self.upstream.replace(source) != source {
            self.caret.set(None);
        }
    }

    /// 正文一栏的宽度（逻辑像素）。
    pub(crate) fn width(&self) -> f32 {
        self.key.width
    }

    /// 内容总高度（含顶部和底部留白）。
    ///
    /// 分栏对齐滚动时判断排版变了没有。
    pub(crate) fn height(&self) -> f32 {
        self.height + self.pad + self.bottom_pad
    }
}

/// 在递增的对应点 `(行, 位置)` 之间按比例换算：`inverse` 为假时由行算位置，为真时反过来。
pub(crate) fn interpolate(points: &[(f32, f32)], at: f32, inverse: bool) -> f32 {
    let key = |p: &(f32, f32)| if inverse { p.1 } else { p.0 };
    let value = |p: &(f32, f32)| if inverse { p.0 } else { p.1 };
    let i = points.partition_point(|p| key(p) <= at);
    match (i.checked_sub(1).map(|i| &points[i]), points.get(i)) {
        (Some(a), Some(b)) if key(b) > key(a) => {
            value(a) + (at - key(a)) / (key(b) - key(a)) * (value(b) - value(a))
        }
        (Some(a), _) => value(a),
        (None, _) => 0.0,
    }
}

/// 预览上窗口坐标 `(x, y)`（逻辑像素）处是整份文字里的第几个字符（落在两个字中间时取
/// 近的那边）；不在字上时取同一行最近的字，不在任何一行上时取上下最近的一行。
pub(crate) fn offset_at(app: &App, x: f32, y: f32) -> Option<usize> {
    hit(app, x, y, false).map(|hit| hit.offset)
}

/// 窗口坐标 `(x, y)` 是否落在预览的内容一栏内（左右各放宽 [`CONTENT_SLACK`]），或落在超出
/// 一栏、占用两侧留白的表格上。
///
/// 内容一栏两侧的空白不对应任何文字：在那里按下鼠标不放光标、不开始选字。
pub(crate) fn in_content(app: &App, x: f32, y: f32) -> bool {
    let (area, scroll) = (app.preview.markdown.area, app.preview.markdown.scroll());
    app.preview.markdown.layout.as_ref().is_none_or(|laid| {
        if laid
            .sticky_header(area, scroll, app.preview.markdown.motion.as_ref())
            .is_some_and(|head| head.rect.contains(x, y))
        {
            return true;
        }
        let left = laid.left - CONTENT_SLACK;
        let right = laid.left + laid.key.width + CONTENT_SLACK;
        let (cx, cy) = (x - laid.left, y - (area.y + laid.pad - scroll));
        (left..=right).contains(&x) || laid.table_at(cx, cy)
    })
}

/// 内容一栏两侧仍按点在文字上处理的宽度（逻辑像素）：点在行首稍左处仍能把光标放到
/// 行首。
pub(crate) const CONTENT_SLACK: f32 = 12.0;

/// 预览上窗口坐标 `(x, y)` 处的字（取法同 [`offset_at`]）在原文中的位置（字节偏移）。
///
/// 由原文生成、没有对应原文的文字（提示块的标题）取所在顶层块的开头。
pub(crate) fn source_at(app: &App, x: f32, y: f32) -> Option<usize> {
    let laid = app.preview.markdown.layout.as_ref()?;
    laid.hit_source(&hit(app, x, y, false)?)
}

/// 目录留白属于导航区域。条目的链接由鼠标命中分发，文本点击保留已有光标和选区。
pub(super) fn contents_at(app: &App, x: f32, y: f32) -> bool {
    let md = &app.preview.markdown;
    let Some(laid) = md.layout.as_ref().filter(|laid| !laid.toc.is_empty()) else {
        return false;
    };
    let y = natural_y(app, x, y) - (md.area.y + laid.pad - md.scroll());
    laid.place_at(y).is_some_and(|(i, offset)| {
        offset < laid.blocks[i].block.height
            && laid.toc.binary_search_by_key(&i, |toc| toc.block).is_ok()
    })
}

/// 键盘按自然排版寻找相邻字，不把被吸顶层遮住的正文行映射到表头。
///
/// 提示块标题等生成文字无法直接编辑，命中时取同块首个有原文位置的文字。鼠标仍由
/// [`source_at`] 定位到块首；键盘不能停在隐藏标记上、却把光标画到正文中。
pub(super) fn source_at_natural(app: &App, x: f32, y: f32) -> Option<usize> {
    let hit = hit_natural(app, x, y, false)?;
    let laid = app.preview.markdown.layout.as_ref()?;
    let source = hit.source.or_else(|| {
        laid.spans(hit.block..hit.block + 1)
            .find_map(|(.., span, _, text)| span.source_of(text, 0))
    })?;
    Some(laid.ranges.get(hit.block)?.start + source)
}

/// 把窗口坐标 `(x, y)` 处可横向滚动的表格横向滚动 `dx`（逻辑像素，向右滚动为负），返回是否
/// 滚动了；该处没有可滚动的表格时返回 `false`，由调用方按竖直方向滚动预览。
pub(crate) fn scroll_table(app: &mut App, x: f32, y: f32, dx: f32) -> bool {
    let y = natural_y(app, x, y);
    let (area, scroll) = (app.preview.markdown.area, app.preview.markdown.scroll());
    let Some(laid) = app.preview.markdown.layout.as_mut() else {
        return false;
    };
    let (cx, cy) = (x - laid.left, y - (area.y + laid.pad - scroll));
    let Some((block, s, max)) = laid.scroller_at(cx, cy).filter(|&(.., max)| max > 0.0) else {
        return false;
    };
    let now = laid.hscroll_of(block, s);
    laid.hscroll.insert((block, s), (now - dx).clamp(0.0, max));
    app.preview.markdown.last_table = Some((block, s));
    app.request_redraw();
    true
}

/// 鼠标落在的字：在整份文字里的位置、所在的顶层块、在原文中的位置（相对顶层块）。
pub(super) struct Hit {
    pub(super) offset: usize,
    pub(super) block: usize,
    pub(super) source: Option<usize>,
}

/// 返回鼠标位置（在块 `blocks` 中，内容坐标）下的表格单元格：所在的块及单元格范围（块内坐标）。
pub(crate) fn table_cell(
    laid: &Laid,
    blocks: std::ops::Range<usize>,
    x: f32,
    y: f32,
) -> Option<(usize, Rect)> {
    for block in blocks {
        let y = y - laid.tops[block];
        for (k, item) in laid.blocks[block].block.items.iter().enumerate() {
            let Item::Table {
                rect, cols, rows, ..
            } = item
            else {
                continue;
            };
            // 可横向滚动的表格：只认显示区域内的点，单元格按滚动位置左移。
            let (off, strip) = laid.shift(block, k);
            if strip.is_some_and(|s| !s.contains(x, y)) {
                continue;
            }
            let rect = &Rect::new(rect.x - off, rect.y, rect.w, rect.h);
            if !rect.contains(x, y) {
                continue;
            }
            let (mut right, mut bottom) = (rect.x, rect.y);
            let c = cols.iter().position(|w| {
                right += w;
                x < right
            })?;
            let r = rows.iter().position(|h| {
                bottom += h;
                y < bottom
            })?;
            let cell = Rect::new(right - cols[c], bottom - rows[r], cols[c], rows[r]);
            return Some((block, cell));
        }
    }
    None
}

/// 吸顶表头上的点还原到自然表头位置，供选字、右键和横向滚动共用。
pub(crate) fn natural_y(app: &App, x: f32, y: f32) -> f32 {
    let md = &app.preview.markdown;
    md.layout
        .as_ref()
        .and_then(|laid| laid.sticky_header(md.area, md.scroll(), md.motion.as_ref()))
        .filter(|head| head.rect.contains(x, y))
        .map_or(y, |head| y - head.delta)
}

pub(super) fn hit(app: &App, x: f32, y: f32, character: bool) -> Option<Hit> {
    hit_natural(app, x, natural_y(app, x, y), character)
}

fn hit_natural(app: &App, x: f32, y: f32, character: bool) -> Option<Hit> {
    let laid = app.preview.markdown.layout.as_ref()?;
    let origin = app.preview.markdown.area.y + laid.pad - app.preview.markdown.scroll();
    hit_in(laid, x - laid.left, y - origin, character)
}

/// 返回排入正文的输入法组字中第 `k` 个字之前的位置（`k` 等于组字的字数 `count` 时是末尾），
/// 量法同 [`point_of`]；找不到组字时为 `None`。
///
/// 组字的字都对应光标的原文位置 `source`（见 `reveal`）；折行时组字分在几段中，按先后逐字查找。
pub(crate) fn preedit_point(laid: &Laid, source: usize, k: usize, count: usize) -> Option<Point> {
    let block = (laid.ranges.iter()).rposition(|r| r.start <= source && source <= r.end)?;
    let at = source - laid.ranges[block].start;
    let mut seen = 0;
    for (top, _, x, baseline, size, span, _, text) in laid.spans(block..block + 1) {
        let mut left = x;
        for (j, advance) in span.advances.iter().enumerate() {
            if span.source_of(text, j) == Some(at) {
                // 第 `k` 个字之前，或末尾的字之后。
                let x = match seen == k {
                    true => Some(left),
                    false => (seen + 1 == count && k == count).then_some(left + advance),
                };
                if let Some(x) = x {
                    let (y, h) = line_box(top + baseline, size);
                    return Some((x, laid.pad + y, h));
                }
                seen += 1;
            }
            left += advance;
        }
    }
    None
}

/// 返回原文位置 `source` 处（取法同 [`point_of`]）文字的字体、模拟粗斜体和字号。
///
/// 输入法组字的文字按此样式绘制。
pub(crate) fn font_at(laid: &Laid, source: usize) -> Option<cpui_render::Font> {
    let block = laid
        .ranges
        .iter()
        .rposition(|r| r.start <= source && source <= r.end)?;
    let source = source - laid.ranges[block].start;
    laid.blocks[block]
        .block
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                font,
                span: Some(span),
                ..
            } => span
                .source
                .filter(|&s| s as usize <= source)
                .map(|s| (s, *font)),
            _ => None,
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, font)| font)
}

/// 整份文字里第 `offset` 个字符所在那一行的上边缘（和滚动位置同一个量法）。
pub(crate) fn offset_top(app: &App, offset: usize) -> Option<f32> {
    let laid = app.preview.markdown.layout.as_ref()?;
    if offset == laid.chars && laid.has_trailing_empty_line() {
        return Some(laid.pad + laid.height);
    }
    let i = laid
        .starts
        .partition_point(|&s| s <= offset)
        .saturating_sub(1);
    let block = &laid.blocks.get(i)?.block;
    if let Some(toc) = laid.virtual_tocs.get(&i) {
        return Some(laid.pad + laid.tops[i] + toc.offset_top(offset - laid.starts[i]));
    }
    // 要画的项已经释放的块按字符在块中的比例估计，滚动到附近后重新排版。
    if block.is_shed() {
        let part = (offset - laid.starts[i]) as f32 / block.chars.max(1) as f32;
        return Some(laid.pad + laid.tops[i] + block.height * part.min(1.0));
    }
    let mut boundary = None;
    for (top, start, _, baseline, size, span, ..) in laid.spans(i..i + 1) {
        let end = start + span.advances.len();
        if offset <= end {
            let y = laid.pad + line_box(top + baseline, size).0;
            if offset < end {
                return Some(y);
            }
            boundary = Some(y);
        }
    }
    boundary
}

/// 整份文字（各块的文字连起来），预览里查找用。
pub(crate) fn full_text(app: &App) -> Option<String> {
    let laid = app.preview.markdown.layout.as_ref()?;
    (!laid.incomplete()).then(|| laid.blocks.iter().map(|entry| &*entry.block.text).collect())
}

/// 复制按钮的「链接」地址前缀，后面接 `hits.markdown_copies` 中的下标：点击时把代码放进剪贴板。
///
/// 开头的 `\u{1}` 不是合法的 URL 字符，用来和文档里的真实链接区分。
pub(crate) const COPY: &str = "\u{1}copy:";

/// 图的全屏按钮的「链接」地址：点击后全屏查看 `MarkdownPreview::expand` 中的图。
pub(crate) const EXPAND: &str = "\u{1}expand";

/// 代码块的「在终端中运行」按钮的「链接」地址前缀，后面接 `hits.markdown_copies` 中的下标：
/// 点击后把对应代码块的代码送到终端执行（见 `App::run_in_terminal`）。
pub(crate) const RUN: &str = "\u{1}run:";

/// 勾选框链接的地址前缀，其后为 `[ ]` 在原文中的位置（字节偏移）；点击时切换勾选状态。
pub(crate) const TASK: &str = "\u{1}task:";
/// 代码块语言按钮链接的地址前缀，其后为代码块在原文中的位置（字节偏移）；点击时弹出语言菜单。
pub(crate) const CODE_LANGUAGE: &str = "\u{1}code-language:";
/// 切换代码块自动换行的预览链接。
pub(crate) const CODE_WRAP: &str = "\u{1}code-wrap";
/// 标题折叠箭头的地址前缀，其后为标题的键（`Section::key`）；点击时收起或展开这一节。
pub(crate) const FOLD: &str = "\u{1}fold:";
/// 表格工具栏按钮链接的地址前缀，其后为操作名（见 [`table_tools`]）。
pub(crate) const TABLE: &str = "\u{1}table:";

/// 锚点 `anchor`（`[跳转](#标题)` 里 `#` 后面的部分）在内容里的上边缘和高度（逻辑像素），
/// 找不到时返回 `None`。脚注引用是编号所在那一行，脚注是整条脚注，标题是标题自身，HTML 写的
/// 锚点是所在的标题或段落。
///
/// `anchor` 先做百分号解码再转小写；以 `fnref-` 开头的锚点指向引用脚注的编号。
pub(crate) fn anchor_box(app: &App, anchor: &str) -> Option<(f32, f32)> {
    let laid = app.preview.markdown.layout.as_ref()?;
    let anchor = crate::app::preview::markdown::percent_decode(anchor).to_lowercase();
    // 脚注末尾的 ↩ 跳回正文里第一次引用该脚注的位置，即链到脚注的编号。
    let reference = anchor.strip_prefix("fnref-").map(|n| format!("#fn-{n}"));
    laid.blocks.iter().zip(&laid.tops).find_map(|(entry, top)| {
        let block = &entry.block;
        let (y, h) = match &reference {
            Some(url) => block.link_box(url),
            None => block
                .anchors
                .iter()
                .find(|(slug, ..)| *slug == anchor)
                .map(|(_, y, h)| (*y, *h)),
        }?;
        Some((top + y, h))
    })
}

/// `block` 中次要色 `muted` 的非空文字项（标记）：（序号，文字）。
fn marks(block: &LaidBlock, muted: Color) -> Vec<(usize, &str)> {
    let mut marks = Vec::new();
    for (k, item) in block.items.iter().enumerate() {
        if let Item::Text { text, color, .. } = item
            && *color == muted
            && !text.trim().is_empty()
        {
            marks.push((k, &**text));
        }
    }
    marks
}

/// 可编辑的预览左侧写行号的各显示行：原文行号（从 0 起）和显示行的基线（相对内容顶部）。
///
/// 只看上下范围与 `view`（相对内容顶部）相交的顶层块。显示行从原文一行的开头排起（之前只有
/// `#`、`>`、列表记号、`|` 这类标记）时才写行号：段落里几行原文连成一段文字，折行和连上的
/// 各行不对应显示行，只写段落第一行的行号。`rope` 是排版所依据的原文。
pub(crate) fn source_lines(
    laid: &Laid,
    rope: &ropey::Rope,
    view: std::ops::Range<f32>,
) -> Vec<(usize, f32)> {
    let first = laid
        .tops
        .partition_point(|&t| t <= view.start)
        .saturating_sub(1);
    let last = laid.tops.partition_point(|&t| t < view.end);
    // 每个显示行最左边的一段：（基线，横坐标，在原文中的位置）。
    let mut rows: Vec<(f32, f32, usize)> = Vec::new();
    for (top, _, x, baseline, _, span, block, _) in laid.spans(first..last) {
        let (Some(start), Some(range)) = (span.source, laid.ranges.get(block)) else {
            continue;
        };
        let y = top + baseline;
        if (view.start..=view.end).contains(&y) {
            rows.push((y, x, (range.start + start as usize).min(rope.len_bytes())));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    rows.dedup_by(|b, a| (a.0 - b.0).abs() < 0.5);
    rows.into_iter()
        .filter_map(|(y, _, from)| {
            // 解析之后又输入了文字时，记下的位置可能落在多字节字符中间：先对齐到字符边界。
            let from = rope.char_to_byte(rope.byte_to_char(from));
            let line = rope.byte_to_line(from);
            let prefix = rope.byte_slice(rope.line_to_byte(line)..from);
            prefix.chars().all(is_markup).then_some((line, y))
        })
        .collect()
}

/// `c` 是否可以出现在一行原文开头、正文之前的标记中：缩进、标题的 `#`、引用的 `>`、列表的
/// 记号和序号、任务框、表格的 `|`。
fn is_markup(c: char) -> bool {
    c.is_ascii_digit()
        || matches!(
            c,
            ' ' | '\t' | '#' | '>' | '-' | '*' | '+' | '.' | ')' | '|' | '[' | ']' | 'x' | 'X'
        )
}
