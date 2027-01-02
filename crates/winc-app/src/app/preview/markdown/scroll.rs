//! Markdown 预览的滚动：滚轮、目录与锚点的跳转、表格的横向滚动，以及与源代码一侧的同步。

use super::*;
use crate::app::editor::navigation::FAR;
use winc_editor::Document;
use winc_layout::drawn_scroll_line;

/// 标题列表中列出的范围：标题超过可显示的行数时只列出连续的一段，可按行滚动。
#[derive(Debug, Clone, Copy, Default)]
pub struct TocList {
    /// 上一帧卡片的矩形；列表收起时为空。
    pub card: cpui_render::Rect,
    /// 上一帧各行所占的矩形，即滚动条的轨道。
    pub track: cpui_render::Rect,
    /// 列出的第一行、行数和标题的总数。
    pub first: usize,
    pub rows: usize,
    pub total: usize,
    /// 一行的高度（逻辑像素）。
    pub row: f32,
    /// 列出的第一行相对默认位置的偏移（行）；默认位置使当前所在的一节居中。
    pub shift: isize,
    /// 设置 `shift` 时当前所在的一节；该值变化时 `shift` 归零。
    pub at: Option<usize>,
    /// 滚轮位移中不足一行的部分（逻辑像素）。
    pub wheel: f32,
}

/// 分帧排版的状态，见 [`Later`](super::laid::Later)。
#[derive(Debug, Clone, Copy, Default)]
pub struct CatchUp {
    /// 一帧中首次排版、大块续排和屏外重排的时限；`None` 时取
    /// [`LAYOUT_BUDGET`](super::laid::LAYOUT_BUDGET)，测试中不设时限。
    pub budget: Option<std::time::Duration>,
    /// 本帧绘制后是否仍有占位、续排或沿用旧结果的块；为真时逐帧重绘，直到全部排完。
    pub pending: bool,
}

impl CatchUp {
    /// 返回本帧渐进排版的截止时刻；单个不可中断的排版单元可能超过时限。
    pub fn deadline(&self) -> std::time::Instant {
        let default = if cfg!(test) {
            std::time::Duration::from_secs(3600)
        } else {
            super::laid::LAYOUT_BUDGET
        };
        std::time::Instant::now() + self.budget.unwrap_or(default)
    }
}

impl TocList {
    /// 返回本帧列出的第一行：默认位置 `natural` 加上偏移，并使 `rows` 行不超出 `total`。
    pub fn start(
        &mut self,
        natural: usize,
        current: Option<usize>,
        (rows, total): (usize, usize),
    ) -> usize {
        if self.at != current {
            (self.at, self.shift, self.wheel) = (current, 0, 0.0);
        }
        let start = natural.saturating_add_signed(self.shift).min(total - rows);
        self.shift = start as isize - natural as isize;
        (self.first, self.rows, self.total) = (start, rows, total);
        start
    }
}

impl TocList {
    /// 返回滚动条的（滚动位置，内容高度），逻辑像素；全部标题都已列出时为 `None`。
    pub fn scrollbar(&self) -> Option<(f32, f32)> {
        (self.rows < self.total)
            .then_some((self.first as f32 * self.row, self.total as f32 * self.row))
    }
}

impl MarkdownPreview {
    /// 将原文字符位置映射到预览行顶和行高。批量定位时共用行号对应表。
    fn source_position(
        &self,
        doc: &winc_editor::Document,
        pos: usize,
        points: &mut Option<Vec<(f32, f32)>>,
    ) -> Option<(f32, f32)> {
        let laid = self.layout.as_ref()?;
        let text = doc.text();
        let pos = pos.min(text.end_pos());
        let current = self.checked == Some(doc.revision);
        let exact = (doc.preview_kind() == Some(PreviewKind::Markdown) && current)
            .then(|| text.rope())
            .flatten()
            .and_then(|rope| laid.caret_point(rope.char_to_byte(pos)))
            .map(|(_, y, h)| (y, h));
        // 块的排版结果已释放、或预览由转换得到时，按原文的行在两侧的对应位置估算。
        Some(exact.unwrap_or_else(|| {
            let row = doc.row_of(text.line_of(pos)) as f64;
            let (line, total) = preview_line(doc, self.lines.as_deref(), row);
            let points = points.get_or_insert_with(|| laid.sync_points(total));
            (laid::interpolate(points, line, false), 0.0)
        }))
    }
}

