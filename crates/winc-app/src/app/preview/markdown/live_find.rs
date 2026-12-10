//! 可编辑预览的查找定位。匹配以原文位置标识，像素目标随预览排版更新。

use cpui_render::Rect;
use winc_editor::{DocumentId, panes::PaneId};

use super::{App, laid::Laid};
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

impl App {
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

    pub(in crate::app) fn live_find_waiting(&self) -> bool {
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
        let point = laid.caret_point(first);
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
        let Some((_, y, h)) = point else {
            if !laid.pending() {
                if let Some(trace) = self.bars.find.trace() {
                    trace.event("live_dropped", format_args!("reason=no_coordinates"));
                }
                self.cancel_live_find_match();
            }
            return;
        };
        let bottom = laid.caret_point(last).map_or(y + h, |(_, y, h)| y + h);
        let sticky = laid
            .sticky_header(md.area, from, None)
            .map_or(0.0, |header| header.rect.h);
        let (requested, covered) = find_goal(md.area, self.layout.search, sticky, (y, h), bottom);
        let to = requested.clamp(0.0, max);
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
        let Some((_, y, h)) = laid.caret_point(scroll.first) else {
            if at_end && !laid.pending() {
                if let Some(trace) = self.bars.find.trace() {
                    trace.event("live_dropped", format_args!("reason=lost_coordinates"));
                }
                self.cancel_live_find_match();
            }
            return;
        };
        let bottom = laid
            .caret_point(scroll.last)
            .map_or(y + h, |(_, y, h)| y + h);
        let md = &self.preview.markdown;
        let (to, _) = find_goal(md.area, self.layout.search, scroll.sticky, (y, h), bottom);
        let max = md.max_scroll();
        let shown = md.scroll().min(max);
        let to = to.clamp(0.0, max);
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
