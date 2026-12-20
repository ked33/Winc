//! 可编辑预览的查找定位。匹配以原文位置标识，像素目标随预览排版更新。

use cpui_render::Rect;
use winc_editor::{DocumentId, panes::PaneId};

use super::{
    App,
    laid::{self, Laid, line_box},
};
use crate::app::animation::{SCROLL_GLIDE, ease_out};
use crate::app::scroll::editor::GLIDE_MIN_ROWS;
use crate::app::{Clock, ScrollTarget};

#[derive(Clone, Copy)]
pub(in crate::app) struct LiveFind {
    document: DocumentId,
    revision: u64,
    pane: PaneId,
    range: (usize, usize),
    scroll: Option<FindScroll>,
}

#[derive(Clone, Copy)]
struct FindScroll {
    first: usize,
    last: usize,
    /// 起跳时为吸顶表头留出空间，途经其他表格时对齐基准保持稳定。
    sticky: f32,
    to: f32,
    clock: Option<Clock>,
    /// 上一帧采样的线性时间进度。校正视口后沿剩余曲线继续，截止时间不变。
    progress: f32,
}

fn find_goal(area: Rect, bar: Rect, sticky: f32, (y, h): (f32, f32), bottom: f32) -> (f32, f32) {
    let covered = if bar.h > 0.0 && bar.x < area.right() && bar.right() > area.x {
        (bar.bottom() - area.y + 8.0).clamp(0.0, area.h)
    } else {
        0.0
    };
    let top = covered.max(sticky);
    let available = (area.h - top).max(h);
    // 跨行匹配能放下一屏时整体居中，太长时居中开头所在行。
    let height = if bottom - y <= available {
        (bottom - y).max(h)
    } else {
        h
    };
    (y + height / 2.0 - top - available / 2.0, covered)
}

/// 首行按预览排版判断；同一原文行折成的后续显示行不能借用首行留白。
fn first_display_row(laid: &Laid, (y, h): (f32, f32)) -> bool {
    if !laid.resolved(0) {
        return false;
    }
    // 绘制顺序不保证纵向有序，使用最早的逻辑文字作为固定首行锚点。
    let first = laid.spans(0..1).min_by_key(|(_, start, ..)| *start);
    let bounds = if let Some((offset, _, _, baseline, size, ..)) = first {
        let baseline = offset + baseline;
        // SUP/SUB 同排最多相差 0.5 倍正文大小，字号至少为正文的 0.75 倍。
        let tolerance = |other: f32| size.max(other) * (2.0 / 3.0) + 0.5;
        let natural_y = y - laid.pad;
        if h > 0.0 {
            // line_box 的基线偏移/高度为 1.05/1.4，用基线区分相互重叠的相邻行框。
            let current_baseline = natural_y + h * 0.75;
            return (current_baseline - baseline).abs() <= tolerance(h / 1.4);
        }
        let (mut top, height) = line_box(baseline, size);
        let mut bottom = top + height;
        let mut next_row = f32::INFINITY;
        // 始终与首行基线比较，不能按相交行框逐次扩大，否则短行距会合并后续所有折行。
        for (offset, _, _, next_baseline, next_size, ..) in laid.spans(0..1) {
            let next_baseline = offset + next_baseline;
            let (next, height) = line_box(next_baseline, next_size);
            if (next_baseline - baseline).abs() <= tolerance(next_size) {
                top = top.min(next);
                bottom = bottom.max(next + height);
            } else if next_baseline > baseline {
                next_row = next_row.min(next);
            }
        }
        // 只读预览只有行顶坐标，相邻字形框即使重叠，也不能把下一行顶部算作首行。
        Some((top, bottom.min(next_row)))
    } else {
        // 分隔线、图片和生成目录可能没有文字 span，沿用其明确的首原文锚点。
        laid.ranges.first().and_then(|range| {
            laid.navigation_row(range.start).map(|(top, height)| {
                let top = top - laid.pad;
                (top, top + height)
            })
        })
    };
    let Some((top, bottom)) = bounds else {
        return false;
    };
    let y = y - laid.pad;
    if bottom <= top {
        (y - top).abs() <= 0.5
    } else if h <= 0.0 {
        y >= top - 0.5 && y < bottom - 0.5
    } else {
        y < bottom - 0.5 && y + h > top + 0.5
    }
}

impl App {
    fn live_find_needs_top_inset(
        &self,
        document: DocumentId,
        range: (usize, usize),
        first_row: bool,
    ) -> bool {
        self.markdown_live()
            && self.bars.find.open
            && self.layout.search.h > 0.0
            && !self.bars.search.query.is_empty()
            && self.bars.search.total_matches() > 0
            && self.bars.search.current_match() == Some(range)
            && self.editor.active().is_some_and(|doc| {
                doc.id == document
                    && self.bars.search.is_for(doc)
                    && (doc.selection.from(), doc.selection.to()) == range
            })
            && first_row
    }