/// 按内容纵坐标缓存标记，滚动和改变视口高度时沿用。
pub(super) struct FindMarks {
    target: DocumentId,
    revision: (u64, usize),
    checked: Option<u64>,
    height: f32,
    rows: Vec<usize>,
}

impl App {
    /// 返回预览查找结果的纵坐标，单位为逻辑像素。
    pub(crate) fn markdown_find_marks(&mut self) -> Option<&[usize]> {
        if self.layout.search.h <= 0.0 && !self.vim_highlights() {
            return None;
        }
        let md = &self.preview.markdown;
        let live = self.markdown_live();
        let doc = if live {
            self.editor.active()?
        } else {
            md.find_doc.as_ref()?
        };
        let search = &self.bars.search;
        if !search.is_for(doc) {
            return None;
        }
        let (target, revision, checked, height) =
            (doc.id, search.matches_revision(), md.checked, md.height);
        let cached = md.find_marks.as_ref().is_some_and(|m| {
            m.target == target
                && m.revision == revision
                && m.checked == checked
                && m.height == height
        });
        if !cached {
            let mut points = None;
            let row = |&(pos, _)| {
                let y = if live {
                    md.source_position(doc, pos, &mut points)?.0
                } else {
                    laid::offset_top(self, pos)?
                };
                Some(y.round() as usize)
            };
            // 脚注等内容在预览中的顺序与原文不同，合并标记前按纵坐标排序。
            let mut rows: Vec<_> = search.matches().iter().filter_map(row).collect();
            rows.sort_unstable();
            rows.dedup();
            self.preview.markdown.find_marks = Some(FindMarks {
                target,
                revision,
                checked,
                height,
                rows,
            });
        }
        Some(&self.preview.markdown.find_marks.as_ref()?.rows)
    }

    /// 拖动标题列表的滚动条：鼠标的纵坐标为 `y`，按下处距滑块上边 `grab`（逻辑像素）。
    pub(crate) fn drag_toc_scrollbar(&mut self, y: f32, grab: f32) {
        if !self.markdown_toc_on() {
            return;
        }
        let list = &mut self.preview.markdown.toc_list;
        let Some((_, content)) = list.scrollbar() else {
            return;
        };
        let track = list.track;
        if let Some(thumb) = winc_layout::scrollbar_thumb(track, 0.0, content) {
            let max = content - track.h;
            let to = winc_layout::scroll_for_thumb(track.y, track.h, thumb.h, y, grab, max);
            let first = (to / list.row).round() as isize;
            list.shift += first - list.first as isize;
            self.request_redraw();
        }
    }

    /// 浮动标题列表是否会接管此位置的滚动，供滚轮距离设置和实际分发共用。
    pub(in crate::app) fn markdown_toc_scrolls_at(&self, x: f32, y: f32) -> bool {
        let list = &self.preview.markdown.toc_list;
        self.markdown_toc_on()
            && list.rows < list.total
            && list.row > 0.0
            && list.card.contains(x, y)
    }

    /// 按滚轮位移 `dy` 滚动标题列表，返回是否已处理。
    ///
    /// 鼠标 (`x`, `y`) 不在列表上，或全部标题都已列出时不处理。
    pub(crate) fn scroll_toc(&mut self, (x, y): (f32, f32), dy: f32) -> bool {
        if !self.markdown_toc_scrolls_at(x, y) {
            return false;
        }
        let list = &mut self.preview.markdown.toc_list;
        list.wheel -= dy;
        let steps = (list.wheel / list.row).trunc();
        list.wheel -= steps * list.row;
        list.shift += steps as isize;
        self.request_redraw();
        true
    }

    fn markdown_anchor_block(&self, anchor: &str) -> Option<usize> {
        let key = percent_decode(anchor).to_lowercase();
        self.preview
            .markdown
            .parsed
            .as_ref()?
            .heading_keys()
            .iter()
            .position(|heading| heading.as_ref() == Some(&key))
    }

    fn markdown_anchor_ready(&self, anchor: &str) -> bool {
        let Some(laid) = &self.preview.markdown.layout else {
            return false;
        };
        !laid.incomplete()
            || (self.config.markdown_stop_offscreen_layout == Some(true)
                && laid.source == self.preview.markdown.parse_serial
                && self.markdown_anchor_block(anchor).is_some_and(|block| {
                    block < laid.blocks.len()
                        && !laid.unresolved.get(block).copied().unwrap_or(false)
                        && !laid.stale.get(block).copied().unwrap_or(false)
                }))
    }

