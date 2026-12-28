//! Markdown 预览每一帧的排版：沿用上一帧的结果、就地刷新保留的范围（[`Near`]），或重新排版。

use std::sync::Arc;

use cpui_render::{Frame, Rect};

use crate::app::App;
use crate::app::preview::markdown::LiveLeaf;
use crate::app::preview::markdown::laid::*;

use super::room_below;

/// 本帧排版的依据。
pub(super) struct LayoutInput<'a> {
    /// 解析结果。
    pub(super) parsed: &'a Arc<winc_preview::markdown::Markdown>,
    /// 排版条件。
    pub(super) key: Key,
    /// 解析结果的标识（`Arc` 的地址），见 [`Laid::source`]。
    pub(super) source: usize,
    /// 光标所在的叶子块，不能编辑时为 `None`。
    pub(super) live: Option<&'a LiveLeaf>,
    /// `live` 的标识，见 [`LiveKey`]。
    pub(super) live_key: Option<&'a LiveKey>,
    /// 需要保留排版结果的范围。
    pub(super) near: Near,
    /// 预览区域。
    pub(super) area: Rect,
    /// 内容顶部的留白（逻辑像素）；Markdown 默认为 0，查找条可增加避让。
    pub(super) pad: f32,
    /// 内容底部的留白（逻辑像素），不随顶部查找条避让变化。
    pub(super) bottom_pad: f32,
    /// 刚读好的图片。
    pub(super) loaded: Vec<std::path::PathBuf>,
    /// 刚开合的折叠块的链接地址。
    pub(super) toggled: Option<String>,
    /// 是否刚收起或展开了标题。
    pub(super) refold: bool,
}

/// 本帧的排版结果。
pub(super) struct LayoutOutput {
    /// 本帧是否重新排版或刷新了保留范围。
    pub(super) changed: bool,
    /// 本帧是否切换了代码折叠状态，供预览和分栏保持滚动位置。
    pub(super) toggling_code: bool,
    /// 排版结果。
    pub(super) laid: Laid,
    /// 重排之前光标在旧排版里的高度，见 [`old_caret`]。
    pub(super) still: Option<(usize, f32)>,
    /// 文字变化后，光标上方目录的高度差。
    pub(super) toc_delta: f32,
    /// 重排之前各块的绘制位置和是否滑动，见 [`Before`]。
    pub(super) before: Option<(Before, bool, bool)>,
}