    /// 当前结果是否位于准确排版的首显示行；不依赖跳转动画请求的生存期。
    pub(crate) fn markdown_find_first_row(&self) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !self.bars.search.is_for(doc) {
            return false;
        }
        let Some((start, _)) = self.bars.search.current_match() else {
            return false;
        };
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id) || md.checked != Some(doc.revision) {
            return false;
        }
        let (Some(rope), Some(laid)) = (doc.text().rope(), md.layout.as_ref()) else {
            return false;
        };
        if laid.source != md.parse_serial {
            return false;
        }
        let byte = rope.char_to_byte(start.min(rope.len_chars()));
        laid.navigation_row(byte)
            .is_some_and(|point| first_display_row(laid, point))
    }

    /// 锁定预览与分栏预览在已显示的文字中查找，使用合成文档的字符偏移。
    pub(crate) fn markdown_rendered_find_first_row(&self) -> bool {
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let Some(range) = self.bars.search.current_match() else {
            return false;
        };
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id)
            || md.checked != Some(doc.revision)
            || md.selection.map(|(a, b)| (a.min(b), a.max(b))) != Some(range)
            || !md
                .find_doc
                .as_ref()
                .is_some_and(|find_doc| self.bars.search.is_for(find_doc))
        {
            return false;
        }
        let Some(laid) = md
            .layout
            .as_ref()
            .filter(|laid| laid.source == md.parse_serial)
        else {
            return false;
        };
        laid::offset_top(self, range.0).is_some_and(|y| first_display_row(laid, (y, 0.0)))
    }

    /// 重排后只复核已由真实导航建立的留白，避免首行折成后行时保留旧空间。
    pub(crate) fn finish_rendered_find_inset(&mut self) {
        if !self.markdown_focused() {
            return;
        }
        let Some(owner) = self
            .editor
            .active()
            .map(|doc| (doc.id, self.editor.panes.focused))
        else {
            return;
        };
        if self.bars.find.top_inset == Some(owner) {
            let needed = self.find_top_inset_active();
            self.update_live_find_top_inset(owner, needed);
        }
    }

    /// 已匹配并实际定位到首显示行时增加顶部空间；导航结束后仍验证当前匹配。
    pub(in crate::app) fn update_live_find_top_inset(
        &mut self,
        owner: (DocumentId, PaneId),
        needed: bool,
    ) {
        let inset = needed.then_some(owner);
        if self.bars.find.top_inset != inset {
            self.bars.find.top_inset = inset;
            // 排版在绘制中取得，下一帧应用新留白，不能在这里重新测量字体。
            self.request_redraw();
        }
    }

    /// 查询自动选中首个结果、回车再次命中同一个结果都应重新定位。
    pub(in crate::app) fn reveal_live_find_match(&mut self, start: usize, end: usize) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        let find = LiveFind {
            document: doc.id,
            revision: doc.revision,
            pane: self.editor.panes.focused,
            range: (start, end),
            scroll: None,
        };
        // 已有当前文档的准确排版时，先采用其首行坐标，避免查询后先画一帧被工具栏挡住的结果。
        let position = doc.text().rope().and_then(|rope| {
            let md = &self.preview.markdown;
            if md.doc != Some(find.document) || md.checked != Some(find.revision) {
                return None;
            }
            let laid = md.layout.as_ref()?;
            if laid.source != md.parse_serial {
                return None;
            }
            let byte = rope.char_to_byte(start.min(rope.len_chars()));
            let point = laid.navigation_row(byte)?;
            Some(first_display_row(laid, point))
        });
        let inset = position.is_some_and(|first_row| {
            self.live_find_needs_top_inset(find.document, find.range, first_row)
        });
        self.update_live_find_top_inset((find.document, find.pane), inset);
        self.settle_glide_of(ScrollTarget::Markdown);
        let md = &mut self.preview.markdown;
        md.cancel_place();
        md.cancel_caret_alignment();
        md.editing = Some(find.document);
        md.line_end = None;
        self.bars.find.live_match = Some(find);
        if let Some(trace) = self.bars.find.trace() {
            trace.event(
                "live_queued",
                format_args!(
                    "document={} revision={} start={start} end={end}",
                    find.document.0, find.revision
                ),
            );
        }
        self.request_redraw();
        true
    }

    /// 跳转期间预览保存的就是绘制位置，取消后可直接从当前位置继续滚动。
    pub(in crate::app) fn cancel_live_find_match(&mut self) {
        self.bars.find.live_match = None;
    }

    fn live_find_in_pane(&self) -> Option<&LiveFind> {
        self.bars
            .find
            .live_match
            .as_ref()
            .filter(|find| find.pane == self.editor.panes.focused)
    }

    pub(crate) fn live_find_waiting(&self) -> bool {
        self.live_find_in_pane().is_some()
    }

    pub(in crate::app) fn live_find_scrolling(&self) -> bool {
        self.live_find_in_pane().is_some_and(|find| {
            let area = self.layout.markdown_content();
            find.scroll.is_some() && area.w > 0.0 && area.h > 0.0
        })
    }

    fn validate_live_find_match(&mut self, find: LiveFind) -> bool {
        let live = self.markdown_live();
        let active = self.editor.active();
        if !live
            || find.pane != self.editor.panes.focused
            || !active.is_some_and(|doc| {
                doc.id == find.document
                    && doc.revision == find.revision
                    && (doc.selection.from(), doc.selection.to()) == find.range
            })
        {
            if let Some(trace) = self.bars.find.trace() {
                trace.event(
                    "live_cancelled",
                    format_args!(
                        "live={live} expected=({},{},{:?},{:?}) actual={:?}",
                        find.document.0,
                        find.revision,
                        find.pane,
                        find.range,
                        active.map(|doc| (
                            doc.id.0,
                            doc.revision,
                            self.editor.panes.focused,
                            doc.selection.from(),
                            doc.selection.to()
                        )),
                    ),
                );
            }
            self.cancel_live_find_match();
            return false;
        }
        true
    }

    /// 绘制前采用上次排版给出的目标，视口补偿后的坐标即是本帧的起点。
    pub(in crate::app) fn advance_live_find_scroll(&mut self) {
        let Some(mut find) = self.bars.find.live_match else {
            return;
        };
        if !self.validate_live_find_match(find) {
            return;
        }
        let Some(scroll) = &mut find.scroll else {
            return;
        };
        let clock = scroll.clock;
        #[cfg(test)]
        let clock = clock.map(|clock| self.bars.find.live_find_clock.unwrap_or(clock));
        let progress = if self.smooth_scrolling() {
            clock.map_or(1.0, |clock| clock.linear())
        } else {
            1.0
        };
        let md = &mut self.preview.markdown;
        if md.doc != Some(find.document) {
            return;
        }
        let from = md.scroll();
        let shown = if progress >= 1.0 {
            scroll.clock = None;
            scroll.to
        } else {
            // 三次缓出曲线的余段，按剩余时间归一化后仍为三次缓出。
            let step = (progress - scroll.progress) / (1.0 - scroll.progress);
            from + (scroll.to - from) * ease_out(step.clamp(0.0, 1.0))
        };
        scroll.progress = progress;
        md.set_scroll(shown.clamp(0.0, md.max_scroll()));
        self.bars.find.live_match = Some(find);
    }

    /// 排版、首次对齐和阅读位置恢复之后，取得匹配位置并启动查找跳转。
    pub(crate) fn apply_live_find_match(&mut self) {
        let Some(mut find) = self
            .live_find_in_pane()
            .copied()
            .filter(|find| find.scroll.is_none())
        else {
            return;
        };
        if !self.validate_live_find_match(find) {
            return;
        }
        let Some(rope) = self.editor.active().and_then(|doc| doc.text().rope()) else {
            if let Some(trace) = self.bars.find.trace() {
                trace.event("live_cancelled", format_args!("reason=no_source_rope"));
            }
            self.cancel_live_find_match();
            return;
        };
        let (start, end) = find.range;
        let byte = |pos: usize| rope.char_to_byte(pos.min(rope.len_chars()));
        let (first, last, head) = (
            byte(start),
            byte(end.saturating_sub(1).max(start)),
            byte(end),
        );
        let layout_head = self.live_layout_source().unwrap_or(head);
        let md = &mut self.preview.markdown;
        // 后台解析尚未追上当前文档时保留请求，避免按旧排版的位置跳转。
        if md.doc != Some(find.document) || md.checked != Some(find.revision) {
            if let Some(trace) = self.bars.find.trace() {
                trace.waiting(
                    "live_wait_parse",
                    format_args!(
                        "expected=({},{}) actual=({:?},{:?})",
                        find.document.0,
                        find.revision,
                        md.doc.map(|id| id.0),
                        md.checked
                    ),
                );
            }
            return;
        }
        let from = md.scroll();
        let max = md.max_scroll();
        let Some(laid) = md.layout.as_mut() else {
            if let Some(trace) = self.bars.find.trace() {
                trace.waiting("live_wait_layout", format_args!("layout_present=false"));
            }
            return;
        };
        // 显式定位时，横向滚动表格使匹配开头可见。之后仍记住原有光标位置。
        laid.followed = None;
        laid.caret.set(None);
        laid.follow_caret(layout_head);
        laid.follow_caret(first);
        laid.followed = Some(layout_head);
        let point = laid.navigation_row(first);
        if let Some(trace) = self.bars.find.trace() {
            let block = laid
                .ranges
                .iter()
                .rposition(|range| range.start <= first && first <= range.end);
            let layout_state = block.and_then(|i| {
                let entry = laid.blocks.get(i)?;
                Some((
                    laid.resolved(i),
                    laid.stale.get(i).copied().unwrap_or(false),
                    entry.block.is_shed(),
                    entry.block.items.len(),
                ))
            });
            trace.event(
                "live_coordinates",
                format_args!(
                    "start_byte={first} last_byte={last} head_byte={head} layout_head={layout_head} parse_serial={} block={block:?} block_resolved_stale_shed_items={layout_state:?} incomplete={} point={point:?}",
                    md.parse_serial,
                    laid.incomplete(),
                ),
            );
        }
        let Some((y, h)) = point else {
            if !laid.pending() {
                if let Some(trace) = self.bars.find.trace() {
                    trace.event("live_dropped", format_args!("reason=no_coordinates"));
                }
                self.update_live_find_top_inset((find.document, find.pane), false);
                self.cancel_live_find_match();
            }
            return;
        };
        let bottom = laid.navigation_row(last).map_or(y + h, |(y, h)| y + h);
        let sticky = laid
            .sticky_header(md.area, from, None)
            .map_or(0.0, |header| header.rect.h);
        let first_row = first_display_row(laid, (y, h));
        let (requested, covered) = find_goal(md.area, self.layout.search, sticky, (y, h), bottom);
        let to = requested.clamp(0.0, max);
        let inset = self.live_find_needs_top_inset(find.document, find.range, first_row);
        self.update_live_find_top_inset((find.document, find.pane), inset);
        let min = GLIDE_MIN_ROWS as f32 * self.fonts.line_height;
        let clock = if (to - from).abs() >= min {
            let clock = self.scroll_clock(SCROLL_GLIDE);
            #[cfg(test)]
            let clock = self.bars.find.live_find_clock.or(clock);
            clock
        } else {
            None
        };
        let direct = clock.is_none();
        let md = &mut self.preview.markdown;
        if direct {
            md.set_scroll(to);
        }
        md.followed = Some((find.document, head, find.revision));
        md.motion = None;
        find.scroll = Some(FindScroll {
            first,
            last,
            sticky,
            to,
            clock,
            progress: if direct { 1.0 } else { 0.0 },
        });
        self.bars.find.live_match = Some(find);
        if direct && to != from {
            self.request_redraw();
        }
        if let Some(trace) = self.bars.find.trace() {
            trace.event(
                "live_scroll",
                format_args!(
                    "from={from:.2} requested={requested:.2} applied={to:.2} max={max:.2} covered={covered:.2} sticky={sticky:.2} match_top={y:.2} match_bottom={bottom:.2}",
                ),
            );
        }
    }

    /// 最终窗口补排后重新读取原文坐标；动画结束时，目标仍须在即将绘制的位置。
    pub(crate) fn finish_live_find_frame(&mut self, laid: &Laid, layout_changed: bool) {
        let Some(mut find) = self.live_find_in_pane().copied() else {
            return;
        };
        let Some(scroll) = &mut find.scroll else {
            return;
        };
        let at_end = scroll.progress >= 1.0;
        if !layout_changed && !at_end {
            return;
        }
        let Some((y, h)) = laid.navigation_row(scroll.first) else {
            if at_end && !laid.pending() {
                if let Some(trace) = self.bars.find.trace() {
                    trace.event("live_dropped", format_args!("reason=lost_coordinates"));
                }
                self.update_live_find_top_inset((find.document, find.pane), false);
                self.cancel_live_find_match();
            }
            return;
        };
        let bottom = laid
            .navigation_row(scroll.last)
            .map_or(y + h, |(y, h)| y + h);
        let md = &self.preview.markdown;
        let (to, _) = find_goal(md.area, self.layout.search, scroll.sticky, (y, h), bottom);
        let max = md.max_scroll();
        let shown = md.scroll().min(max);
        let to = to.clamp(0.0, max);
        let inset = self.live_find_needs_top_inset(
            find.document,
            find.range,
            first_display_row(laid, (y, h)),
        );
        self.update_live_find_top_inset((find.document, find.pane), inset);
        if at_end && (to - shown).abs() <= 0.5 {
            self.cancel_live_find_match();
            return;
        }
        if scroll.to != to
            && let Some(trace) = self.bars.find.trace()
        {
            trace.event(
                "live_scroll_retargeted",
                format_args!(
                    "old={:.2} goal={to:.2} shown={shown:.2} progress={:.3}",
                    scroll.to, scroll.progress
                ),
            );
        }
        // 补排也可能在最后一帧移动目标；下一帧直接采用新坐标并再次确认。
        scroll.to = to;
        self.bars.find.live_match = Some(find);
    }
}