    /// 目标标题完成后执行待跳转；按需模式不等待无关的离屏正文。
    pub(crate) fn scroll_to_pending_anchor(&mut self) {
        let md = &self.preview.markdown;
        let Some((_, anchor)) = md
            .pending_anchor
            .as_ref()
            .filter(|(id, _)| md.doc == Some(*id))
        else {
            return;
        };
        let Some(laid) = md.layout.as_ref() else {
            return;
        };
        let exact = crate::app::preview::markdown::laid::anchor_box(self, anchor).map(|(y, _)| y);
        if !self.markdown_anchor_ready(anchor) {
            // 标题在解析时已有块索引，先按估高把视口带到目标，目标完成即可定位。
            let block = self.markdown_anchor_block(anchor);
            let guessed = block.and_then(|block| laid.tops.get(block).copied());
            if let Some(y) = exact.or(guessed) {
                self.scroll_markdown_to(y);
            }
            // 脚注引用或未知锚点需完整排版才能可靠判断，仍遵守逐帧预算。
            if block.is_none() {
                self.request_markdown_full_layout();
            }
            return;
        }
        let internal = md.pending_anchor_jump.as_ref() == md.pending_anchor.as_ref();
        let anchor = anchor.clone();
        self.preview.markdown.pending_anchor = None;
        self.preview.markdown.pending_anchor_jump = None;
        if internal {
            self.jump_to_anchor(&anchor);
            return;
        }
        match exact {
            Some(y) => {
                // 外部请求定位到顶边，内部脚注跳转已在上面单独处理。
                self.jump_markdown_from(None, y, |app| app.land_markdown_at(y));
                if let Some((_, height)) = laid::anchor_box(self, &anchor) {
                    self.flash_anchor(y, height);
                }
            }
            None => self.flash(t!("preview-markdown-heading-not-found")),
        }
    }

    /// 排版完成后将预览滚动到 `y`，不使用过渡。此前待对齐的阅读位置作废。
    fn land_markdown_at(&mut self, y: f32) {
        self.hold_book_at(y);
        self.scroll_markdown_to(y);
    }

    /// 用 `scroll` 跳转到内容坐标 `top` 处的目标，并记入后退、前进的历史（见
    /// [`App::jump_markdown_from`]）。
    fn jump_markdown(&mut self, top: f32, scroll: impl FnOnce(&mut App)) {
        self.track_navigation();
        self.jump_markdown_from(self.markdown_top_line(), top, scroll);
    }

    /// 同 [`App::jump_markdown`]，跳转前的阅读位置为 `from`，为 `None` 时不记录。
    ///
    /// 与光标的跳转一致，滚动不超过 [`FAR`] 行时不记录。目标原本就在屏幕内时同样不记录。
    fn jump_markdown_from(&mut self, from: Option<f32>, top: f32, scroll: impl FnOnce(&mut App)) {
        let md = &self.preview.markdown;
        let before = md.scroll();
        let y = top + md.layout.as_ref().map_or(0.0, |laid| laid.pad);
        let seen = (before..before + md.area.h).contains(&y);
        scroll(self);
        let moved = (self.preview.markdown.scroll() - before).abs();
        if let Some(from) = from
            && !seen
            && moved > FAR as f32 * self.fonts.line_height
        {
            self.record_preview_jump(from);
        }
    }

    /// 返回预览顶部对应的原文行号（小数）。没有显示预览、尚未排版或有待恢复的阅读位置时为
    /// `None`。
    pub(in crate::app) fn markdown_top_line(&self) -> Option<f32> {
        shown_area(self)?;
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        if md.doc != Some(doc.id) || md.reading.is_some_and(|(id, _)| id == doc.id) {
            return None;
        }
        let laid = md.layout.as_ref()?;
        Some(match &md.lines {
            Some(map) => map.source_of(f64::from(laid.line_of_y(md.scroll(), map.count))) as f32,
            None => laid.line_of_y(md.scroll(), doc.text().line_count()),
        })
    }

    /// 回到当前标签的阅读位置：显示预览时，预览在排版完成后滚动到原文第 `line` 行（小数），
    /// 否则滚动文字。
    pub(in crate::app) fn restore_reading(&mut self, line: f32) {
        self.scroll.glide = None;
        if shown_area(self).is_some() {
            self.preview.markdown.reading = self.editor.active().map(|d| (d.id, line));
        } else {
            self.scroll_text_to(line);
        }
        self.request_redraw();
    }

