//! 文件内查找的定位诊断。每次导航在内存中关联按键、搜索、排版与滚动，一次追加到有界日志。
//! 日志只用固定标签、会话内标识、计数和几何信息。

use std::fmt::{Arguments, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::*;
use crate::app::ScrollTarget;
use crate::app::preview::markdown::{diagnostics::Log, laid};
use winc_editor::panes::PaneId;

const LOG_NAME: &str = "find-navigation.log";
const ATTEMPT_LIMIT: Duration = Duration::from_secs(3);
const EVENT_LIMIT: usize = 64;
static NEXT_ATTEMPT: AtomicU64 = AtomicU64::new(1);

pub(super) struct Diagnostics {
    log: Log,
    active: Option<Attempt>,
}

/// 一次导航的事件序列，包括分帧查找和等待预览所得到的结果。
pub(in crate::app) struct Attempt {
    started: Instant,
    document: Option<DocumentId>,
    pane: PaneId,
    handling_key: bool,
    dispatched: bool,
    events: usize,
    frames: usize,
    last_event: Option<&'static str>,
    text: String,
    pub(super) target: Option<(usize, usize)>,
    outlines: Option<Outlines>,
}

struct Outlines {
    current: Option<(usize, usize)>,
    total: usize,
    visible: usize,
    under_bar: usize,
    first_visible: Option<cpui_render::Rect>,
}

impl Attempt {
    pub(in crate::app) fn event(&mut self, name: &'static str, details: Arguments<'_>) {
        if self.events < EVENT_LIMIT {
            self.append(name, details);
        }
        self.events += 1;
        self.last_event = Some(name);
    }

    /// 多帧等待同一状态时，只记录进入该状态的一帧。
    pub(in crate::app) fn waiting(&mut self, name: &'static str, details: Arguments<'_>) {
        if self.last_event != Some(name) {
            self.event(name, details);
        }
    }

    fn append(&mut self, name: &str, details: Arguments<'_>) {
        let elapsed = self.started.elapsed().as_micros();
        let _ = write!(self.text, " | +{elapsed}us {name} {details}");
    }
}

impl FindBar {
    /// 仅在用户启用诊断且正在观察一次定位时提供记录入口。
    pub(in crate::app) fn trace(&mut self) -> Option<&mut Attempt> {
        self.diagnostics.as_mut()?.active.as_mut()
    }

    fn current_trace(&self) -> Option<&Attempt> {
        self.diagnostics.as_ref()?.active.as_ref()
    }
}

impl App {
    fn start_find_trace(&mut self, backwards: bool, key: bool, repeat: bool) {
        self.finish_find_trace("superseded");
        let doc = self.editor.active();
        let mut attempt = Attempt {
            started: Instant::now(),
            document: doc.map(|d| d.id),
            pane: self.editor.panes.focused,
            handling_key: key,
            dispatched: false,
            events: 0,
            frames: 0,
            last_event: None,
            text: String::with_capacity(1536),
            target: None,
            outlines: None,
        };
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let id = NEXT_ATTEMPT.fetch_add(1, Ordering::Relaxed);
        let trigger = if key { "enter" } else { "navigation" };
        let _ = write!(
            attempt.text,
            "schema=1 unix_ms={unix_ms} pid={} version={} build={:?} attempt={id} trigger={trigger} backwards={backwards} repeat={repeat} focus={:?} pane={} document={:?} revision={:?} preview_mode={:?} live={} rendered={} shift={} ctrl={} alt={} meta={} composing={} query_empty={} regex={} whole_word={} case_sensitive={} current={:?} total={} counted={} selection={:?} preview_selection={:?} preview_scroll={:.2} source_row={:?} smooth={} offscreen_layout={}",
            std::process::id(),
            winc_version::VERSION,
            winc_version::build_label(),
            self.focus,
            attempt.pane.0,
            attempt.document.map(|id| id.0),
            doc.map(|d| d.revision),
            doc.map(|d| d.preview_mode()),
            self.markdown_live(),
            self.markdown_focused(),
            self.pointer.modifiers.shift_key(),
            self.pointer.modifiers.control_key(),
            self.pointer.modifiers.alt_key(),
            self.pointer.modifiers.super_key(),
            !self.ime.field_preedit.is_empty() || !self.ime.preedit.is_empty(),
            self.bars.search.query.is_empty(),
            self.bars.search.regex,
            self.bars.search.whole_word,
            self.bars.search.case_sensitive,
            self.bars.search.current.map(|i| i + 1),
            self.bars.search.total_matches(),
            self.bars.search.is_counted(),
            doc.map(|d| (d.selection.from(), d.selection.to())),
            self.preview.markdown.selection,
            self.preview.markdown.scroll(),
            doc.map(|d| d.scroll_line),
            self.smooth_scrolling(),
            self.config.markdown_stop_offscreen_layout == Some(true),
        );
        let config = self.store.config_path.as_deref();
        let diagnostics = self.bars.find.diagnostics.get_or_insert_with(|| {
            Box::new(Diagnostics {
                log: Log::for_file(config, LOG_NAME),
                active: None,
            })
        });
        diagnostics.active = Some(attempt);
    }

    /// 在键位、焦点和模态控件分发之前记录查找条打开时的回车。
    pub(in crate::app) fn begin_find_key_trace(&mut self, repeat: bool) {
        self.start_find_trace(self.pointer.modifiers.shift_key(), true, repeat);
    }

    /// 即使回车由别处消耗，也保留这次按键的记录。
    pub(in crate::app) fn end_find_key_trace(&mut self) {
        if let Some(trace) = self.bars.find.trace() {
            trace.handling_key = false;
            if !trace.dispatched {
                self.finish_find_trace("key_not_dispatched_to_find");
            }
        }
    }

    pub(super) fn trace_find_navigation(&mut self, backwards: bool) {
        if self.config.find_diagnostics != Some(true) {
            return;
        }
        if !self
            .bars
            .find
            .current_trace()
            .is_some_and(|trace| trace.handling_key)
        {
            self.start_find_trace(backwards, false, false);
        }
        if let Some(trace) = self.bars.find.trace() {
            trace.dispatched = true;
            trace.event("navigate", format_args!("backwards={backwards}"));
        }
    }

    pub(super) fn finish_find_trace(&mut self, reason: &str) {
        let Some(diagnostics) = self.bars.find.diagnostics.as_mut() else {
            return;
        };
        if let Some(mut trace) = diagnostics.active.take() {
            if let Some(Outlines {
                current,
                total,
                visible,
                under_bar,
                first_visible,
            }) = trace.outlines.take()
            {
                trace.append(
                    "preview_outlines",
                    format_args!("range={current:?} total={total} visible={visible} overlaps_find_bar={under_bar} first_visible={first_visible:?}"),
                );
            }
            let omitted = trace.events.saturating_sub(EVENT_LIMIT);
            let frames = trace.frames;
            trace.append(
                "end",
                format_args!("reason={reason} frames={frames} omitted={omitted}"),
            );
            trace.text.push('\n');
            diagnostics.log.write_line(&trace.text);
        }
    }

    /// 停止记录并写出仍在等待的跳转。重新打开可再次尝试日志文件。
    pub(in crate::app) fn stop_find_diagnostics(&mut self) {
        self.finish_find_trace("disabled");
        self.bars.find.diagnostics = None;
    }

    /// 当前帧实际绘制的滚动位置。帧结束还原到动画目标之前取样。
    pub(in crate::app) fn drawn_find_scroll(&self) -> Option<(f32, Option<f64>)> {
        self.bars.find.current_trace()?;
        Some((
            self.preview.markdown.scroll(),
            self.editor.active().map(|doc| doc.scroll_line),
        ))
    }

    /// 记录排版阶段对活动窗格滚动位置的改写。
    pub(crate) fn trace_find_reflow(&mut self, phase: &'static str, before: f32, after: f32) {
        if before != after
            && !self.panes.drawing_background
            && let Some(trace) = self.bars.find.trace()
        {
            trace.event(
                "reflow_scroll",
                format_args!("phase={phase} before={before:.2} after={after:.2}"),
            );
        }
    }

    /// 只在活动窗格有待观察的匹配时统计绘制出的轮廓。
    pub(crate) fn find_outline_tracing(&self) -> bool {
        !self.panes.drawing_background
            && self
                .bars
                .find
                .current_trace()
                .is_some_and(|trace| trace.target.is_some())
    }

    /// 保存这一帧实际交给渲染器的高亮轮廓及裁剪结果。
    pub(crate) fn trace_find_outlines(
        &mut self,
        current: Option<(usize, usize)>,
        [total, visible, under_bar]: [usize; 3],
        first_visible: Option<cpui_render::Rect>,
    ) {
        if let Some(trace) = self.bars.find.trace() {
            trace.outlines = Some(Outlines {
                current,
                total,
                visible,
                under_bar,
                first_visible,
            });
        }
    }

    /// 推进查找诊断，直到定位和滚动停定、超过记录窗口，或文档上下文改变。
    pub(in crate::app) fn observe_find_frame(
        &mut self,
        (shown_preview, shown_source): (f32, Option<f64>),
        drawn: bool,
    ) {
        let Some(trace) = self.bars.find.current_trace() else {
            return;
        };
        if trace.document != self.editor.active().map(|doc| doc.id)
            || trace.pane != self.editor.panes.focused
        {
            self.finish_find_trace("document_or_pane_changed");
            return;
        }
        let (live, rendered) = (self.markdown_live(), self.markdown_focused());
        let markdown = live || rendered;
        let (search_wait, rendered_wait, live_wait) = (
            self.bars.find.pending_jump.is_some(),
            self.bars.find.pending_markdown.is_some(),
            self.live_find_waiting(),
        );
        let gliding = if markdown {
            self.live_find_scrolling()
                || self
                    .scroll
                    .pane_glides
                    .iter()
                    .any(|glide| glide.target == ScrollTarget::Markdown)
        } else {
            self.scroll.glide.is_some()
        };
        let timed_out = trace.started.elapsed() >= ATTEMPT_LIMIT;
        let done = drawn && !search_wait && !rendered_wait && !live_wait && !gliding;
        let target = trace.target;
        if let Some(trace) = self.bars.find.trace() {
            trace.frames += 1;
            if !done && !timed_out {
                trace.waiting(
                    "frame_wait",
                    format_args!(
                        "drawn={drawn} search_wait={search_wait} rendered_wait={rendered_wait} live_wait={live_wait} gliding={gliding} preview_shown={shown_preview:.2} source_shown={shown_source:?}",
                    ),
                );
                return;
            }
        }
        let md = &self.preview.markdown;
        let preview_scroll = md.scroll();
        let preview_max = md.max_scroll();
        let viewport = md.area;
        let find_bar = self.layout.search;
        let source_row = self.editor.active().map(|doc| doc.scroll_line);
        let current = self.bars.search.current.map(|i| i + 1);
        let point = if live {
            target.and_then(|(start, _)| {
                let rope = self.editor.active()?.text().rope()?;
                let layout = md.layout.as_ref()?;
                let point = laid::point_of(layout, rope.char_to_byte(start.min(rope.len_chars())))?;
                Some((
                    layout.left + point.0,
                    md.area.y + point.1 - shown_preview,
                    point.2,
                ))
            })
        } else {
            None
        };
        let rendered_y = if rendered {
            target
                .and_then(|(start, _)| laid::offset_top(self, start))
                .map(|y| md.area.y + y - shown_preview)
        } else {
            None
        };
        if let Some(trace) = self.bars.find.trace() {
            trace.append(
                "viewport",
                format_args!(
                    "drawn={drawn} current={current:?} target={target:?} search_wait={search_wait} rendered_wait={rendered_wait} live_wait={live_wait} gliding={gliding} preview_shown={shown_preview:.2} preview_scroll={preview_scroll:.2} preview_max={preview_max:.2} source_shown={shown_source:?} source_scroll={source_row:?} target_screen={point:?} rendered_target_y={rendered_y:?} viewport={viewport:?} find_bar={find_bar:?}",
                ),
            );
        }
        self.finish_find_trace(if timed_out && !done {
            "timeout"
        } else {
            "settled"
        });
    }
}