/// 按 `input` 排出本帧的 Markdown 文档。
///
/// 排版条件和文字都未变时沿用上一帧的结果；视口移到保留的范围之外时就地刷新该范围
/// （[`Laid::refresh_near`]）；其余情况重新排版，内容未变的块沿用旧结果。
pub(super) fn resolve_layout(
    app: &mut App,
    frame: &mut Frame<'_>,
    input: LayoutInput<'_>,
) -> LayoutOutput {
    let LayoutInput {
        parsed,
        key,
        source,
        live,
        live_key,
        near,
        area,
        pad,
        bottom_pad,
        loaded,
        toggled,
        refold,
    } = input;
    let image_events = loaded.len();
    let code_id = toggled
        .as_deref()
        .and_then(|url| url.strip_prefix(CODE_FOLD))
        .and_then(|id| u64::from_str_radix(id, 16).ok());
    let mut resumed_layout = false;
    let mut rebuilt = false;
    let mut work_resets = 0;
    let recolor = app.preview.markdown.recolor.take();
    let mut still = None;
    let mut before = None;
    let mut toc_delta = 0.0;
    let mut changed = true;
    let stop_offscreen = app.config.markdown_stop_offscreen_layout == Some(true);
    // 排版条件、文字和光标所在的叶子块都未变，也没有图片读好、块开合或未排完的块。
    let unchanged = |laid: &Laid| {
        laid.key == key
            && laid.stop_offscreen == stop_offscreen
            && laid.source == source
            && laid.live.as_ref() == live_key
            && loaded.is_empty()
            && toggled.is_none()
            && !refold
            && !laid.pending()
    };
    let idle_ready = app.preview.markdown.idle.ready();
    if let Some(diagnostics) = &mut app.preview.markdown.diagnostics {
        // 只在确实要推进排版时为已完成的会话建立新 CPU 基线；静止帧不查询 CPU。
        let work_expected = app.preview.markdown.layout.as_ref().is_none_or(|laid| {
            idle_ready
                || !unchanged(laid)
                || laid
                    .near
                    .as_ref()
                    .is_some_and(|kept| !kept.covers(&near, area.h))
        });
        diagnostics.begin_layout(source, key, parsed.blocks.len(), work_expected);
    }
    let mut laid = match app.preview.markdown.layout.take() {
        Some(laid)
            if unchanged(&laid)
                && (laid.near.as_ref()).is_none_or(|kept| kept.covers(&near, area.h)) =>
        {
            changed = false;
            laid
        }
        // 已测量全文时只需恢复绘制项。按需模式的新窗口仍有估高块，须走下方续排路径，
        // 补偿视口上方预取块的高度变化，保持当前阅读位置。
        Some(mut laid) if unchanged(&laid) && !laid.stop_offscreen => {
            laid.refresh_near(app, frame, parsed, live, near);
            laid
        }
        // 稳定条件下沿用整篇槽位、标题和待办队列。新图片只失效引用它的块，不丢弃其余进度。
        Some(mut laid)
            if laid.key == key
                && laid.source == source
                && laid.live.as_ref() == live_key
                && toggled.is_none()
                && !refold =>
        {
            resumed_layout = true;
            let incomplete = laid.incomplete();
            let top = app.preview.markdown.scroll();
            let held = laid
                .place_at(top - laid.pad)
                .map(|(i, off)| (i, off / room_below(&laid, i).max(1.0)));
            changed = laid.resume(app, frame, parsed, live, near, &loaded);
            if !loaded.is_empty() {
                app.preview.markdown.find_doc = None;
            }
            if incomplete || laid.incomplete() {
                app.preview.markdown.find_doc = None;
                app.preview.markdown.selection = None;
            }
            if !laid.stop_offscreen
                && changed
                && let Some((i, share)) = held
            {
                let y = laid.tops[i] + share.min(1.0) * room_below(&laid, i) + pad;
                app.preview.markdown.set_scroll(y);
                app.trace_find_reflow("resume", top, y);
            }
            laid
        }
        mut old => {
            rebuilt = true;
            let hscroll = old.as_ref().map(|l| l.hscroll.clone()).unwrap_or_default();
            let followed = old
                .as_ref()
                .filter(|l| l.source == source && l.live.as_ref() == live_key)
                .and_then(|l| l.followed);
            // 继续上一帧未完成的排版：排版条件和文字都未变，选区、查找结果和光标位置保留。
            let resumed = old.as_ref().is_some_and(|l| {
                l.key == key
                    && l.source == source
                    && l.live.as_ref() == live_key
                    && loaded.is_empty()
                    && toggled.is_none()
                    && !refold
            });
            // 文字变了：选区、查找用的文字作废。只是重排（宽度、图片变了）时选区留着。
            let same_recolored_source = recolor
                .as_ref()
                .is_some_and(|(serial, _)| *serial == source);
            let source_changed = old.as_ref().is_none_or(|l| l.source != source);
            if source_changed && !same_recolored_source {
                app.preview.markdown.selection = None;
            }
            // 拖动块放下后按新顺序排版时，各块从换序前的位置滑到新位置。解析在后台进行时，
            // 新的解析结果到达之前排版仍是旧的，过渡在按新解析结果排版的那一帧开始。
            let revision = app.editor.active().map(|doc| doc.revision);
            let slide = app.preview.markdown.drag.slide;
            let pending = slide.is_some() && slide == revision;
            let reordered = pending && source_changed;
            // 新解析尚未到达（同一份解析结果的重排）时保留标记；文档再次修改时放弃这次过渡。
            if slide.is_some() && (reordered || slide != revision) {
                app.preview.markdown.drag.slide = None;
            }
            if !resumed {
                let same_recolored_text = same_recolored_source
                    && recolor.as_ref().and_then(|(_, live)| live.as_ref()) == live_key
                    && toggled.is_none()
                    && !refold;
                if !same_recolored_text {
                    app.preview.markdown.find_doc = None;
                }
                let clicked = app.preview.markdown.clicked.take();
                if toggled.is_none() {
                    still = old_caret(app, old.as_ref(), source, live_key, clicked);
                }
                let slide = std::mem::take(&mut app.preview.markdown.slide) || reordered;
                // 在预览中输入了文字：各块直接到位（见 `Before::motion`），不记录各块的位置。
                let revision = app.editor.active().map(|d| d.revision);
                let typed = (old.as_ref()).is_some_and(|l| {
                    l.live.as_ref().is_some_and(|k| Some(k.2) != revision)
                        || (l.source != source && live.is_some() && !parsed.toc_blocks.is_empty())
                });
                if typed && !slide && !refold && !reordered {
                    app.preview.markdown.motion = None;
                } else {
                    // 收起、展开标题、折叠代码块、拖动块之后，各块同样滑到新位置，不只在可编辑的预览中。
                    let animate = app.markdown_live() || slide || refold || reordered;
                    before = old
                        .as_ref()
                        .filter(|l| l.key == key && animate)
                        .map(|l| (Before::of(app, l, code_id), slide, reordered));
                }
            }
            let mut sections = match &mut old {
                Some(l) if l.sections_source == source => std::mem::take(&mut l.sections),
                _ => parsed.sections(),
            };
            // 文字未变时保留旧的各块供沿用，并记录视口顶边所在的块，排版期间保持其屏幕位置。
            let same = (old.as_ref())
                .filter(|l| l.source == source && l.blocks.len() == parsed.blocks.len());
            let top = app.preview.markdown.scroll();
            // 顶边在该块里所占的比例：块的高度变了，顶边仍在同一块的相同比例处。
            let held = same.and_then(|l| {
                let (i, off) = l.place_at(top - l.pad)?;
                Some((i, off / room_below(l, i).max(1.0)))
            });
            let mut window = same.map(|l| l.blocks_in(top - l.pad - area.h, top + area.h * 2.0));
            let mut kept = same.map(|l| l.blocks.clone()).unwrap_or_default();
            let mut unresolved = same.map(|l| l.unresolved.clone()).unwrap_or_default();
            let was_pending = same.is_some_and(Laid::pending);
            let full_layout_requested = old.as_ref().is_some_and(|l| l.full_layout_requested);
            // 有图片刚读好时，用到它的块大小变了，需要重排；折叠块开合时，它所在的块需要重排；
            // 其余块沿用上次的结果。
            let mut reuse = old.as_ref().filter(|l| l.key == key).map(|l| {
                let mut entries = if l.pending() {
                    l.fresh()
                } else {
                    l.blocks.clone()
                };
                if !loaded.is_empty() || toggled.is_some() {
                    entries.retain(|entry| {
                        !entry.block.uses_any(&loaded)
                            && toggled
                                .as_deref()
                                .is_none_or(|url| !entry.block.links_to(url))
                    });
                }
                entries
            });
            let mut work = if resumed {
                old.as_mut()
                    .map(|l| std::mem::take(&mut l.work))
                    .unwrap_or_default()
            } else {
                work_resets = old.as_ref().map_or(0, |laid| laid.work.len());
                Work::new()
            };
            // 光标目标可能在文档末尾，首次也直接优先排该块，不先从头追赶。
            if window.is_none() {
                window = app
                    .live_layout_source()
                    .and_then(|at| {
                        parsed
                            .ranges
                            .iter()
                            .rposition(|r| r.start <= at && at <= r.end)
                    })
                    .map(|i| i..i + 1);
            }
            // 未变化的目录保留已测条目高度，正文编辑不使整份目录回到初始估高。
            let mut virtual_tocs = old
                .as_mut()
                .filter(|laid| laid.key == key)
                .map(|laid| {
                    let mut tocs = std::mem::take(&mut laid.virtual_tocs);
                    tocs.retain(|&i, _| {
                        laid.blocks
                            .get(i)
                            .is_some_and(|entry| parsed.hashes.get(i) == Some(&entry.content))
                    });
                    tocs
                })
                .unwrap_or_default();
            let deadline = app.preview.markdown.catch_up.deadline();
            // 视口上方的块高度变化后，视口内的块可能与排版前估计的不同：仍有未排的块时再排一轮。
            let mut laid = loop {
                let later = Some(Later {
                    old: &kept,
                    unresolved: &unresolved,
                    window: window.clone().unwrap_or(0..0),
                    rows: (top - pad, top - pad + area.h),
                    deadline,
                });
                let fresh = reuse.take().unwrap_or_default();
                let mut laid = lay_out(
                    app,
                    frame,
                    parsed,
                    key,
                    source,
                    sections,
                    live,
                    fresh,
                    later,
                    Some(near.clone()),
                    work,
                    virtual_tocs,
                );
                let y = held.map_or(top - pad, |(i, share)| {
                    laid.tops[i] + share.min(1.0) * room_below(&laid, i)
                });
                let seen = laid.blocks_in(y, y + area.h);
                let waits = |i: usize| laid.stale.get(i).copied().unwrap_or(false);
                if window.as_ref() == Some(&seen)
                    || !seen.clone().any(waits)
                    || std::time::Instant::now() >= deadline
                {
                    break laid;
                }
                (reuse, window) = (Some(laid.fresh()), Some(seen));
                sections = laid.sections;
                unresolved = laid.unresolved.clone();
                work = std::mem::take(&mut laid.work);
                virtual_tocs = std::mem::take(&mut laid.virtual_tocs);
                kept = laid.blocks;
            };
            laid.full_layout_requested = full_layout_requested && laid.incomplete();
            // 占位没有准确字符数；补齐期间不能沿用由部分文字构造的查找/选区索引。
            if laid.incomplete() || old.as_ref().is_some_and(Laid::incomplete) {
                app.preview.markdown.find_doc = None;
                app.preview.markdown.selection = None;
                // 屏外仍有占位时，已排好的代码块仍可按自身高度开合。
                if code_id.is_none() {
                    before = None;
                }
            }
            if let Some(old) = old.as_ref().filter(|_| toggled.is_none() && !refold) {
                toc_delta = laid.toc_scroll_delta(app, old);
            }
            // 分帧排版、图片加载完成、收起或展开标题后，视口顶边所在块的屏幕位置不变。
            let anchored = code_id.is_none()
                && (was_pending || laid.pending() || !loaded.is_empty() || refold);
            if let Some((i, share)) = held.filter(|_| anchored) {
                let y = laid.tops[i] + share.min(1.0) * room_below(&laid, i) + pad;
                app.preview.markdown.set_scroll(y);
                app.trace_find_reflow("rebuild", top, y);
                still = None;
            }
            app.preview.markdown.catch_up.pending = laid.pending();
            // 释放了要画的项的块不再使用排版缓存，缓存只保留其余的块用到的条目。
            if laid.near.is_some() {
                let used = laid
                    .blocks
                    .iter()
                    .map(|entry| &*entry.block.memo)
                    .chain(laid.work.values().map(|(_, staged)| staged.memo_keys()));
                app.preview.markdown.memo.keep_only(used);
            }
            laid.hscroll = hscroll;
            laid.followed = followed;
            laid
        }
    };
    // 旧的顶部留白已用于计算重排锚点；更新几何后再刷新目录和离屏内容。
    if laid.pad != pad {
        laid.caret.set(None);
    }
    laid.pad = pad;
    laid.bottom_pad = bottom_pad;
    // 目录内部滚动不一定越过顶层块的 Near 范围，仍需按条目补齐当前视口。
    changed |= laid.refresh_tocs(app, frame, parsed, pad);
    // 视口补排、重建和目录更新优先，避免同一帧再叠加一次离屏批次。
    if !resumed_layout
        && !rebuilt
        && !changed
        && let Some((batch, backwards)) = app.take_markdown_idle(&laid)
    {
        let advanced = laid.resume_idle(app, frame, parsed, live, batch, backwards);
        changed |= advanced;
        resumed_layout = true;
    }
    if let Some(diagnostics) = &mut app.preview.markdown.diagnostics {
        diagnostics.end_layout(crate::app::preview::markdown::diagnostics::LayoutSample {
            resumed: resumed_layout,
            rebuilt,
            ready_blocks: parsed.blocks.len().saturating_sub(laid.remaining()),
            remaining_blocks: laid.remaining(),
            work_resets,
            image_events,
            parse_wall: app.preview.markdown.cost,
        });
    }
    LayoutOutput {
        changed,
        toggling_code: code_id.is_some(),
        laid,
        still,
        toc_delta,
        before,
    }
}