    /// 将预览滚动到待恢复的阅读位置（见 [`App::restore_reading`]），只执行一次。解析结果落后于
    /// 文字时等待。
    ///
    /// 排版完成之后、绘制之前调用。
    pub(crate) fn scroll_to_pending_reading(&mut self) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let md = &mut self.preview.markdown;
        let current = md.doc == Some(doc.id) && md.checked == Some(doc.revision);
        let Some(laid) = md.layout.as_ref().filter(|_| current) else {
            return;
        };
        let Some((_, line)) = md.reading.take_if(|(id, _)| *id == doc.id) else {
            return;
        };
        let y = match &md.lines {
            Some(map) => laid.y_of_line(map.line_of(f64::from(line)) as f32, map.count),
            None => laid.y_of_line(line, doc.text().line_count()),
        };
        self.land_markdown_at(y);
    }

    /// 在预览上滚动 `dy`（逻辑像素，向上为正，方向约定同滚轮事件）。
    /// 可横向滚动的表格 `key`（见 [`TableBar::key`]）当前的横向滚动位置（逻辑像素）。
    pub(crate) fn markdown_table_scroll(&self, key: (usize, usize)) -> f32 {
        (self.preview.markdown.layout.as_ref()).map_or(0.0, |laid| laid.hscroll_of(key.0, key.1))
    }

    /// 拖动表格的水平滚动条：按鼠标横坐标 `x` 和按下时在滑块上的位置 `grab` 设置滚动位置。
    pub(in crate::app) fn drag_markdown_table_scrollbar(&mut self, x: f32, grab: f32) {
        let Some(bar) = self.hits.markdown_table_bar else {
            return;
        };
        let scroll = self.markdown_table_scroll(bar.key);
        let Some(thumb) = winc_layout::hscrollbar_thumb(bar.track, scroll, bar.content) else {
            return;
        };
        let max = bar.content - bar.track.w;
        let to = winc_layout::scroll_for_thumb(bar.track.x, bar.track.w, thumb.w, x, grab, max);
        if let Some(laid) = self.preview.markdown.layout.as_mut() {
            laid.hscroll.insert(bar.key, to.clamp(0.0, max));
        }
        self.preview.markdown.last_table = Some(bar.key);
        self.request_redraw();
    }

    pub(crate) fn scroll_markdown(&mut self, dy: f32) {
        let y = self.preview.markdown.scroll() - dy;
        self.scroll_markdown_to(y);
    }

    /// 处理标题指示条中第 `i` 个标题的点击：预览滚动到该标题。
    ///
    /// 滚动后将其记为当前所在的一节（见 `MarkdownPreview::toc_picked`），并在正文中为其添加
    /// 逐渐淡出的底色，标示跳转的目标。
    pub(in crate::app) fn press_toc(&mut self, target: TocTarget) {
        if !self.markdown_toc_on() {
            return;
        }
        if target == TocTarget::Pin {
            self.update_state(move |state| state.markdown_toc_pinned = !state.markdown_toc_pinned);
            let pinned = self.state.markdown_toc_pinned;
            let clock = self.motion_clock(
                crate::app::animation::Kind::Preview,
                crate::app::animation::TOC_PIN,
            );
            self.preview.markdown.toc_pin = clock.map(|clock| (pinned, clock));
            // 钉住状态变化使正文左边缘移动时，从当前位置过渡到新位置。
            let left = self.preview.markdown.layout.as_ref().map(|laid| laid.left);
            self.preview.markdown.toc_slide = left.filter(|_| clock.is_some());
            self.request_redraw();
            return;
        }
        let TocTarget::Heading(i) = target else {
            return;
        };
        // 收起的一节中的标题：展开后跳到该标题。
        let key = (self.hits.markdown_toc_blocks.get(i))
            .zip(self.preview.markdown.parsed.as_ref())
            .and_then(|(&block, parsed)| parsed.heading_keys().into_iter().nth(block).flatten());
        if let Some(key) = key
            && self.unfold_to_anchor(&key)
        {
            return;
        }
        let Some(&top) = self.hits.markdown_toc_tops.get(i) else {
            return;
        };
        self.jump_markdown(top, |app| app.glide_pane_to(ScrollTarget::Markdown, top));
        self.preview.markdown.toc_picked = Some((i, self.preview.markdown.scroll()));
        let clock = self.motion_clock(
            crate::app::animation::Kind::Preview,
            crate::app::animation::TOC_FLASH,
        );
        self.preview.markdown.toc_flash = clock.map(|clock| (i, clock));
        self.preview.markdown.anchor_flash = None;
    }

    /// 当前是否正在拖动钉住 Markdown 目录的右边缘分隔线。
    pub(crate) fn dragging_markdown_toc(&self) -> bool {
        matches!(
            self.pointer.drag,
            crate::app::Drag::MarkdownTocDivider { .. }
        )
    }

    /// 指针 `(x, y)` 是否位于或正拖动 Markdown 目录区域（含钉住目录整列、分隔线热区及悬浮卡片）。
    pub(crate) fn over_markdown_toc(&self, x: f32, y: f32) -> bool {
        let md = &self.preview.markdown;
        let in_pinned_col = self.state.markdown_toc_pinned
            && md.toc_list.card.w > 0.0
            && x <= md.toc_list.card.right() + 6.0;
        self.dragging_markdown_toc()
            || matches!(self.pointer.hover, crate::app::Hover::MarkdownToc(_))
            || in_pinned_col
            || md.toc_list.card.contains(x, y)
            || md.toc_list.track.contains(x, y)
    }

    /// 返回当前生效的钉住 Markdown 目录自定义宽度（拖动期间用临时值，否则用持久化状态）。
    pub(crate) fn markdown_toc_width(&self) -> Option<f32> {
        self.dragging_markdown_toc()
            .then_some(self.preview.markdown.toc_drag_width)
            .flatten()
            .or(self.state.markdown_toc_width)
            .filter(|w| w.is_finite() && *w > 0.0)
    }

    /// 拖动 Markdown 钉住目录右边缘时按目标宽度更新临时宽度。
    pub(in crate::app) fn drag_markdown_toc(&mut self, wanted: f32) {
        let min = crate::view::preview::markdown::TOC_PINNED_MIN;
        let max = self
            .preview
            .markdown
            .toc_max_width
            .clamp(min, crate::view::preview::markdown::TOC_PINNED_MAX);
        self.preview.markdown.toc_drag_width = Some(wanted.clamp(min, max).round());
        self.request_redraw();
    }

    /// 拖动 Markdown 钉住目录结束：把最终宽度记进状态文件。
    pub(in crate::app) fn remember_markdown_toc_width(&mut self) {
        if let Some(width) = self.preview.markdown.toc_drag_width.take() {
            let width = width.round();
            self.update_state(move |state| state.markdown_toc_width = Some(width));
        }
    }

    /// 双击 Markdown 钉住目录右边缘：恢复自动适配宽度。
    pub(in crate::app) fn reset_markdown_toc_width(&mut self) {
        self.preview.markdown.toc_drag_width = None;
        if self.state.markdown_toc_width.is_some() {
            self.update_state(|state| state.markdown_toc_width = None);
        }
        self.request_redraw();
    }

    /// 跳转到预览中的锚点 `anchor`（标题、脚注、脚注引用）；找不到时提示。
    ///
    /// 标题滚动到预览顶部。脚注和脚注引用滚动到预览上部三分之一处，上方保留一段上下文。目标像
    /// 点击标题列表一样铺一层逐渐淡出的底色：文末的标题和脚注在滚动到底之后仅凭位置看不出是
    /// 哪一条。
    pub(in crate::app) fn jump_to_anchor(&mut self, anchor: &str) {
        if !self.markdown_anchor_ready(anchor)
            && self.preview.markdown.layout.is_some()
            && let Some(id) = self.preview.markdown.doc
        {
            self.preview.markdown.pending_anchor = Some((id, anchor.to_owned()));
            self.preview.markdown.pending_anchor_jump =
                self.preview.markdown.pending_anchor.clone();
            if !self.unfold_to_anchor(anchor) {
                self.scroll_to_pending_anchor();
            }
            self.request_redraw();
            return;
        }
        let Some((top, height)) = crate::app::preview::markdown::laid::anchor_box(self, anchor)
        else {
            if !self.unfold_to_anchor(anchor) {
                self.flash(t!("preview-markdown-heading-not-found"));
            }
            return;
        };
        self.flash_anchor(top, height);
        if !is_footnote(anchor) {
            self.jump_markdown(top, |app| {
                // 书中不用过渡：过渡中的滚动会被当成用户滚动，不再对齐。
                if app.hold_book_at(top) {
                    app.settle_glide_of(ScrollTarget::Markdown);
                    app.scroll_markdown_to(top);
                    return;
                }
                app.glide_pane_to(ScrollTarget::Markdown, top);
            });
            return;
        }
        let to = self.anchor_scroll(anchor, top);
        self.jump_markdown(top, |app| app.glide_pane_to(ScrollTarget::Markdown, to));
    }

    /// 在跳转的目标上铺一层逐渐淡出的底色，`top`、`height` 是其上边缘（相对内容顶部）和高度。
    /// 标题列表点过的标题不再标示。
    fn flash_anchor(&mut self, top: f32, height: f32) {
        let clock = self.motion_clock(
            crate::app::animation::Kind::Preview,
            crate::app::animation::TOC_FLASH,
        );
        self.preview.markdown.anchor_flash = clock.map(|clock| ((top, height), clock));
        self.preview.markdown.toc_flash = None;
    }

    /// 返回跳转到上边缘为 `top` 的锚点 `anchor` 时的滚动位置（见 [`App::jump_to_anchor`]）。
    fn anchor_scroll(&self, anchor: &str, top: f32) -> f32 {
        if is_footnote(anchor) {
            top - self.preview.markdown.area.h / 3.0
        } else {
            top
        }
    }

    /// 大纲已把源码定位到标题行：预览独立对齐其实际顶部，并记下同步基准，避免下帧又按比例滚动。
    pub(in crate::app) fn align_markdown_heading(&mut self, top: f32) {
        self.preview.markdown.cancel_place();
        self.settle_glide_of(ScrollTarget::Markdown);
        let md = &mut self.preview.markdown;
        md.cancel_caret_alignment();
        md.scroll_to(top);
        md.motion = None;
        if let (Some(laid), Some(doc)) = (md.layout.as_ref(), self.editor.active()) {
            md.synced = Some((doc.id, doc.scroll_line, laid.height() - md.area.h));
        }
    }

    /// 立即定位到当前边界；只看预览时保留请求，供接下来的一帧按实际排版高度校正。
    pub(in crate::app) fn scroll_markdown_to_edge(&mut self, bottom: bool) {
        let Some(id) = self.editor.active().map(|doc| doc.id) else {
            return;
        };
        self.settle_glide_of(ScrollTarget::Markdown);
        let to = if bottom { f32::MAX } else { 0.0 };
        if self.preview.markdown.doc == Some(id) {
            self.scroll_markdown_to(to);
        } else {
            self.request_redraw();
        }
        if shown_area(self) == Some(self.layout.markdown_content()) {
            self.preview.markdown.align = Some((id, ModeAlignment::Edge { bottom }));
        }
    }

    /// 将预览滚动到 `y`；分栏时左侧的文字随之滚动到对应位置。
    pub(crate) fn scroll_markdown_to(&mut self, y: f32) {
        if self.live_find_waiting() {
            self.cancel_live_find_match();
        }
        let before = self.preview.markdown.scroll();
        let md = &mut self.preview.markdown;
        md.cancel_caret_alignment();
        md.scroll_to(y);
        if (self.preview.markdown.scroll() - before).abs() > 0.0
            && self.pointer.cursor_inside
            && self.preview.markdown.drag.session.is_none()
        {
            self.preview.markdown.drag.dismissed_at = None;
            self.refresh_hover();
        }
        self.request_redraw();
        if shown_area(self).is_none_or(|a| a == self.layout.markdown_content()) {
            return;
        }
        let Some(map) = self.markdown_scroll_map() else {
            return;
        };
        let y = self.preview.markdown.scroll();
        let row = if y > 0.0 && y == self.preview.markdown.max_scroll() {
            map.max
        } else {
            map.row_at(y)
        };
        self.set_active_scroll(row);
        self.preview.markdown.synced = self.markdown_sync_position();
    }

    /// 滚动文字，使原文第 `line` 行（小数）位于顶部。
    pub(in crate::app) fn scroll_text_to(&mut self, line: f32) {
        let max = self.max_scroll_line();
        if let Some(doc) = self.editor.active_mut() {
            set_scroll_line(doc, text_row(doc, line).clamp(0.0, max.max(0.0)));
        }
    }

    /// 切换为只看预览后按目标定位。图片尺寸仍在加载时，只在重排后补偿，用户操作后结束。
    pub(crate) fn align_markdown_mode(&mut self, laid: &laid::Laid, changed: bool) -> bool {
        let md = &self.preview.markdown;
        let Some((id, align)) = md.align else {
            return false;
        };
        if md.doc != Some(id) {
            return false;
        }
        let Some(doc) = self.editor.active().filter(|doc| doc.id == id) else {
            return false;
        };
        if let ModeAlignment::CaretWhileLoading {
            revision,
            selection,
        } = align
        {
            if (doc.revision, doc.selection) != (revision, selection) {
                self.preview.markdown.align = None;
                return false;
            }
            if !changed {
                return false;
            }
        }
        let y = match align {
            ModeAlignment::Edge { bottom: true } => md.max_scroll(),
            ModeAlignment::Edge { bottom: false } => 0.0,
            ModeAlignment::Top => {
                let (line, total) = preview_line(doc, md.lines.as_deref(), doc.scroll_line);
                laid.y_of_line(line, total)
            }
            ModeAlignment::SourceTop(line) => laid.y_of_line(line, doc.text().line_count()),
            ModeAlignment::Caret | ModeAlignment::CaretWhileLoading { .. } => {
                if md.checked != Some(doc.revision) {
                    return false;
                }
                let (y, h) = self
                    .live_layout_source()
                    .and_then(|source| laid.navigation_row(source))
                    .unwrap_or_else(|| {
                        // 离屏块尚未排到或标记没有文字坐标时，先把排版窗口移到目标行附近。
                        let text = doc.text();
                        let line = text.line_of(doc.selection.head);
                        (laid.y_of_line(line as f32, text.line_count()), 0.0)
                    });
                y + h / 2.0 - md.area.h / 2.0
            }
        };
        let md = &mut self.preview.markdown;
        if !matches!(align, ModeAlignment::Edge { .. }) {
            if align != ModeAlignment::Top {
                md.book.cancel_restore();
            }
            let waiting = matches!(
                align,
                ModeAlignment::Caret | ModeAlignment::CaretWhileLoading { .. }
            ) && (laid.pending()
                || md
                    .images
                    .values()
                    .any(|image| matches!(image, ImageSlot::Loading)));
            md.align = waiting.then_some((
                id,
                ModeAlignment::CaretWhileLoading {
                    revision: doc.revision,
                    selection: doc.selection,
                },
            ));
        }
        md.motion = None;
        md.scroll_to(y);
        true
    }

    /// 视口补排完成后确认跳转边界，变化时在下一帧按新的高度定位。
    pub(crate) fn finish_markdown_edge(&mut self, layout_pending: bool) {
        let md = &mut self.preview.markdown;
        let Some((id, ModeAlignment::Edge { bottom })) = md.align else {
            return;
        };
        if md.doc != Some(id) {
            return;
        }
        let to = if bottom { md.max_scroll() } else { 0.0 };
        if md.scroll() != to {
            self.request_redraw();
        } else if !layout_pending {
            md.align = None;
        }
    }

    /// 当前标签只看预览时记下跳转到的位置 `pos`（字符偏移），排版完成后预览滚动到该处（见
    /// [`App::scroll_to_pending_target`]）。
    ///
    /// 只看预览时预览的滚动位置与文字的滚动位置各自独立，刚打开的文档尚未排版，跳转时滚动
    /// 文字不能使预览显示目标。不是只看预览时不记录。
    pub(in crate::app) fn reveal_in_preview(&mut self, pos: usize) {
        let alone = shown_area(self).is_some_and(|a| a == self.layout.editor);
        let id = self.editor.active().map(|d| d.id).filter(|_| alone);
        self.preview.markdown.target = id.map(|id| (id, pos));
    }

    /// 将预览滚动到待跳转的位置（见 [`App::reveal_in_preview`]），只执行一次：该处已在屏幕内
    /// 时不滚动，否则滚动使其位于预览中间。排版结果属于其他文档时保留，待目标文档排版后执行。
    ///
    /// 原文与预览按字对应的 Markdown 按字定位，由 LaTeX、Mermaid 转换得到的预览按行定位，
    /// 两者均与分栏同步滚动的映射一致。
    ///
    /// 排版完成之后、绘制之前调用。
    pub(crate) fn scroll_to_pending_target(&mut self) {
        let md = &mut self.preview.markdown;
        let Some((_, pos)) = md.target.filter(|(id, _)| md.doc == Some(*id)) else {
            return;
        };
        let Some(doc) = self.editor.active() else {
            return;
        };
        let Some(laid) = md.layout.as_ref() else {
            return;
        };
        let text = doc.text();
        let pos = pos.min(text.end_pos());
        let exact = md.checked == Some(doc.revision)
            && text
                .rope()
                .and_then(|rope| laid.caret_point(rope.char_to_byte(pos)))
                .is_some();
        if !exact && doc.preview_kind() == Some(PreviewKind::Markdown) && laid.pending() {
            if let Some(laid) = md.layout.as_mut() {
                md.catch_up.pending |= laid.request_full_layout();
            }
            self.request_redraw();
            return;
        }
        let Some((y, h)) = md.source_position(doc, pos, &mut None) else {
            return;
        };
        md.target = None;
        let (scroll, view) = (md.scroll(), md.area.h);
        if y < scroll || y + h > scroll + view {
            md.scroll_to(y + h / 2.0 - view / 2.0);
            self.request_redraw();
        }
        // 此前待对齐的阅读位置作废，改为保持此刻的位置。
        self.hold_book_at(self.preview.markdown.scroll());
    }

    /// 保留原始行内偏移；只有判断源码是否移动时才对齐到绘制像素。
    pub(super) fn markdown_sync_position(&self) -> Option<(DocumentId, f64, f32)> {
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        Some((
            doc.id,
            doc.scroll_line,
            md.layout.as_ref()?.height() - md.area.h,
        ))
    }

    fn markdown_scroll_map(&self) -> Option<SplitScroll<'_>> {
        let doc = self.editor.active()?;
        let md = &self.preview.markdown;
        let lines = md.lines.as_deref();
        let max = self.max_scroll_line();
        let screen = f64::from(self.scroll_track().h / self.fonts.line_height).min(max);
        let (end, total) = preview_line(doc, lines, max);
        let points = md.layout.as_ref()?.sync_points(total);
        // 将预览多出的距离按比例分摊到源代码的最后一屏，使两侧同时到底。
        let rest = (md.max_scroll() - laid::interpolate(&points, end, false)).max(0.0);
        Some(SplitScroll {
            doc,
            lines,
            points,
            max,
            screen,
            rest,
        })
    }

    /// 分栏时源代码滚动或预览重排后，将预览滚动到对应位置。
    ///
    /// 绘制预览之前调用。
    pub(crate) fn sync_markdown_scroll(&mut self, toggling_code: bool) {
        let Some(now @ (_, row, _)) = self.markdown_sync_position() else {
            return;
        };
        // 开合代码块时保持工具栏的屏幕位置，下一帧起仍跟随源码滚动。
        if toggling_code {
            self.preview.markdown.synced = Some(now);
            return;
        }
        // 目录补排后多个条目可能都对应同一行源码，不能因绘制时的舍入丢掉预览锚点。
        let drawn = |line| drawn_scroll_line(line, self.fonts.line_height);
        if self
            .preview
            .markdown
            .synced
            .is_some_and(|(id, old, bottom)| {
                id == now.0 && bottom == now.2 && drawn(old) == drawn(row)
            })
        {
            return;
        }
        let Some(map) = self.markdown_scroll_map() else {
            return;
        };
        let y = if map.max > 0.0 && drawn(row) >= drawn(map.max) {
            self.preview.markdown.max_scroll()
        } else {
            map.y_at(row)
        };
        self.preview.markdown.scroll_to(y);
        self.preview.markdown.synced = Some(now);
    }
}

/// 锚点 `anchor` 是否指向脚注或脚注引用。
fn is_footnote(anchor: &str) -> bool {
    let lower = anchor.to_lowercase();
    lower.starts_with("fn-") || lower.starts_with("fnref-")
}

/// 分栏滚动的双向映射，两侧共用同一组块位置和末屏补偿。
struct SplitScroll<'a> {
    doc: &'a Document,
    lines: Option<&'a LineMap>,
    points: Vec<(f32, f32)>,
    max: f64,
    screen: f64,
    rest: f32,
}

impl SplitScroll<'_> {
    fn y_at(&self, row: f64) -> f32 {
        let (line, _) = preview_line(self.doc, self.lines, row);
        let share = if self.screen > 0.0 {
            ((row - (self.max - self.screen)) / self.screen).clamp(0.0, 1.0)
        } else {
            0.0
        };
        laid::interpolate(&self.points, line, false) + self.rest * share as f32
    }

    fn row_at(&self, y: f32) -> f64 {
        let line = laid::interpolate(&self.points, y, true);
        let line = self
            .lines
            .map_or(line, |map| map.source_of(f64::from(line)) as f32);
        let row = text_row(self.doc, line).clamp(0.0, self.max);
        let start = self.max - self.screen;
        if self.rest == 0.0 || row <= start {
            return row;
        }
        // 末屏内不同块的高度和折行数不同，按正向映射二分查找对应的显示行。
        let (mut lo, mut hi) = (start, row);
        for _ in 0..f32::MANTISSA_DIGITS {
            let mid = (lo + hi) / 2.0;
            if self.y_at(mid) < y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi
    }
}
