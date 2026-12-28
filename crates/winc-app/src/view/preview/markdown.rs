//! Markdown 预览的排版和绘制，字号与间距都按逻辑像素算。
//!
//! 正文字号默认与编辑器一致，可独立设置；行高 1.5 倍，段落之间 16 逻辑像素，
//! 标题为正文的 2/1.5/1.25/1/0.875/0.85 倍。排版在 `layout` 子模块里做，要量字宽，所以在绘制
//! 时进行，结果按顶层块缓存（[`Laid`]）：文字改了只重排变了的块，宽度、字号、配色或图片大小
//! 变了才整份重排。换行时不在「，。」这类标点前面、「（“」这类标点后面断。

use cpui_render::{Color, Font, Frame, Rect, Stroke};
use winc_i18n::t;
use winc_preview::markdown::syntax::WIKI;

use crate::app::Hover;
use crate::app::animation::CaretTarget;
use crate::app::preview::markdown::diagnostics::phases::{Counter, Phase, Trace};
use crate::app::preview::markdown::drag;
use crate::app::preview::markdown::drag::HEADING_FOLD_ROOM;
use crate::app::preview::markdown::resize::{ImageAt, OUTLINE_GAP};
use crate::app::preview::markdown::{ImageSlot, TableBar, TocTarget};
use crate::app::{App, Focus, ScrollArea};
use crate::icons;
use crate::layout::drawn_scroll;
use crate::theme::{PROSE_FONT, Palette, colors::ColorKey};
use crate::view::draw_current_match_outline;
use winc_theme::SCROLLBAR_HIT;

mod code_buttons;
mod find;
mod layout;
mod minimap;
mod resize;
pub(in crate::view) mod table;
mod viewer;
mod vim_caret;

use code_buttons::{code_button, code_toggle_button, copied_pill, language_button};
use find::Mark;
use table::{draw_table_fades, draw_table_scrollbar, table_toolbar};

pub(crate) use code_buttons::copy_button;
pub(in crate::view) use viewer::draw_diagram_view;

mod drag_view;
mod overlay;
pub(crate) use overlay::caret_bar;
use overlay::{draw_heading_folds, draw_source_numbers, heading_fold_column, room_below};
use winc_typeset::Item;

use crate::app::preview::markdown::laid::*;

/// 为这一帧登记 `items` 中的图片：被拖动的块原位置不绘制，浮动卡片仍使用图片的像素。
fn note_images(
    items: &[Item],
    scale: f32,
    slots: &std::collections::HashMap<std::path::PathBuf, ImageSlot>,
    shown: &mut Vec<std::path::PathBuf>,
    wanted: &mut Vec<(std::path::PathBuf, (u32, u32))>,
) {
    for item in items {
        let Item::Image { rect, path, .. } = item else {
            continue;
        };
        let size = (
            (rect.w * scale).round() as u32,
            (rect.h * scale).round() as u32,
        );
        let ready = matches!(slots.get(path), Some(ImageSlot::Ready { pixels, .. })
            if pixels.iter().any(|px| (px.width, px.height) == size));
        if !ready && !matches!(slots.get(path), Some(ImageSlot::Failed)) {
            wanted.push((path.clone(), size));
        }
        shown.push(path.clone());
    }
}

/// 以 `(left, top)` 为块的左上角绘制 `items` 中的底色和文字，裁剪到 `clip`。
fn draw_plain(frame: &mut Frame<'_>, items: &[Item], (left, top): (f32, f32), clip: Rect) {
    for item in items {
        match item {
            Item::Fill { .. } | Item::Corners { .. } | Item::Highlight { .. } => {
                item.draw_background(frame, (left, top), clip);
            }
            Item::Text {
                x,
                baseline,
                text,
                font,
                color,
                ..
            } => {
                text.draw(frame, *font, (left + x, top + baseline), *color, clip);
            }
            _ => {}
        }
    }
}

/// 收起时新排版只含首行。底边以上尚未收完的行从旧排版按可见范围取出，
/// 只绘制文字和行号，不把旧选区、链接或按钮带回新排版。
fn draw_closing_rows(frame: &mut Frame<'_>, fold: &CodeFold, rect: Rect, pad: f32, area: Rect) {
    let start = rect.y + fold.rect.h - pad;
    let clip = Rect::new(rect.x, start, rect.w, rect.h - fold.rect.h).intersect(area);
    if clip.w <= 0.0 || clip.h <= 0.0 {
        return;
    }
    let left = rect.x - fold.old_body.x;
    let top = rect.y - fold.old_body.y;
    let mut rows = Vec::new();
    fold.old
        .visible(clip.y - top, clip.bottom() - top, &mut rows);
    for k in rows {
        if let Item::Text {
            x,
            baseline,
            text,
            font,
            color,
            ..
        } = &fold.old.items[k as usize]
            && (start - top..fold.old_body.bottom()).contains(baseline)
        {
            text.draw(frame, *font, (left + x, top + baseline), *color, clip);
        }
    }
}

/// 在指向不存在的文件或标题的链接下方绘制错误色的虚线。
fn draw_broken_links(app: &mut App, frame: &mut Frame<'_>, area: Rect) {
    let color = app.palette.error.alpha(0.7);
    // 检查链接需要可变借用 `app`，检查期间暂时移出本帧的链接。
    let links = std::mem::take(&mut app.hits.markdown_links);
    for (rect, url, ..) in &links {
        // 预览控件的地址以 `\u{1}` 开头，不检查。维基链接的地址也以它开头，需要检查。
        let control = url.starts_with('\u{1}') && !url.starts_with(WIKI);
        if control || app.check_markdown_link(url).is_none() {
            continue;
        }
        let y = (rect.bottom() - 1.5).round();
        let mut x = rect.x;
        while x < rect.right() {
            let w = 2.0f32.min(rect.right() - x);
            frame.rect_clipped(Rect::new(x, y, w, 1.0), 0.0, color, area);
            x += 4.0;
        }
    }
    app.hits.markdown_links = links;
}

/// 在 `area`（窗口坐标，逻辑像素）里画当前文档的 Markdown 预览。
///
/// 排版结果和光标位置写回 `app.preview.markdown`，可点击范围记入 `app.hits`；
/// 需要读取的图片记进请求，下一帧再画。
pub(in crate::view) fn draw(app: &mut App, frame: &mut Frame<'_>, area: Rect) {
    // 终端最大化时不按零宽区域重排，也不留下预览命中区。
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    app.sync_markdown_image_brightness();
    let mut trace = app
        .preview
        .markdown
        .diagnostics
        .as_ref()
        .map(|_| Trace::new());
    if !app.markdown_toc_on() {
        app.clear_markdown_toc();
    }
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &palette;
    let background = p.markdown_bg();
    if let Some(trace) = &mut trace {
        trace.add_count(
            Counter::PrepareCoverEligible,
            usize::from(crate::view::markdown_background_cover(app).is_some()),
        );
        trace.mark_detail(Phase::PrepareEntry);
    }
    frame.surface(area, background);
    if let Some(trace) = &mut trace {
        trace.mark_detail(Phase::PrepareBackground);
    }
    app.preview.markdown.area = area;
    // 分栏右侧只是映射出的光标，不能覆盖左侧源码编辑器的主光标动画。
    let owns_caret = area == app.layout.markdown_content() && !app.panes.drawing_background;
    // 可编辑的预览在排版之前取得当前文字的解析结果，本帧即按最新的结构显示。
    // 返回 true 也可能只是版本已最新；仅在诊断开启时比较实际解析版本。
    let parse_before = trace.as_ref().map(|_| app.preview.markdown.parse_serial);
    app.parse_markdown_inline();
    // 第一次解析还没回来：先留空。
    let Some(parsed) = app.preview.markdown.parsed.clone() else {
        if owns_caret {
            app.caret_hidden();
        }
        return;
    };
    if let Some(trace) = &mut trace {
        trace.add_count(
            Counter::PrepareParseChanges,
            usize::from(parse_before != Some(app.preview.markdown.parse_serial)),
        );
        trace.mark_detail(Phase::PrepareParse);
    }
    let align_outline = app.prepare_outline_heading();
    if let Some(trace) = &mut trace {
        trace.add_count(Counter::PrepareOutlineAligns, usize::from(align_outline));
        trace.mark_detail(Phase::PrepareOutline);
    }
    let horizontal_pad = if area.w >= 600.0 { PAD } else { PAD_NARROW };
    let widest = match app.config.markdown_text_width.unwrap_or_default() {
        winc_config::TextWidth::Standard => MAX_WIDTH,
        winc_config::TextWidth::Wide => WIDE_WIDTH,
        winc_config::TextWidth::Full => f32::MAX,
    };
    let width = (area.w - horizontal_pad * 2.0).clamp(1.0, widest).floor();
    let left = (area.x + (area.w - width) / 2.0).round();
    // 有标题列表时正文左侧为指示条留出位置，留白不足时正文右移并变窄。钉住的列表占一列，
    // 同样由正文让出；让出后正文窄于 `TOC_PINNED_BODY` 时只保留指示条的位置。
    let numbers = number_room(app, frame);
    let handles = drag::shows_handles(app);
    let gutter_w = drag::left_gutter(app, numbers);
    let narrowed = |to: f32| (area.right() - horizontal_pad - to).floor();
    let outline = app.markdown_toc_on() && has_outline(&parsed);
    let bars = area.x + TOC_ROOM;
    let max_toc = (area.w - horizontal_pad - TOC_PINNED_EDGE - gutter_w - TOC_PINNED_BODY).floor();
    app.preview.markdown.toc_max_width = max_toc.clamp(0.0, TOC_PINNED_MAX);
    let pinned_col = (outline && app.state.markdown_toc_pinned)
        .then(|| match app.markdown_toc_width() {
            Some(custom) if max_toc >= TOC_PINNED_MIN => {
                Some(custom.clamp(TOC_PINNED_MIN, max_toc.min(TOC_PINNED_MAX)))
            }
            None if max_toc >= TOC_PINNED_COLUMN => Some(TOC_PINNED_COLUMN),
            _ => None,
        })
        .flatten();
    let (mut left, mut width) = match (outline, pinned_col) {
        (true, Some(col)) => {
            let pushed = area.x + TOC_PINNED_EDGE + col;
            if left < pushed {
                (pushed, width.min(narrowed(pushed)))
            } else {
                (left, width)
            }
        }
        (true, None) if left < bars => (bars, width.min(narrowed(bars)).max(1.0)),
        _ => (left, width),
    };
    // 可以拖动块时，正文左侧依次预留把手、折叠箭头和行号栏的位置；仅当居中后的左侧留白不足时右移。
    let source_width = (width - numbers).max(1.).floor();
    if handles {
        let floor = match (outline, pinned_col) {
            (true, Some(col)) => area.x + TOC_PINNED_EDGE + col,
            (true, None) => area.x + TOC_ROOM,
            (false, _) => area.x + horizontal_pad,
        };
        (left, width) =
            drag_view::make_room(numbers, (left, width), floor, area.right() - horizontal_pad);
        width = width.min(source_width);
    } else {
        left += numbers;
        width = source_width;
    }
    app.hits.markdown_numbers = numbers;
    // 比正文宽的表格占用两侧留白，左侧让出行号、拖动把手和钉住的标题列表；标题指示条浮在
    // 表格之上。设置为限制在正文宽度以内时不占用留白。
    let fit = app.config.markdown_fit_tables != Some(false);
    let bleed = match !fit && has_tables(&parsed) {
        true => {
            let left_bleed = if numbers > 0.0 || handles || outline {
                0.0
            } else {
                (left - (area.x + horizontal_pad)).max(0.0)
            };
            let right = (area.right() - horizontal_pad - (left + width)).max(0.0);
            (left_bleed, right)
        }
        false => (0.0, 0.0),
    };
    // 钉住状态变化时正文按新宽度排版，左边缘从原位置过渡到新位置，与标题列表的过渡同步。
    app.preview.markdown.toc_left = left;
    let left = match (app.preview.markdown.toc_pin, app.preview.markdown.toc_slide) {
        (Some((_, clock)), Some(from)) => clock.between(from, left),
        _ => {
            app.preview.markdown.toc_slide = None;
            left
        }
    };
    let base = body_size(app);
    let key = Key {
        width,
        base,
        text: ColorKey::MarkdownText.get(p),
        background,
        images: app.preview.markdown.images_version,
        // 代码块内部行号在可编辑、分栏和只读预览中使用同一设置。
        numbers: app.markdown_line_numbers_on(),
        code_wrap: !app.state.markdown_code_nowrap,
        tall: (area.h * TALL_SHARE).round().max(TALL_MIN),
        bleed,
        headings: app.markdown_numbers_on(),
    };
    // Markdown 正文顶部与视口对齐；只在查找定位到首显示行时腾出工具栏空间。
    let base_top_pad = if app
        .editor
        .active()
        .is_some_and(|doc| doc.preview_kind() == Some(winc_editor::PreviewKind::Markdown))
    {
        0.0
    } else {
        horizontal_pad
    };
    let pad = if (app.markdown_live() || app.markdown_focused())
        && app.find_top_inset_active()
        && app.layout.search.h > 0.0
    {
        let inset = (app.layout.search.bottom() - area.y + 8.0)
            .max(0.0)
            .min((area.h - app.fonts.line_height).max(0.0));
        base_top_pad.max(inset)
    } else {
        base_top_pad
    };
    let source = app.preview.markdown.parse_serial;
    if let Some(trace) = &mut trace {
        trace.mark_detail(Phase::PrepareGeometry);
    }
    let keep_scroll = app.live_selection_keeps_scroll();
    let caret_leaf = app.live_editing().then(|| app.live_layout_leaf()).flatten();
    let live = caret_leaf
        .as_ref()
        .filter(|leaf| !leaf.table || !app.live_table_selection_keeps_layout());
    let live_key = live.map(|l| live_key(l, app.preedit_at(Focus::Editor)));
    let blank = live.is_some_and(|l| l.blank);
    if let Some(trace) = &mut trace {
        trace.add_count(
            Counter::PrepareLiveLeaves,
            usize::from(caret_leaf.is_some()),
        );
        trace.mark_detail(Phase::PrepareCaret);
    }
    app.prepare_markdown_place(
        area == app.layout.markdown_content(),
        key,
        live_key.as_ref(),
    );
    if let Some(trace) = &mut trace {
        trace.add_count(
            Counter::PreparePlaceHolds,
            usize::from(app.preview.markdown.holds_place()),
        );
        trace.mark_detail(Phase::PreparePlace);
    }
    let loaded = std::mem::take(&mut app.preview.markdown.loaded);
    let toggled = app.preview.markdown.toggled_now.take();
    let refold = std::mem::take(&mut app.preview.markdown.refold);
    // 很长的文档只保留这个范围内的块的排版结果：视口前后各两屏，以及光标、选区所在的块前后。
    let near = {
        let view = app.preview.markdown.scroll() - pad;
        let around = |block: usize| block.saturating_sub(NEAR_BLOCKS)..block + NEAR_BLOCKS + 1;
        let chosen = app.preview.markdown.selection;
        let picked = (app.preview.markdown.layout.as_ref().zip(chosen)).map(|(laid, (a, b))| {
            let block = |at: usize| laid.starts.partition_point(|&s| s <= at).saturating_sub(1);
            block(a.min(b)).saturating_sub(1)..block(a.max(b)) + 2
        });
        let caret = caret_leaf.as_ref().map(|leaf| around(leaf.block));
        let drag = app.preview.markdown.drag.session.as_ref();
        let dragged = drag.map(|session| around(session.block));
        let target = drag.and_then(|session| match session.target {
            drag::Boundary::Block(block) => Some(around(block)),
            drag::Boundary::Item(_) => None,
        });
        Near {
            rows: (view - area.h * 2.0, view + area.h * 3.0),
            blocks: caret
                .into_iter()
                .chain(picked)
                .chain(dragged)
                .chain(target)
                .chain(app.preview.markdown.place_blocks())
                .collect(),
        }
    };
    if let Some(trace) = &mut trace {
        trace.finish_detail(Phase::PrepareNear, Phase::PreviewPrepare);
    }
    let pad_changed = app
        .preview
        .markdown
        .layout
        .as_ref()
        .is_none_or(|laid| laid.pad != pad || laid.bottom_pad != horizontal_pad);
    let layout::LayoutOutput {
        mut laid,
        toggling_code,
        still,
        toc_delta,
        mut before,
        changed,
    } = layout::resolve_layout(
        app,
        frame,
        layout::LayoutInput {
            parsed: &parsed,
            key,
            source,
            live,
            live_key: live_key.as_ref(),
            near,
            area,
            pad,
            bottom_pad: horizontal_pad,
            loaded,
            toggled,
            refold,
        },
    );
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewResolve);
    }
    laid.left = left;
    if app.layout.markdown_minimap.w > 0.0 {
        let fit_mode = app.config.minimap_mode.unwrap_or_default() == winc_config::MinimapMode::Fit;
        app.preview
            .markdown
            .minimap
            .ensure(&laid, &parsed, frame, fit_mode);
    }
    laid.set_upstream(app.live_upstream());
    app.preview.markdown.height = laid.height();
    // 可编辑的预览与编辑区相同：内容高于一屏时，最后一行下方可以滚出一段空白。
    if app.markdown_live() && app.preview.markdown.height > area.h {
        app.preview.markdown.height += area.h * winc_layout::OVERSCROLL;
    }
    // 大纲定位到文末标题时，仅补足该标题到达视口顶部所需的空间。
    if let Some(top) = app.outline_heading_top(&laid) {
        app.preview.markdown.height = app.preview.markdown.height.max(top + area.h);
    }
    app.preview.markdown.update_code_fold_scroll(toggling_code);
    let mut compensated = false;
    if !keep_scroll && !app.preview.markdown.holds_place() {
        if toc_delta != 0.0 && !align_outline {
            let md = &mut app.preview.markdown;
            let scroll = md.scroll();
            md.scroll_to(scroll + toc_delta);
            compensated = md.scroll() != scroll;
            // 后台解析返回时光标版本可能已相同，目录重排仍应直接到位。
            before = None;
            md.motion = None;
        } else {
            keep_caret_still(app, still, &laid);
        }
    }
    let full = area == app.layout.markdown_content();
    let aligned = full && app.align_markdown_mode(&laid, changed);
    let restored = app.restore_markdown_place(&mut laid, changed) || compensated || aligned;
    let restore_refreshed =
        restored && app.refresh_markdown_window(frame, &mut laid, &parsed, live);
    app.preview.markdown.layout = Some(laid);
    app.finish_markdown_selection();
    app.follow_live_caret(keep_scroll || aligned);
    // 分栏时右边跟着左边滚。
    if !full {
        app.sync_markdown_scroll(toggling_code);
    }
    app.scroll_to_pending_target();
    app.scroll_to_pending_anchor();
    app.scroll_to_pending_reading();
    app.hold_book_place();
    app.align_outline_heading(align_outline);
    app.apply_live_find_match();
    // 补齐全文后同帧续接查找；跳转后的视口由下面的窗口刷新处理。
    app.resume_markdown_find();
    // 拖动的状态在取出 `layout` 之前推进：列表项的形状按当前排版计算。
    let dragging = drag_view::prepare(app);
    drag_view::draw_hover_highlight(app, frame, area);
    // `layout` 刚在上面放进去，取出时一定存在。
    let mut laid = app.preview.markdown.layout.take().expect("刚放进去");
    // 最终滚动位置可能已跨出本帧的排版窗口；补齐普通正文并排入后续预算。
    let refreshed =
        laid.stop_offscreen && app.refresh_markdown_window(frame, &mut laid, &parsed, live);
    // 模式/阅读位置恢复、查找和分栏同步都可能在 resolve 之后改变滚动位置。
    // 在最终视口补齐目录，避免等下一次用户输入才出现目标条目。
    let tocs_refreshed = laid.refresh_tocs(app, frame, &parsed, pad);
    if tocs_refreshed || refreshed {
        let extra = if app.markdown_live() && laid.height() > area.h {
            area.h * crate::layout::OVERSCROLL
        } else {
            0.0
        };
        app.preview.markdown.height = laid.height() + extra;
        if let Some(top) = app.outline_heading_top(&laid) {
            app.preview.markdown.height = app.preview.markdown.height.max(top + area.h);
        }
        app.preview.markdown.update_code_fold_scroll(toggling_code);
    }
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewRestore);
    }

    if full {
        app.finish_markdown_edge(laid.pending());
    }
    let finding = app.live_find_waiting();
    app.finish_live_find_frame(
        &laid,
        changed || pad_changed || restore_refreshed || refreshed || tocs_refreshed,
    );
    let max = app.preview.markdown.max_scroll();
    let scroll = app.preview.markdown.scroll().min(max);
    let origin_y = area.y + pad - scroll;
    if let Some((before, slide, reordered)) =
        before.filter(|_| !align_outline && !aligned && !finding)
    {
        let muted = p.text_muted;
        let mut moves = before.motion(&laid, scroll, muted, slide, reordered);
        app.carry_drag_release(&before, &laid, scroll, &mut moves);
        let duration = match reordered {
            true => crate::app::animation::DROP_SLIDE,
            false => crate::app::animation::MARKDOWN_MOTION,
        };
        app.start_markdown_motion(moves, duration);
    }
    let motion = app.preview.markdown.motion.take();
    let selection_color = ColorKey::MarkdownSelection.get(p);
    let match_color = ColorKey::MarkdownSearchMatch.get(p);
    let current_match_color = ColorKey::MarkdownSearchCurrent.get(p);
    let current_match_outline = ColorKey::MarkdownSearchOutline.get(p);
    // 拖着选文字时不出复制按钮。
    let mouse = if !app.dragging() {
        app.mouse()
    } else {
        (f32::NAN, f32::NAN)
    };
    // 代码块的运行按钮把命令送到终端：终端模块关着时不出。
    let runnable = app.terminal_enabled();
    // 围栏代码块的语言按钮改写文档：只在可以直接编辑的预览中出现。
    let editable = app.markdown_live();
    // 分栏时编辑区光标在预览上的位置。
    let mirrored = (area != app.layout.markdown_content())
        .then(|| app.markdown_caret_source())
        .flatten()
        .and_then(|source| laid.caret_point(source));
    // 标出编辑区光标所在的行，便于对照两侧的位置；键盘焦点在预览上时不标出。
    let caret = mirrored.filter(|_| !app.preview.markdown.focused);
    // 预览的文字中同样画出光标；在预览上点击后光标移到点中处，选中文字时不画。
    let picked = app.preview.markdown.selection.is_none_or(|(a, b)| a == b);
    let mirrored = mirrored.filter(|_| !app.preview.markdown.focused || picked);
    // 可编辑的预览：文字光标和选区（原文位置），画在预览上。在预览上点过、移过光标或者打过
    // 字之后才显示光标；刚打开、只是阅读时不显示，光标停在文首也不会落在居中的图片旁边。
    let editing = app.live_caret_shown();
    let resizable = app.markdown_live();
    let selected_rule = app.selected_markdown_rule();
    let live_caret = resizable
        .then(|| app.live_caret_source())
        .flatten()
        .filter(|_| editing);
    let layout_caret = live_caret.and_then(|_| app.live_layout_source());
    if !keep_scroll && let Some(source) = layout_caret {
        laid.follow_caret(source);
    }
    let sticky = laid.sticky_header(area, scroll, motion.as_ref());
    let live_marks = resizable
        .then(|| {
            let doc = app.editor.active()?;
            let rope = doc.text().rope()?;
            let byte = |c: usize| rope.char_to_byte(c.min(rope.len_chars()));
            let range = |s: winc_core::Selection| (byte(s.from()), byte(s.to()));
            Some([
                editing.then(|| range(doc.selection)),
                app.vim_yanked(doc.id).map(range),
            ])
        })
        .flatten()
        .unwrap_or_default();
    let live_selection = live_marks[0].filter(|(a, b)| a < b);
    let focus = app.markdown_focus() && app.focus == crate::app::Focus::Editor;
    // 组字中输入法光标之前的字数和组字的字数，用于定位正文中的组字光标。
    let composing = {
        let preedit = app.preedit_at(Focus::Editor);
        let at = app.preedit_cursor(preedit);
        at.map(|at| (preedit[..at].chars().count(), preedit.chars().count()))
    };
    let trace_outlines = app.find_outline_tracing();
    let mut outline_counts = [0, 0, 0];
    let mut first_outline = None;
    let find_bar = app.layout.search;
    let copied_code = app
        .preview
        .markdown
        .copied
        .as_ref()
        .map(|(code, _)| code.clone());
    let pill_optical = crate::view::optical_center(app, 12.0);
    let wallpaper = app.has_wallpaper();
    let md = &mut app.preview.markdown;
    let selection = md
        .selection
        .map(|(a, b)| (a.min(b), a.max(b)))
        .filter(|(a, b)| a < b);
    // 查找条在查预览的文字时，标出匹配。
    let search = &app.bars.search;
    let search_preview = app.layout.search.h > 0.0
        && md.find_doc.is_some()
        && search.document() == md.find_doc.as_ref().map(|d| d.id);
    // 可编辑的预览中查找对着文档：匹配是原文中的位置（字符偏移），换算到每段文字里的字。
    let search_source = (live_caret.is_some() && app.layout.search.h > 0.0)
        .then(|| app.editor.active())
        .flatten()
        .filter(|d| search.document() == Some(d.id))
        .and_then(|d| d.text().rope());
    let current_match = search
        .current_match()
        .filter(|_| search_preview || search_source.is_some());
    let mut outlines = find::Outlines::default();
    let mut draw_outline = |frame: &mut Frame<'_>, rect: Rect, clip: Rect| {
        if trace_outlines {
            outline_counts[0] += 1;
            let visible = rect.intersect(clip);
            if visible.w > 0.0 && visible.h > 0.0 {
                outline_counts[1] += 1;
                first_outline.get_or_insert(visible);
                let covered = visible.intersect(find_bar);
                outline_counts[2] += usize::from(covered.w > 0.0 && covered.h > 0.0);
            }
        }
        draw_current_match_outline(frame, rect, current_match_outline, clip);
    };
    let mut wanted = Vec::new();
    // 这一帧绘制范围内的图片。
    let mut images = Vec::new();
    let mut shown = Vec::new();
    let mut toolbar = None;
    let mut languages = Vec::new();
    // 可横向滚动的表格的滚动条，各块绘制完成后再绘制：（块，表格，显示区域，滚动位置）。
    let mut bars = Vec::new();
    // 分栏时将正文裁剪到顶部避让以下，保留整个预览区域用于定位和绘制滚动条。
    let body = if area == app.layout.markdown_content() {
        area
    } else {
        Rect::new(area.x, area.y + pad, area.w, (area.h - pad).max(0.0))
    };
    let first = laid
        .tops
        .partition_point(|&t| origin_y + t <= body.y)
        .saturating_sub(1);
    // 专注模式：光标所在的块以外画得淡一些。
    let focused = layout_caret.filter(|_| focus).and_then(|source| {
        let i = laid
            .ranges
            .partition_point(|r| r.start <= source)
            .checked_sub(1)?;
        (source <= laid.ranges[i].end).then_some(i)
    });
    // 正常内容先画，表头最后复用相同的绘制与命中路径，包含选区、查找标记、链接和图片。
    let offset = |i: usize| {
        let shift = dragging
            .as_ref()
            .map_or(0.0, |drag| drag.block_shift(md, i));
        motion.as_ref().map_or(0.0, |motion| motion.offset(i)) + shift
    };
    let mut passes = Vec::new();
    for (i, entry) in laid.blocks.iter().enumerate().skip(first) {
        let block = &entry.block;
        if dragging.as_ref().is_some_and(|drag| drag.hides(i)) {
            note_images(
                &block.items,
                frame.scale(),
                &md.images,
                &mut images,
                &mut wanted,
            );
            continue;
        }
        let area = body;
        let top = origin_y + laid.tops[i] + offset(i);
        if top > area.bottom() {
            break;
        }
        if top + block.height >= area.y {
            passes.push((i, None));
        }
    }
    if let Some(head) = sticky.as_ref() {
        passes.push((head.block, Some(head)));
    }
    for (i, overlay) in passes {
        let block = &laid.blocks[i].block;
        let opacity = match focused {
            Some(b) if b != i => crate::theme::FOCUS_DIM,
            _ => 1.0,
        };
        let top = origin_y + laid.tops[i] + overlay.map_or_else(|| offset(i), |head| head.delta);
        let area = body;
        let whole = area;
        // 滑动过程中每块只绘制到下一块（同样在滑动）的上边缘：变高的块逐渐显露，
        // 变矮的块不与下方滑上来的块重叠。
        let area = match (overlay, &motion) {
            (Some(head), _) => head.rect,
            (None, Some(m)) if m.moving() => {
                let next = laid
                    .tops
                    .get(i + 1)
                    .map_or(f32::INFINITY, |t| origin_y + t + offset(i + 1));
                let (y0, y1) = (top.max(area.y), next.min(area.bottom()));
                Rect::new(area.x, y0, area.w, (y1 - y0).max(0.0))
            }
            _ => area,
        };
        let fading = motion.as_ref().map_or(&[][..], |m| m.fading(i));
        let fade = motion.as_ref().map_or(1.0, |m| m.clock.progress());
        let code = motion
            .as_ref()
            .and_then(|m| m.code_fold(i))
            .filter(|_| overlay.is_none());
        // 刚显示原文的块：渲染结果另有偏移，原文裁剪到渲染结果的上边缘。
        let inner = overlay
            .is_none()
            .then(|| motion.as_ref().and_then(|m| m.inner(i)))
            .flatten();
        let reach = inner.map_or(0.0, |(_, d)| d.abs());
        // 引用或列表中，代码框后面可能还有同一顶层块的内容，随底边一起移动。
        let shift = code.map_or(0.0, |(fold, h)| h - fold.rect.h);
        let shift_below = |y: f32| match code {
            Some((fold, _)) if y >= fold.rect.bottom() => shift,
            _ => 0.0,
        };
        let fixed = |r: &Rect| Rect::new(left + r.x, top + r.y + shift_below(r.y), r.w, r.h);
        if let Some(head) = overlay {
            shown.clear();
            shown.extend(head.items.clone());
            table::cover_header_hits(&mut app.hits, head.rect);
            // 表头底色本身半透明；先铺实色，避免透出下方正文。
            table::draw_header_background(frame, head.rect, background);
        } else {
            let start = area.y - top - reach;
            let end = area.bottom() - top + reach;
            block.visible(start, end, &mut shown);
            if let Some((fold, _)) = code
                && block.height > fold.rect.bottom()
                && end - shift > fold.rect.bottom()
            {
                let mut after = Vec::new();
                block.visible(
                    (start - shift).max(fold.rect.bottom()),
                    end - shift,
                    &mut after,
                );
                shown.extend(after);
                shown.sort_unstable();
                shown.dedup();
            }
        }
        if let Some(leaving) = motion
            .as_ref()
            .and_then(|m| m.leaving(i))
            .filter(|_| overlay.is_none())
        {
            let at = origin_y + laid.tops[i] + leaving.offset * (1.0 - fade);
            let clip = Rect::new(whole.x, whole.y, whole.w, (top - whole.y).max(0.0));
            let alpha = 1.0 - motion.as_ref().map_or(1.0, |m| m.clock.linear());
            let source = &leaving.old.items[..leaving.items as usize];
            frame.with_opacity(alpha, |frame| draw_plain(frame, source, (left, at), clip));
        }
        frame.with_fade(background, opacity, |frame| {
            for (k, item) in shown
                .iter()
                .map(|&k| (k as usize, &block.items[k as usize]))
            {
                // 列表项拖动中和放下后按项平移；被拖动的项由浮动卡片代替，不绘制。
                let drag = dragging.as_ref();
                let Some(dy) = drag.map_or(Some(0.0), |d| d.item_offset(md, i, laid.tops[i], item))
                else {
                    continue;
                };
                let top = top
                    + dy
                    + if code.is_some() {
                        shift_below(item.span_y().0)
                    } else {
                        0.0
                    };
                let (top, area) = match inner {
                    Some((first, d)) if k >= first => (top + d, area),
                    Some((_, d)) => {
                        let edge =
                            (top + block.preview.map_or(0.0, |p| p.1) + d).min(area.bottom());
                        (
                            top,
                            Rect::new(area.x, area.y, area.w, (edge - area.y).max(0.0)),
                        )
                    }
                    None => (top, area),
                };
                // 可横向滚动的表格中的项：按滚动位置左移，裁剪到表格的显示区域内。
                let (off, strip) = laid.shift(i, k);
                let area = strip.map_or(area, |s| area.intersect(fixed(&s)));
                let left = left - off;
                let at = |r: &Rect| Rect::new(left + r.x, top + r.y, r.w, r.h);
                match item {
                    Item::Text {
                        x,
                        baseline,
                        text,
                        font,
                        color,
                        span,
                    } => {
                        let area = match code {
                            Some((fold, h))
                                if !fold.folded
                                    && (fold.rect.y..fold.rect.bottom()).contains(baseline) =>
                            {
                                let bottom = (top + fold.rect.y + h - base).min(area.bottom());
                                Rect::new(area.x, area.y, area.w, (bottom - area.y).max(0.0))
                            }
                            _ => area,
                        };
                        if let Some(span) = span {
                            let from = laid.starts[i] + span.start;
                            let to = from + span.advances.len();
                            let mut mark = |a: usize, b: usize, kind: Mark| {
                                let (a, b) = (a.max(from), b.min(to));
                                let point = kind.point();
                                if a > b || (a == b && !point) {
                                    return;
                                }
                                let x0: f32 = span.advances[..a - from].iter().sum();
                                let width = if point {
                                    2.0
                                } else {
                                    span.advances[a - from..b - from].iter().sum()
                                };
                                let (y0, h) = line_box(top + baseline, font.size);
                                let r = Rect::new(left + x + x0, y0, width, h);
                                match kind {
                                    Mark::Selection(color) => {
                                        frame.rect_clipped(r, 2.0, color, area);
                                    }
                                    Mark::Match { range, span } => {
                                        if point && !outlines.show_point(range.0, r, area) {
                                            return;
                                        }
                                        let (r, radii) = find::segment(
                                            r,
                                            range,
                                            span,
                                            left,
                                            block.items[..k].last(),
                                        );
                                        let color = if current_match == Some(range) {
                                            outlines.push(a..b, top + baseline, r, area);
                                            current_match_color
                                        } else {
                                            match_color
                                        };
                                        frame.rect_clipped(r, radii, color, area);
                                    }
                                }
                            };
                            if search_preview {
                                for &range in search.matches_in(from, to) {
                                    mark(
                                        range.0,
                                        range.1,
                                        Mark::Match {
                                            range,
                                            span: (from, to),
                                        },
                                    );
                                }
                            }
                            if let Some((a, b)) = selection {
                                mark(a, b, Mark::Selection(selection_color));
                            }
                            let start = laid.ranges.get(i).map_or(0, |r| r.start);
                            let local = |s: usize| span.chars_before(text, s.saturating_sub(start));
                            if span.source.is_some() {
                                for (a, b) in live_marks.into_iter().flatten() {
                                    if a < b {
                                        mark(
                                            from + local(a),
                                            from + local(b),
                                            Mark::Selection(p.selection),
                                        );
                                    }
                                }
                            }
                            if let Some(rope) = search_source
                                && let Some(first) = span.source_of(text, 0)
                                && let Some(last) = span.source_of(text, span.advances.len())
                            {
                                let chars = |b: usize| rope.byte_to_char(b.min(rope.len_bytes()));
                                let byte = |c: usize| rope.char_to_byte(c.min(rope.len_chars()));
                                let (c0, c1) = (chars(start + first), chars(start + last));
                                for &(a, b) in search.matches_in(c0, c1) {
                                    mark(
                                        from + local(byte(a)),
                                        from + local(byte(b)),
                                        Mark::Match {
                                            range: (a, b),
                                            span: (c0, c1),
                                        },
                                    );
                                }
                            }
                            if span.source.is_some() {
                                for (a, b) in live_marks.into_iter().flatten() {
                                    if a < b {
                                        mark(
                                            from + local(a),
                                            from + local(b),
                                            Mark::Selection(selection_color),
                                        );
                                    }
                                }
                            }
                        }
                        let color = if fading.contains(&k) {
                            color.alpha(color.a * fade)
                        } else {
                            *color
                        };
                        text.draw(frame, *font, (left + x, top + baseline), color, area);
                    }
                    // 与页面同色的填充属于页面（连线文字的底色、收起的图下沿），背景图同样透出。
                    Item::Fill {
                        rect,
                        color,
                        radius,
                    } => {
                        let mut r = at(rect);
                        if let Some((fold, _)) = code
                            && rect.y <= fold.rect.y
                            && rect.bottom() >= fold.rect.bottom()
                        {
                            r.h += shift;
                        }
                        if *color == background {
                            frame.surface_clipped(r, *radius, *color, area);
                        } else {
                            frame.rect_clipped(r, *radius, *color, area);
                        }
                    }
                    Item::Corners { .. } | Item::Highlight { .. } => {
                        item.draw_background(frame, (left, top), area);
                    }
                    Item::Image {
                        rect,
                        path,
                        at: spot,
                        source_end,
                        title,
                        ..
                    } => {
                        let r = at(rect);
                        if let Some(title) = title {
                            let visible = r.intersect(area);
                            if visible.w > 0.0 && visible.h > 0.0 {
                                app.hits
                                    .markdown_image_titles
                                    .push((visible, title.clone()));
                            }
                        }
                        // 可编辑的预览中，原文可以改写的图片可调整大小。
                        let visible = r.intersect(area);
                        let resize_fits = overlay.is_none() || {
                            let image = ImageAt {
                                rect: r,
                                block: i,
                                item: k,
                            };
                            r.inset(-OUTLINE_GAP, -OUTLINE_GAP).intersect(area)
                                == r.inset(-OUTLINE_GAP, -OUTLINE_GAP)
                                && image
                                    .handle()
                                    .is_none_or(|handle| handle.intersect(area) == handle)
                        };
                        if spot.is_some() && resizable && resize_fits {
                            let image = ImageAt {
                                rect: r,
                                block: i,
                                item: k,
                            };
                            app.hits.markdown_images.push(image);
                        }
                        let scale = frame.scale();
                        let size = ((r.w * scale).round() as u32, (r.h * scale).round() as u32);
                        let drawn = match md.images.get(path) {
                            Some(ImageSlot::Ready { pixels, .. }) => {
                                pixels.iter().find(|px| (px.width, px.height) == size)
                            }
                            _ => None,
                        };
                        match drawn {
                            Some(px) => {
                                frame.pixels((r.x, r.y), px.width, px.height, &px.rgba, area)
                            }
                            None if !matches!(md.images.get(path), Some(ImageSlot::Failed)) => {
                                wanted.push((path.clone(), size));
                            }
                            None => {}
                        }
                        // 图片不占预览文字字符，按原文范围绘制选中态，覆盖层保留图片细节。
                        if let Some((a, b)) = live_selection
                            && let Some((_, start)) = spot
                            && let Some(end) = source_end
                            && let Some(range) = laid.ranges.get(i)
                            && start < end
                            && a < range.start + *end as usize
                            && range.start + (*start as usize) < b
                            && visible.w > 0.0
                            && visible.h > 0.0
                        {
                            frame.rect_clipped(
                                r,
                                0.0,
                                selection_color.alpha(selection_color.a * 0.35),
                                visible,
                            );
                            frame.stroke(
                                &Stroke::rounded_rect(r, 0.0),
                                2.0,
                                selection_color.alpha(selection_color.a * 0.85),
                                visible,
                            );
                        }
                        images.push(path.clone());
                        // 文件与已下载的图片可在独立标签中打开。
                        if visible.w > 0.0
                            && visible.h > 0.0
                            && (md.picture_can_open(path)
                                || matches!(md.images.get(path), Some(ImageSlot::Failed)))
                        {
                            app.hits.markdown_pictures.push((visible, path.clone()));
                            if let Some((_, source)) = spot
                                && let Some(range) = laid.ranges.get(i)
                            {
                                app.hits
                                    .markdown_picture_sources
                                    .push((visible, range.start + *source as usize));
                            }
                        }
                    }
                    Item::Link {
                        rect,
                        url,
                        text,
                        title,
                        ..
                    } => {
                        let r = at(rect).intersect(area);
                        if r.w > 0.0 && r.h > 0.0 {
                            let link = (r, url.to_string(), text.clone(), title.clone());
                            app.hits.markdown_links.push(link);
                        }
                    }
                    Item::Check {
                        rect,
                        checked,
                        source,
                    } => {
                        let r = at(rect);
                        draw_check(frame, p, r, *checked, area);
                        // 可点击范围比框向外扩展一圈，较小的框也易于点中。
                        let hit = r.inset(-3.0, -3.0).intersect(area);
                        if hit.w > 0.0 && hit.h > 0.0 {
                            let start = laid.ranges.get(i).map_or(0, |r| r.start);
                            let at = start.saturating_add(*source as usize);
                            app.hits
                                .markdown_links
                                .push((hit, format!("{TASK}{at}"), None, None));
                        }
                    }
                    Item::Path {
                        strokes,
                        width,
                        color,
                        ..
                    } => {
                        let moved: Vec<Stroke> = strokes
                            .iter()
                            .map(|&s| winc_typeset::shift(s, left, top))
                            .collect();
                        frame.stroke(&moved, *width, *color, area);
                    }
                    Item::Polygon { points, color, .. } => {
                        let moved: Vec<(f32, f32)> =
                            points.iter().map(|&(x, y)| (x + left, y + top)).collect();
                        frame.polygon(&moved, *color, area);
                    }
                    // 所有块绘制完成后再绘制，使其覆盖在上一块的文字之上。
                    // 工具栏贴着表格可见区域的右边，不随内容横向滚动。
                    Item::Table {
                        rect,
                        align: Some(align),
                        ..
                    } if overlay.is_none() => {
                        toolbar = Some((fixed(&strip.unwrap_or(*rect)), *align));
                    }
                    Item::Table { .. } => {}
                    Item::Spot {
                        rect,
                        at: (_, source),
                    } => {
                        let source = laid.ranges[i].start + *source as usize;
                        let selected = selected_rule
                            .as_ref()
                            .is_some_and(|rule| rule.start == source)
                            || live_selection.is_some_and(|(a, b)| a <= source && source < b);
                        if selected
                            && let Some(Item::Fill { rect: line, .. }) =
                                k.checked_sub(1).and_then(|k| block.items.get(k))
                            && line.w == rect.w
                            && line.h < rect.h
                        {
                            // 跨行文字选区也标出分隔线；点击区域的上下留白不参与轮廓。
                            let outline = at(line).inset(0.5, 0.5);
                            if outline.w > 0.0 && outline.h > 0.0 {
                                let strokes = Stroke::rounded_rect(outline, 0.0);
                                frame.stroke(&strokes, 1.0, ColorKey::MarkdownCaret.get(p), area);
                            }
                        }
                    }
                    Item::Code {
                        rect,
                        text,
                        diagram,
                        command,
                        source,
                        fold,
                        ..
                    } => {
                        let mut r = at(rect);
                        if let Some((motion, height)) = code
                            && fold.is_some_and(|(id, _)| id == motion.id)
                        {
                            r.h = height;
                            if motion.folded {
                                draw_closing_rows(frame, motion, r, base, area);
                            }
                        }
                        if *diagram {
                            app.hits.markdown_codes.push(r);
                        } else {
                            let visible = r.intersect(area);
                            if visible.w > 0.0 && visible.h > 0.0 {
                                app.hits.markdown_code_blocks.push(visible);
                            }
                        }
                        let hovered =
                            r.contains(mouse.0, mouse.1) && area.contains(mouse.0, mouse.1);
                        if let Some((id, folded)) = *fold {
                            let button = fold_button(r);
                            let visible = button.intersect(area);
                            if visible.w > 0.0 && visible.h > 0.0 {
                                let hot = visible.contains(mouse.0, mouse.1);
                                code_fold_toggle(frame, p, button, area, folded, hot);
                                let url = format!("{CODE_FOLD}{id:x}");
                                app.hits.markdown_links.push((visible, url, None, None));
                            }
                        }
                        let copied = (copied_code.as_ref())
                            .is_some_and(|copied| std::sync::Arc::ptr_eq(copied, text));
                        // 图可能超出预览区域：按钮排在露出部分的右上角，避开竖向滚动条。
                        let corner = if *diagram {
                            let right = (r.right())
                                .min(area.right())
                                .min(whole.right() - SCROLLBAR_HIT);
                            let y = r.y.max(area.y).min((r.bottom() - 40.0).max(r.y));
                            Rect::new(r.x, y, right - r.x, r.bottom() - y)
                        } else {
                            r
                        };
                        // 刚复制过的代码块，鼠标移开后「已复制」仍留在原处，直到到时收起。
                        if !*diagram || hovered || copied {
                            let button = copy_button(corner);
                            let slot = if copied {
                                copied_pill(frame, p, button, pill_optical, area)
                            } else {
                                button
                            };
                            let copy_visible = slot.intersect(area);
                            let copy_id = if copy_visible.w > 0.0 && copy_visible.h > 0.0 {
                                let id = app.hits.markdown_copies.len();
                                app.hits.markdown_copies.push(text.clone());
                                if !copied {
                                    code_button(frame, p, button, area, icons::copy);
                                }
                                let url = format!("{COPY}{id}");
                                app.hits
                                    .markdown_links
                                    .push((copy_visible, url, None, None));
                                Some(id)
                            } else {
                                None
                            };
                            // 其余按钮从复制按钮起向左依次排开。
                            let mut left = slot.x;
                            // 代码块的复制按钮左侧有「自动换行」切换按钮，点击后记住状态。
                            if !*diagram {
                                let wrap = Rect {
                                    x: left - button.w - 4.0,
                                    ..button
                                };
                                code_toggle_button(
                                    frame,
                                    p,
                                    wrap,
                                    area,
                                    !app.state.markdown_code_nowrap,
                                    icons::code_wrap,
                                );
                                app.hits.markdown_links.push((
                                    wrap,
                                    CODE_WRAP.to_owned(),
                                    None,
                                    None,
                                ));
                                left = wrap.x;
                            }
                            // 图的复制按钮左侧另有全屏查看按钮。
                            if *diagram {
                                let expand = Rect {
                                    x: left - button.w - 4.0,
                                    ..button
                                };
                                let visible = expand.intersect(area);
                                if visible.w > 0.0 && visible.h > 0.0 {
                                    code_button(frame, p, expand, area, icons::expand);
                                    let url = EXPAND.to_owned();
                                    app.hits.markdown_links.push((visible, url, None, None));
                                    app.hits.markdown_expand = Some(text.clone());
                                }
                                left = expand.x;
                            }
                            // shell 等命令的复制按钮左侧另有「在终端中运行」按钮。
                            if *command && runnable {
                                let run = Rect {
                                    x: left - button.w - 4.0,
                                    ..button
                                };
                                let visible = run.intersect(area);
                                if visible.w > 0.0 && visible.h > 0.0 {
                                    let id = copy_id.unwrap_or_else(|| {
                                        let id = app.hits.markdown_copies.len();
                                        app.hits.markdown_copies.push(text.clone());
                                        id
                                    });
                                    code_button(frame, p, run, area, icons::play);
                                    let url = format!("{RUN}{id}");
                                    app.hits.markdown_links.push((visible, url, None, None));
                                }
                                left = run.x;
                            }
                            // 语言选择与复制、运行按钮共用顶部工具行，保留本块实际的绘制裁剪区域。
                            if editable
                                && !*diagram
                                && let Some(source) = source
                                && copy_visible.h > 0.0
                            {
                                let start = laid.ranges.get(i).map_or(0, |r| r.start);
                                let at = start + *source as usize;
                                languages.push((r, button, left, area, at));
                            }
                        }
                    }
                }
            }
            // 等文字和选区都已画完再描边。诊断也按最终提交的轮廓计数。
            for (rect, clip) in outlines.drain() {
                draw_outline(frame, rect, clip);
            }
        });
        if let Some(head) = overlay {
            let line = Rect::new(head.rect.x, head.rect.bottom() - 1.0, head.rect.w, 1.0);
            let border = ColorKey::MarkdownTableLine
                .override_color(p)
                .unwrap_or(p.border);
            frame.rect_clipped(line, 0.0, border, head.rect);
            if let Some(s) = block.scroller_of(head.item) {
                let scroller = &block.scrolls[s];
                let strip = Rect::new(
                    head.rect.x,
                    head.rect.y,
                    head.rect.w,
                    head.rect.h + winc_typeset::SCROLL_BAR_ROOM,
                );
                draw_table_fades(
                    wallpaper,
                    frame,
                    p,
                    scroller,
                    strip,
                    laid.hscroll_of(i, s),
                    head.rect,
                );
            }
        } else {
            for (s, scroller) in block.scrolls.iter().enumerate() {
                bars.push((i, s, fixed(&scroller.rect), laid.hscroll_of(i, s)));
            }
        }
    }
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewBody);
    }
    if search_preview {
        let end = (laid.chars, laid.chars);
        if search.matches_in(end.0, end.1).contains(&end) && laid.has_trailing_empty_line() {
            let color = if current_match == Some(end) {
                current_match_color
            } else {
                match_color
            };
            let rect = Rect::new(left, origin_y + laid.height, 2.0, app.fonts.line_height);
            frame.rect_clipped(rect, 2.0, color, body);
            if current_match == Some(end) {
                draw_outline(frame, rect, body);
            }
        }
    }
    // 显示滚动条的表格：鼠标所在的表格，其次是最近一次横向滚动的表格。
    let mut chosen = None;
    for &(i, s, strip, off) in &bars {
        let scroller = &laid.blocks[i].block.scrolls[s];
        if scroller.bg.is_none() {
            draw_table_fades(wallpaper, frame, p, scroller, strip, off, body);
        }
        let bar = TableBar {
            key: (i, s),
            track: strip.intersect(body),
            content: scroller.content,
        };
        if strip.contains(mouse.0, mouse.1) {
            chosen = Some((bar, off, true));
        } else if chosen.is_none() && md.last_table == Some((i, s)) {
            chosen = Some((bar, off, false));
        }
    }
    let small = app.fonts.ui_small;
    resize::draw_image_resize(md, &app.hits.markdown_images, p, small, frame, area);
    // 跳转到的标题、脚注或脚注引用铺一层强调色的底色，慢慢淡出（同标题列表点过的标题）。
    if let Some(((y, h), clock)) = md.anchor_flash {
        let alpha = 0.14 * (1.0 - clock.linear());
        let band = Rect::new(left, origin_y + y, key.width, h);
        frame.rect_clipped(
            band,
            TOC_FLASH_RADIUS,
            p.accent.alpha(p.accent.a * alpha),
            body,
        );
    }
    if let Some((table, align)) = toolbar {
        let tool_area = sticky.as_ref().map_or(area, |head| {
            let y = head.rect.bottom() + 4.0;
            Rect::new(area.x, y, area.w, (area.bottom() - y).max(0.0))
        });
        table_toolbar(
            frame,
            p,
            table,
            align,
            tool_area,
            mouse,
            pill_optical,
            &mut app.hits.markdown_links,
        );
    }
    // 画在标题的折叠箭头之后（见 `draw_heading_folds`）。
    let displayed = |point: Point| {
        let shift = sticky
            .as_ref()
            .map_or(0.0, |head| head.caret_shift(point, left, area.y - scroll));
        (point.0, point.1 + shift, point.2)
    };
    let caret_bar = caret
        .map(displayed)
        .map(|(_, y, h)| caret_bar(&laid, (y, h), area.y - scroll));
    // 正文中的组字已排入所在的行：光标绘制在其中输入法的光标处，没有光标时不绘制。
    let inline = laid.blocks.iter().any(|entry| entry.block.preedit);
    let composing = composing.filter(|_| inline);
    // 光标的绘制位置：找不到时（空文档、光标在第一块之前）位于内容左上角。
    // 滑动过程中随所在的块移动。
    let live_point = live_caret
        .filter(|_| selected_rule.is_none())
        .and_then(|source| {
            let in_preedit =
                composing.and_then(|(k, count)| preedit_point(&laid, source, k, count));
            let (x, y, h) = in_preedit
                .or_else(|| laid.caret_point(source))
                .or_else(|| {
                    laid.ranges
                        .first()
                        .is_none_or(|r| source < r.start)
                        .then_some((0., pad, (key.base * 0.85 * 1.4).round()))
                })?;
            let shift = motion.as_ref().map_or(0.0, |m| {
                let Some(b) = laid
                    .ranges
                    .iter()
                    .rposition(|r| r.start <= source && source <= r.end)
                else {
                    return 0.0;
                };
                // 光标位于刚显示原文的块的渲染结果中时，加上渲染结果的偏移。
                let below = laid.blocks[b]
                    .block
                    .preview
                    .map(|(_, top)| top + laid.tops[b] + pad);
                let inner = m
                    .inner(b)
                    .filter(|_| below.is_some_and(|top| y + h / 2.0 >= top));
                m.offset(b) + inner.map_or(0.0, |(_, d)| d)
            });
            let pinned = sticky.as_ref().map_or(0.0, |head| {
                head.caret_shift((x, y, h), left, area.y - scroll)
            });
            let point = (x, y + if pinned != 0.0 { pinned } else { shift }, h);
            // 段落之后的空行上组字使用正文的字体，不沿用上方标题的字体。
            let body = Font::new(PROSE_FONT, key.base);
            let font = match blank {
                true => Some(body),
                false => font_at(&laid, source),
            };
            let shape = match inline {
                true => Composing::Inline(in_preedit.is_some()),
                false => Composing::Over(font),
            };
            Some((point, shape, pinned != 0.0))
        });
    md.layout = Some(laid);
    md.motion = motion;
    app.finish_rendered_find_inset();
    if trace_outlines {
        app.trace_find_outlines(current_match, outline_counts, first_outline);
    }
    for (code, slot, left, clip, at) in languages {
        let Some(lang) = app.code_language_at(at) else {
            continue;
        };
        let name = match winc_syntax::fence(&lang) {
            Some(known) => known.name,
            None if lang.is_empty() => winc_syntax::detect("").name,
            None => &lang,
        };
        let clips = match sticky.as_ref() {
            Some(head) => table::uncovered(clip, head.rect),
            None => vec![clip],
        };
        for clip in clips {
            if let Some(chip) =
                language_button(frame, p, code, slot, left - 4.0, name, pill_optical, clip)
            {
                let url = format!("{CODE_LANGUAGE}{at}");
                app.hits.markdown_links.push((chip, url, None, None));
            }
        }
    }
    // 与源代码的光标相同，只在编辑区持有焦点时绘制；焦点在终端、查找条等处时不显示，
    // 也不占用输入法候选窗的位置。
    if let Some(((x, y, h), shape, pinned)) = live_point.filter(|_| app.focus == Focus::Editor) {
        let (x, y) = (left + x, area.y - scroll + y);
        let clip = table::caret_clip(area, sticky.as_ref(), x, pinned);
        let target = Rect::new(x, y, 2.0, h);
        let visible = target.intersect(clip);
        let animated = (owns_caret
            && app.smooth_caret() != winc_config::SmoothCaret::Off
            && app.preedit_at(Focus::Editor).is_empty()
            && app.preview.markdown.motion.is_none()
            && app.preview.markdown.drag.session.is_none()
            && app.preview.markdown.drag.press.is_none()
            && app.vim_caret().is_none()
            && selection.is_none()
            && visible.w > 0.0
            && visible.h > 0.0)
            .then(|| app.editor.active())
            .flatten()
            .filter(|doc| doc.selection.is_empty() && doc.extra_selections().is_empty())
            .map(|doc| {
                CaretTarget::preview(
                    doc.id,
                    doc.selection.head,
                    target,
                    app.preview_caret_scrolls(),
                )
            });
        let painted = match animated {
            Some(target) => app.advance_caret(target),
            None => {
                if owns_caret {
                    app.caret_hidden();
                }
                target
            }
        };
        // 动画只改变竖线的绘制位置；候选框始终对齐当前输入位置，不追逐动画。
        let modal = app
            .vim_caret()
            .filter(|_| app.preedit_at(Focus::Editor).is_empty());
        app.ime.cursor = modal
            .and_then(|(pos, modal)| {
                vim_caret::draw(app, frame, (left, area.y - scroll), pos, modal, clip)
            })
            .or_else(|| {
                Some(draw_live_caret(
                    app,
                    frame,
                    (x, y, h),
                    (painted.x, painted.y, painted.h),
                    shape,
                    clip,
                ))
            });
    } else if owns_caret {
        app.caret_hidden();
        if selected_rule.is_some() {
            app.ime.cursor = None;
        }
    }
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewControls);
    }
    let missing: Vec<_> = wanted.iter().map(|(path, _)| path.clone()).collect();
    for (path, size) in wanted {
        app.request_markdown_pixels(&path, size);
    }
    app.release_markdown_images(&images, &missing);
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewImages);
    }
    draw_table_scrollbar(app, frame, chosen, area);
    let (number_skips, covered) = draw_heading_folds(app, frame, area, caret_bar);
    draw_source_numbers(app, frame, area, &number_skips);
    if let Some(bar) = caret_bar.filter(|bar| {
        !covered
            && sticky.as_ref().is_none_or(|head| {
                let cut = bar.intersect(head.rect);
                cut.w <= 0.0 || cut.h <= 0.0
            })
    }) {
        frame.rect_clipped(bar, 1.0, p.accent.alpha(0.7), body);
    }
    // 分栏时在预览的文字中同一位置画出编辑区的光标，与编辑区的光标一同闪烁。
    if let Some(point) = mirrored.filter(|_| app.blink.visible) {
        let (x, y, h) = displayed(point);
        let pinned = y != point.1;
        let bar = Rect::new(left + x - 1.0, area.y - scroll + y + 1.0, 2.0, h - 2.0);
        let clip = table::caret_clip(body, sticky.as_ref(), left + x, pinned);
        crate::view::editor::caret_stroke(frame, bar, ColorKey::MarkdownCaret.get(p), clip);
    }
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewDecorations);
    }
    draw_broken_links(app, frame, area);
    drag_view::draw(app, frame, area);
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewLinks);
    }
    if let Some(trace) = &mut trace
        && app.markdown_toc_on()
    {
        trace.add_count(Counter::TocEnabled, 1);
    }
    draw_toc(app, frame, area, body, horizontal_pad.max(pad));
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewToc);
    }
    minimap::draw(app, frame);
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewMinimap);
    }

    // 滚动条位于整块预览最右侧；缩略图独立占一列，不改变正文排版宽度。
    let owner = app.editor.active().map_or(0, |doc| doc.id.0);
    let content = app.preview.markdown.height;
    let track = app.layout.markdown_scrollbar(area);
    if let Some(rows) = app.markdown_find_marks() {
        use winc_layout::{MARK_LANE, Ruler};
        let ruler = Ruler::new(area, content.round() as usize);
        ruler.runs(frame, MARK_LANE, rows.iter().copied(), p.search_ruler);
    }
    crate::view::draw_scrollbar(
        app,
        frame,
        ScrollArea::Markdown,
        owner,
        track,
        scroll,
        content,
    );
    if let Some(trace) = &mut trace {
        trace.mark(Phase::PreviewScrollbar);
    }
    if let Some(trace) = trace
        && let Some(diagnostics) = app.preview.markdown.diagnostics.as_mut()
    {
        diagnostics.record_phases(trace);
    }
}

/// 表格被裁掉的一侧渐隐的宽度（逻辑像素），与标签栏两端的渐隐（`TAB_FADE`）相同。
const TABLE_FADE: f32 = 24.0;

/// mermaid 图的高度上限占预览区高度的比例。
const TALL_SHARE: f32 = 0.66;
/// mermaid 图高度上限的最小值（逻辑像素）。
const TALL_MIN: f32 = 320.0;

/// 正文为固定标题列表保留的原有间距；标题等级标记不扩大正文推让距离。
const FOLD_ROOM: f32 = 12.0;

/// 标题等级标记的最大字号（逻辑像素）。
const HEADING_LEVEL_SIZE: f32 = 10.0;

/// 标题折叠箭头的大小（逻辑像素）。
const ARROW: f32 = 8.0;

/// 标题指示条左边离预览区域左边至少的距离（逻辑像素）。
const TOC_X: f32 = 10.0;
/// 标题指示条右端（当前所在一节那一条的右端）离正文左边的距离（逻辑像素）：指示条靠着正文，
/// 随正文居中的位置移动。
const TOC_GAP: f32 = 36.0;
/// 指示条中一条的长度（逻辑像素）；当前所在的一节为 [`TOC_CURRENT`]。
const TOC_DASH: f32 = 10.0;
/// 指示条中当前所在一节那一条的长度（逻辑像素）：比其他各条长，一眼看出读到哪里。
const TOC_CURRENT: f32 = 14.0;
/// 画标题指示条所需的最小左侧留白（逻辑像素）：指示条右边与正文之间至少留 20，
/// 正文为指示条右移时两者也不显得相连。
const TOC_ROOM: f32 = TOC_X + TOC_CURRENT + 20.0;
/// 指示条中相邻两条的间距（逻辑像素）；标题过多时缩小，见 [`draw_toc`]。
const TOC_STEP: f32 = 8.0;
/// 指示条中一条的粗细（逻辑像素）；当前所在的一节再粗 1。
const TOC_BAR: f32 = 1.5;
/// 鼠标不在指示条上时，当前所在一节以外的各条的不透明度（0–1）。
///
/// 取自调参：指示条在正文旁不抢眼，仍看得出各节的位置；鼠标移入后过渡到 1。
const TOC_REST: f32 = 0.5;
/// 标题列表一行的高度（逻辑像素）：紧凑显示，长文可在一屏内看到更多标题。
const TOC_ROW: f32 = 20.0;
/// 点过的标题在正文里铺的底色的圆角半径（逻辑像素）：底色与正文同宽，圆角取小，比列表行的
/// 圆角（`RADIUS_ROW`）小，整行看起来不像一个按钮。
const TOC_FLASH_RADIUS: f32 = 3.0;
/// 标题列表的内边距（逻辑像素）：行的底色离卡片边缘的距离。
const TOC_PAD: f32 = 4.0;
/// 标题列表里每深一级标题，文字缩进的宽度（逻辑像素）。
const TOC_INDENT: f32 = 12.0;
/// 标题列表右上角图钉按钮的宽度（逻辑像素）：与一行同高的方块，第一行的标题让出这一段。
const TOC_PIN: f32 = TOC_ROW;
/// 钉住的标题列表最窄的宽度（逻辑像素）：放得下横线、图钉和约六个汉字；左侧留白比它还窄时
/// 收成指示条。
pub(crate) const TOC_PINNED_MIN: f32 = 140.0;
/// 钉住的标题列表拖动调宽的上限（逻辑像素）。
pub(crate) const TOC_PINNED_MAX: f32 = 420.0;

/// 展开的标题列表的最小和最大宽度（逻辑像素）；超出最大宽度的标题文字被省略。
const TOC_WIDTHS: (f32, f32) = (180.0, 320.0);
/// 正文为钉住的标题列表让出的列宽（逻辑像素），等于列表的最小宽度。取固定值，
/// 使正文的位置不随标题长短变化；留白更宽时列表可以更宽，至多为 [`TOC_WIDTHS`] 的上限。
const TOC_PINNED_COLUMN: f32 = TOC_WIDTHS.0;
/// 钉住的标题列表距预览区域左边的留白（逻辑像素）。
const TOC_PINNED_LEFT: f32 = 4.0;
/// 钉住的标题列表右边缘（分隔线）与正文/行号之间的留白（逻辑像素）：为标题折叠箭头和正文留出呼吸空间。
const TOC_PINNED_GAP: f32 = 24.0;
/// 钉住的标题列表两侧间距之和（逻辑像素），与 [`draw_toc`] 的布局一致。
const TOC_PINNED_EDGE: f32 = TOC_PINNED_LEFT + TOC_PINNED_GAP;
/// 让出一列后正文的最小宽度（逻辑像素），等于区域宽 600 逻辑像素、使用窄留白时的正文宽度；
/// 不足时不让出，列表显示为指示条。
const TOC_PINNED_BODY: f32 = 600.0 - 2.0 * PAD_NARROW;

/// 文档是否有标题列表：至少两个文字不为空的标题，与 [`draw_toc`] 的条件相同。
fn has_outline(parsed: &winc_preview::markdown::Markdown) -> bool {
    let titled = |block: &winc_preview::markdown::Block| match block {
        winc_preview::markdown::Block::Heading(_, inline) => heading_has_text(&inline.text),
        _ => false,
    };
    parsed
        .blocks
        .iter()
        .filter(|block| titled(block))
        .take(2)
        .count()
        == 2
}

/// 标题指示条和列表里一条横线的颜色与粗细：已经读过的各节用次要色，当前所在的一节用强调色并
/// 加粗，还没读到的用更淡的颜色，像阅读进度。
fn toc_dash(p: &Palette, i: usize, current: Option<usize>) -> (Color, f32) {
    match current {
        Some(c) if i == c => (p.accent, TOC_BAR + 1.0),
        Some(c) if i < c => (p.text_muted, TOC_BAR),
        _ => (p.text_dim, TOC_BAR),
    }
}

/// 在预览左侧的留白中绘制标题指示条：每个标题一条横线，颜色表示阅读进度（见 [`toc_dash`]）。
///
/// 鼠标停留满 `TOC_HOVER_DELAY` 后标题列表在指示条处展开，点击一项滚动到该标题；
/// 图钉使列表在正文左侧保持展开，放不下时仍显示为指示条（见 [`draw`]）。标题少于两个时不绘制。
/// 可点击的区域写入 `app.hits.markdown_toc`。
fn draw_toc(app: &mut App, frame: &mut Frame<'_>, area: Rect, body: Rect, indicator_pad: f32) {
    app.preview.markdown.toc_current = None;
    if !app.markdown_toc_on() {
        return;
    }
    // 为标题编号时列表中的标题文字前加上编号。
    let serial = app.preview.markdown.parse_serial;
    let labels = (app.markdown_numbers_on())
        .then(|| app.preview.markdown.parsed.clone())
        .flatten()
        .map(|parsed| app.heading_numbers(&parsed, serial));
    let (Some(parsed), Some(laid)) = (
        app.preview.markdown.parsed.clone(),
        app.preview.markdown.layout.as_ref(),
    ) else {
        return;
    };
    if laid.left - area.x < TOC_ROOM {
        return;
    }
    // 各标题：（级别，显示文字，所在顶层块的上边缘，块高，块序号）。未编号时借用文字，
    // 收起的指示条无需清洗全部标题；展开时只清洗测宽和实际绘制所需的标题。
    let headings: Vec<(u8, std::borrow::Cow<'_, str>, f32, f32, usize)> = parsed
        .blocks
        .iter()
        .zip(laid.tops.iter().zip(&laid.blocks))
        .enumerate()
        .filter_map(|(i, (block, (&top, entry)))| match block {
            winc_preview::markdown::Block::Heading(level, inline) => {
                let title = match labels.as_ref().and_then(|n| n.heading(i)) {
                    Some(number) => {
                        let title = heading_title(&inline.text);
                        if title.is_empty() {
                            std::borrow::Cow::Borrowed(inline.text.as_str())
                        } else {
                            std::borrow::Cow::Owned(format!("{number} {title}"))
                        }
                    }
                    None => std::borrow::Cow::Borrowed(inline.text.as_str()),
                };
                Some((*level, title, top, entry.block.height, i))
            }
            _ => None,
        })
        .filter(|(_, title, ..)| heading_has_text(title.as_ref()))
        .collect();
    if headings.len() < 2 {
        return;
    }
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &palette;
    let scroll = app.preview.markdown.scroll();
    let max = (app.preview.markdown.height - area.h).max(0.0);
    let vertical_padding = laid.pad + laid.bottom_pad;
    // 当前所在的一节：顶边已经滚到预览顶上（或以上）的最后一个标题。滚到底时，文末几个标题
    // 滚不到顶上，取屏幕里看得到的最后一个；在标题列表里点过、之后没有再滚动时，取点的那一个。
    let picked = app
        .preview
        .markdown
        .toc_picked
        .filter(|&(i, at)| i < headings.len() && (at - scroll).abs() < 0.5)
        .map(|(i, _)| i);
    if picked.is_none() {
        app.preview.markdown.toc_picked = None;
    }
    let current = picked.or_else(|| {
        if max > 0.0 && scroll >= max - 0.5 {
            headings
                .iter()
                .rposition(|h| h.2 < scroll + area.h - vertical_padding)
        } else {
            headings.iter().rposition(|h| h.2 <= scroll + 1.0)
        }
    });
    let top_level = headings.iter().map(|h| h.0).min().unwrap_or(1);
    let depth = |level: u8| f32::from(level.saturating_sub(top_level).min(3));

    // 标题很多时缩小间距，放不下的部分不画。
    let room = (area.h - indicator_pad - laid.bottom_pad).max(0.0);
    let step = (room / headings.len() as f32).clamp(TOC_BAR + 2.0, TOC_STEP);
    let shown = ((room / step).floor() as usize).min(headings.len());
    // 把手向左偏出预留槽位，指示条再向左让出把手左偏距离的 2 倍，窄窗口中不与把手、折叠箭头
    // 重叠。
    let handle_room = if drag::shows_handles(app) {
        2.0 * drag::HANDLE_LEFT_OFFSET
    } else {
        0.0
    };
    let x0 = (laid.left - TOC_GAP - TOC_CURRENT - handle_room).max(area.x + TOC_X);
    // 指示条保留独立间距，让展开的目录卡片在预览边界内仍与原横线对齐。
    let y0 = area.y + indicator_pad;
    let left = laid.left;
    let width = laid.key.width;

    // 点过的标题在正文里铺一层强调色的底色，慢慢淡出。底色与正文同宽，左右与表格、代码块的
    // 边缘对齐。
    if let Some((i, clock)) = app.preview.markdown.toc_flash
        && let Some(&(_, _, top, height, _)) = headings.get(i)
    {
        let alpha = 0.14 * (1.0 - clock.linear());
        let band = Rect::new(left, area.y + laid.pad - scroll + top, width, height);
        frame.rect_clipped(
            band,
            TOC_FLASH_RADIUS,
            p.accent.alpha(p.accent.a * alpha),
            body,
        );
    }
    let size = app.fonts.ui;
    // 行里的横线离卡片左边的距离；鼠标停留展开时与指示条在同一列。
    let inner = TOC_PAD + 8.0;
    // 停留满 `TOC_HOVER_DELAY` 后展开；鼠标移过指示条时不展开。
    let rested = (app.preview.markdown.toc_rest)
        .is_some_and(|since| since.elapsed() >= crate::theme::TOC_HOVER_DELAY);
    let on_bar = app.scrollbar_active(crate::layout::Scrollbar::MarkdownToc);
    let hovered = rested && (on_bar || matches!(app.pointer.hover, Hover::MarkdownToc(_)));
    let pinned = app.state.markdown_toc_pinned;
    // 收起过渡中的列表仍然绘制，展开程度从 1 降到 0。
    let closing = (app.preview.markdown.toc_close).map(|clock| 1.0 - clock.progress());
    // 钉住的列表靠着正文放在左侧留白里，右边为标题折叠列留出位置，留白不够时变窄（标题省略）；窄于
    // [`TOC_PINNED_MIN`] 时收成指示条，不遮住正文。鼠标停留展开时卡片在指示条处展开、遮住指示条，
    // 不超出预览的左边，钉住的列表与正文始终保留间距。
    let fold_column = heading_fold_column(left, area);
    let edge = fold_column.x;
    let room = (edge - (area.x + 4.0)).max(0.0);
    // 正文过渡期间按过渡结束后的位置判断能否容纳列表；取消钉住时按过渡开始前的位置。
    let fits_at = |left: f32| heading_fold_column(left, area).x - (area.x + 4.0) >= TOC_PINNED_MIN;
    let fits = fits_at(app.preview.markdown.toc_left);
    let fitted = app.preview.markdown.toc_slide.is_some_and(fits_at);
    let stays = pinned && fits;
    // 钉住但放不下时只画指示条，也不需要为隐藏的列表量标题宽度。
    let open = hovered || stays || closing.is_some();
    let natural = open.then(|| {
        let widths = headings.iter().map(|(level, title, ..)| {
            let title = heading_title(title.as_ref());
            depth(*level) * TOC_INDENT + frame.measure(Font::ui(size), &title)
        });
        app.markdown_toc_width().filter(|_| stays).map_or_else(
            || toc_natural_width(widths, inner),
            |w| w.clamp(TOC_PINNED_MIN, TOC_PINNED_MAX),
        )
    });
    // 钉住的程度：0 是鼠标停留展开的样子（卡片盖在指示条上），1 是钉住常驻的样子（靠着正文、
    // 没有卡片的底色和边框）。钉住、取消钉住时在两者之间过渡。
    let pinning = match app.preview.markdown.toc_pin {
        Some((to, clock)) if fits || (!to && fitted) => {
            let t = clock.progress();
            if to { t } else { 1.0 - t }
        }
        _ => f32::from(u8::from(stays)),
    };
    let hover_x = (x0 - inner).max(area.x + 4.0);
    let x = hover_x + (edge - natural.unwrap_or(0.0).min(room) - hover_x) * pinning;
    let dash_x = (x0 - hover_x) + (inner - (x0 - hover_x)) * pinning;
    let text_x = dash_x + TOC_DASH + 10.0;
    let card_w = natural.map(|w| {
        let floating = w.min(area.right() - 16.0 - hover_x);
        floating + (w.min(room) - floating) * pinning
    });
    // 列表展开着时，指示条的各条由列表里的横线接替（从原位滑到各行），这里不再画。
    if !open {
        app.preview.markdown.toc_top = None;
        app.preview.markdown.toc_list = Default::default();
    }
    let bar_y = |i: usize| y0 + i as f32 * step + TOC_BAR / 2.0;
    // 鼠标移入指示条时各条加深，提示可以展开标题列表；当前所在的一节始终用强调色。
    let lit = match app.preview.markdown.toc_glow {
        Some((true, clock)) => clock.progress(),
        Some((false, clock)) => 1.0 - clock.progress(),
        None => f32::from(u8::from(app.preview.markdown.toc_rest.is_some())),
    };
    let opacity = TOC_REST + (1.0 - TOC_REST) * lit;
    let bars_clip = Rect::new(area.x, area.y, (edge - area.x).max(0.0), area.h);
    for i in (0..shown).filter(|_| !open) {
        let (color, thick) = toc_dash(p, i, current);
        let color = match current == Some(i) {
            true => color,
            false => color.alpha(color.a * opacity),
        };
        let len = if current == Some(i) {
            TOC_CURRENT
        } else {
            TOC_DASH
        };
        let y = y0 + i as f32 * step + (TOC_BAR - thick) / 2.0;
        frame.rect_clipped(Rect::new(x0, y, len, thick), thick / 2.0, color, bars_clip);
    }
    let bars_h = (shown.max(1) - 1) as f32 * step + TOC_BAR;
    let bars =
        Rect::new(x0 - 8.0, y0 - 8.0, TOC_CURRENT + 16.0, bars_h + 16.0).intersect(bars_clip);

    let mut hits = std::mem::take(&mut app.hits.markdown_toc);
    hits.clear();
    if let Some(w) = card_w.filter(|_| open) {
        let fit = ((area.h - 16.0 - TOC_PAD * 2.0) / TOC_ROW).floor().max(1.0) as usize;
        let rows = headings.len().min(fit);
        // 标题超过可显示的行数时，列出当前所在一节附近的一段，可按行滚动。
        let natural = current
            .unwrap_or(0)
            .saturating_sub(rows / 2)
            .min(headings.len() - rows);
        let list = &mut app.preview.markdown.toc_list;
        let start = list.start(natural, current, (rows, headings.len()));
        let h = rows as f32 * TOC_ROW + TOC_PAD * 2.0;
        // 列表展开时，当前所在一节那一行的横线落在指示条里同一条的位置上，其余各行向上下展开，
        // 横线看起来没有移动；没有当前所在的一节时以第一行对齐第一条。超出预览时再挪进来。
        let anchor = current
            .filter(|&c| c < shown && (start..start + rows).contains(&c))
            .unwrap_or(start);
        let bar_mid = bar_y(anchor.min(shown.saturating_sub(1)));
        let row_mid = TOC_PAD + (anchor - start) as f32 * TOC_ROW + TOC_ROW / 2.0;
        let fit_in = |y: f32| y.min(area.bottom() - 8.0 - h).max(area.y + 8.0);
        // 悬停展开的列表位置在展开时确定，滚动预览时不变；钉住的列表首行对齐指示条的第一条。
        // 二者之间按钉住的程度过渡。
        let floating = app.preview.markdown.toc_top;
        let floating = floating.map_or(bar_mid - row_mid, |top| area.y + top);
        if !stays {
            app.preview.markdown.toc_top = Some(fit_in(floating) - area.y);
        }
        let docked = bar_y(0) - (TOC_PAD + TOC_ROW / 2.0);
        let y = fit_in(floating + (docked - floating) * pinning);
        let card = Rect::new(x, y, w.max(0.0), h);
        app.preview.markdown.toc_list.card = card;
        app.preview.markdown.toc_list.row = TOC_ROW;
        // 展开时卡片从指示条处展开并淡入，各行的横线从指示条中对应的位置移到所在的行；收起时相反。
        // 钉住的列表始终显示，不参与悬停展开。
        let progress = match (stays, hovered, closing) {
            (true, ..) => 1.0,
            (false, false, Some(left)) => left,
            _ => app.preview.markdown.toc_fade.map_or(1.0, |c| c.progress()),
        };
        // 过渡期间按展开程度裁剪卡片：从指示条所在的位置扩展到整张卡片。
        let grow = |from: f32, to: f32| from + (to - from) * progress;
        let seed = bars.intersect(card);
        let reveal = Rect::new(
            grow(seed.x, card.x),
            grow(seed.y, card.y),
            grow(seed.w, card.w),
            grow(seed.h, card.h),
        );
        // 收起中的列表不再响应鼠标。
        let live = hovered || stays;
        let mut dashes = Vec::with_capacity(rows);
        frame.with_opacity(progress, |frame| {
            // 钉住后列表与预览融为一体：卡片的底色、边框和阴影随钉住的程度淡出。
            frame.with_opacity(1.0 - pinning, |frame| {
                crate::view::draw_card(frame, p, reveal, crate::theme::RADIUS_POPUP, p.popup_bg);
            });
            for (n, i) in (start..start + rows).enumerate() {
                let (level, title, ..) = &headings[i];
                let band = Rect::new(
                    card.x + TOC_PAD,
                    card.y + TOC_PAD + n as f32 * TOC_ROW,
                    card.w - TOC_PAD * 2.0,
                    TOC_ROW,
                );
                if app.pointer.hover == Hover::MarkdownToc(TocTarget::Heading(i)) {
                    frame.rect_clipped(band, crate::theme::RADIUS_ROW, p.hover, reveal);
                }
                let row_mid = band.y + band.h / 2.0;
                let from = if i < shown { bar_y(i) } else { row_mid };
                dashes.push((i, from + (row_mid - from) * progress));
                let tx = card.x + text_x + depth(*level) * TOC_INDENT;
                // 第一行的右端是图钉按钮。
                let pin_room = if n == 0 { TOC_PIN } else { 0.0 };
                let room = (band.right() - 8.0 - pin_room - tx).max(0.0);
                let title = heading_title(title.as_ref());
                let title = crate::view::ellipsize(frame, &title, size, room);
                // 当前所在一节的标题加粗显示。
                let font = if current == Some(i) {
                    Font::ui(size).bold()
                } else {
                    Font::ui(size)
                };
                let baseline = crate::view::ui_baseline(app, band, size);
                frame.text(font, (tx, baseline), &title, p.text, reveal);
                if live {
                    hits.push((band, TocTarget::Heading(i)));
                }
            }
            // 图钉按钮盖在第一行的右端：命中时取先记下的一项，按钮排在各行之前。
            let pin = Rect::new(
                card.right() - TOC_PAD - TOC_PIN,
                card.y + TOC_PAD,
                TOC_PIN,
                TOC_ROW,
            );
            let pin_hovered = app.pointer.hover == Hover::MarkdownToc(TocTarget::Pin);
            if pin_hovered {
                frame.rect_clipped(pin, crate::theme::RADIUS_ROW, p.hover, reveal);
            }
            let color = match (pinned, pin_hovered) {
                (true, _) => p.accent,
                (false, true) => p.text,
                (false, false) => p.text_dim,
            };
            let center = (pin.x + pin.w / 2.0, pin.y + pin.h / 2.0);
            crate::icons::pin(frame, center, color, reveal);
            if live {
                hits.insert(0, (pin, TocTarget::Pin));
            }
        });
        // 标题没有全部列出时带滚动条。
        let track = Rect::new(card.x, card.y + TOC_PAD, card.w, rows as f32 * TOC_ROW);
        app.preview.markdown.toc_list.track = track;
        if let Some((scroll, content)) = app.preview.markdown.toc_list.scrollbar().filter(|_| live)
        {
            let owner = app.editor.active().map_or(0, |doc| doc.id.0);
            let area = ScrollArea::MarkdownToc;
            crate::view::draw_scrollbar(app, frame, area, owner, track, scroll, content);
        }
        // 横线不随卡片淡入，始终不透明：展开的第一帧与指示条完全重合。
        for (i, mid) in dashes {
            let (color, thick) = toc_dash(p, i, current);
            let len = if current == Some(i) {
                TOC_CURRENT
            } else {
                TOC_DASH
            };
            let dash = Rect::new(card.x + dash_x, mid - thick / 2.0, len, thick);
            frame.rect_clipped(dash, thick / 2.0, color, area);
        }
        // 卡片的内边距也算在内：鼠标经过行与行之外的地方时列表不收起。
        if stays && pinning >= 1.0 {
            let dragging = app.dragging_markdown_toc();
            let div_hover = app.pointer.hover == Hover::MarkdownToc(TocTarget::Divider);
            let (line_w, line_color) = if dragging {
                (2.0, p.accent.alpha(0.75))
            } else if div_hover {
                (1.5, p.accent.alpha(0.55))
            } else {
                (1.0, p.border.alpha(0.45))
            };
            let line_x = (card.right() - line_w / 2.0).round();
            frame.rect_clipped(
                Rect::new(line_x, area.y, line_w, area.h),
                0.0,
                line_color,
                area,
            );
            hits.push((
                Rect::new(card.right() - 4.0, area.y, 8.0, area.h),
                TocTarget::Divider,
            ));
        }
        // 卡片的内边距也算在内：鼠标经过行与行之外的地方时列表不收起。
        if live {
            hits.push((card, TocTarget::Bars));
        }
    }
    hits.push((bars, TocTarget::Bars));
    app.hits.markdown_toc = hits;
    // 同帧可能绘制多个窗格：清空后填入本次结果，仍与原来的赋值一样覆盖旧命中。
    app.hits.markdown_toc_tops.clear();
    app.hits
        .markdown_toc_tops
        .extend(headings.iter().map(|h| h.2));
    app.hits.markdown_toc_blocks.clear();
    app.hits
        .markdown_toc_blocks
        .extend(headings.iter().map(|h| h.4));
    app.preview.markdown.toc_current = current;
}

/// 标题列表的自然宽度达到上限后不再测量剩余标题；最终宽度与测量全部标题相同。
fn toc_natural_width(widths: impl IntoIterator<Item = f32>, inner: f32) -> f32 {
    let card = |width: f32| {
        (width + inner + TOC_DASH + 10.0 + 8.0 + TOC_PAD).clamp(TOC_WIDTHS.0, TOC_WIDTHS.1)
    };
    let mut widest = 0.0_f32;
    for width in widths {
        widest = widest.max(width);
        if card(widest) >= TOC_WIDTHS.1 {
            return TOC_WIDTHS.1;
        }
    }
    card(widest)
}

/// 与 [`heading_title`] 的非空判断相同，不为指示条和目录存在性检查生成标题文字。
fn heading_has_text(text: &str) -> bool {
    text.chars()
        .any(|c| c != winc_preview::markdown::IMAGE_MARK && !c.is_control() && !c.is_whitespace())
}

/// 标题列表里显示的标题文字：硬换行换成空格，去掉图片占位符和控制字符，首尾不留空白。
fn heading_title(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|&c| c != winc_preview::markdown::IMAGE_MARK)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 可编辑预览中光标处组字的绘制方式，见 [`draw_live_caret`]。
enum Composing {
    /// 正文中的组字已排入所在的行，只绘制光标；值为假时输入法要求隐藏光标，不绘制。
    Inline(bool),
    /// 代码块和表格中组字覆盖在光标处绘制，字体字号同光标处的文字（`None`：无文字时用等宽
    /// 字体，字号见 [`line_box`]）。
    Over(Option<Font>),
}

/// 绘制可编辑预览中的文字光标（左边缘 `x`、所在那一行的上边缘 `y` 和高度 `h`，窗口坐标），
/// 或输入法正在组字的文字及其中的光标；返回输入法候选框应对齐的矩形。
fn draw_live_caret(
    app: &App,
    frame: &mut Frame<'_>,
    (x, y, h): Point,
    painted: Point,
    shape: Composing,
    clip: Rect,
) -> Rect {
    let p = &app.palette;
    let preedit = app.preedit_at(Focus::Editor);
    let bar = |frame: &mut Frame<'_>, (x, y, h): Point| {
        if app.blink.visible {
            let bar = Rect::new(x - 1.0, y + 1.0, 2.0, h - 2.0);
            crate::view::editor::caret_stroke(frame, bar, ColorKey::MarkdownCaret.get(p), clip);
        }
    };
    let font = match shape {
        _ if preedit.is_empty() => {
            bar(frame, painted);
            return Rect::new(x, y, 2.0, h);
        }
        Composing::Inline(caret) => {
            if caret {
                bar(frame, (x, y, h));
            }
            return Rect::new(x, y, 2.0, h);
        }
        Composing::Over(font) => font,
    };
    let font = font.unwrap_or(Font::mono(h / 1.4));
    // 光标的高度和基线均按 [`line_box`] 由字号计算。
    let baseline = y + font.size * 1.05;
    let width = frame.measure(font, preedit);
    frame.surface_clipped(Rect::new(x, y, width, h), 0.0, p.markdown_bg(), clip);
    frame.text(
        font,
        (x, baseline),
        preedit,
        ColorKey::MarkdownText.get(p),
        clip,
    );
    frame.rect_clipped(
        Rect::new(x, baseline + 3.0, width, 1.0),
        0.0,
        p.accent,
        clip,
    );
    let Some(at) = app.preedit_cursor(preedit) else {
        return Rect::new(x + width, y, 2.0, h);
    };
    let at = x + frame.measure(font, &preedit[..at]);
    bar(frame, (at, y, h));
    Rect::new(at, y, 2.0, h)
}

/// 绘制代码块首行左侧的折叠/展开按钮：样式与 [`code_button`] 相同，展开态朝上，折叠态朝下。
fn code_fold_toggle(
    frame: &mut Frame<'_>,
    p: &Palette,
    button: Rect,
    clip: Rect,
    folded: bool,
    hovered: bool,
) {
    frame.rect_clipped(button, 6.0, p.markdown_bg(), clip);
    frame.rect_clipped(button, 6.0, p.text.alpha(0.08), clip);
    let center = (button.x + button.w / 2.0, button.y + button.h / 2.0);
    let direction = if folded {
        icons::Direction::Down
    } else {
        icons::Direction::Up
    };
    let color = if hovered { p.text } else { p.text_muted };
    icons::chevron(frame, center, ARROW, direction, color, clip);
}

/// 返回代码块 `code`（屏幕坐标，逻辑像素）首行左侧的折叠/展开按钮。
///
/// 边长 28 逻辑像素，离代码块左边和上边各 6 逻辑像素，与 [`copy_button`] 位于同一行。
pub(crate) fn fold_button(code: Rect) -> Rect {
    winc_typeset::code_fold_button(code)
}

/// 任务列表的勾选框（逻辑像素）：选中时填强调色并画对勾，未选中时只画一个细边框。
fn draw_check(frame: &mut Frame<'_>, p: &Palette, r: Rect, checked: bool, clip: Rect) {
    if checked {
        frame.rect_clipped(r, 3.0, ColorKey::MarkdownTaskChecked.get(p), clip);
        let (x, y, w, h) = (r.x, r.y, r.w, r.h);
        let mark = [
            Stroke::Line(x + w * 0.26, y + h * 0.52, x + w * 0.43, y + h * 0.69),
            Stroke::Line(x + w * 0.43, y + h * 0.69, x + w * 0.75, y + h * 0.33),
        ];
        frame.stroke(&mark, 1.5, ColorKey::MarkdownTaskTick.get(p), clip);
    } else {
        frame.rect_clipped(r, 3.0, ColorKey::MarkdownTaskBorder.get(p), clip);
        frame.surface_clipped(r.inset(1.0, 1.0), 2.0, p.markdown_bg(), clip);
    }
}

#[cfg(test)]
pub(crate) mod tests;

/// 原文行号设置与代码块内部行号独立。
fn number_room(app: &App, frame: &mut Frame<'_>) -> f32 {
    if !app.markdown_source_line_numbers_on() || !app.markdown_live() {
        return 0.0;
    }
    let Some(rope) = app.editor.active().and_then(|d| d.text().rope()) else {
        return 0.0;
    };
    let cell = frame.measure(Font::mono(app.fonts.code), "0");
    rope.len_lines().to_string().len() as f32 * cell + drag::NUMBER_GAP
}

/// 文中是否有表格：有表格时才计算两侧留白；没有表格时排版不随留白变化，改变窗口宽度不必重排。
fn has_tables(parsed: &winc_preview::markdown::Markdown) -> bool {
    use winc_preview::markdown::Block;
    fn any_table(blocks: &[Block]) -> bool {
        blocks.iter().any(|block| match block {
            Block::Table(..) => true,
            Block::Quote(_, blocks)
            | Block::Footnote(_, blocks)
            | Block::Details { blocks, .. } => any_table(blocks),
            Block::List(_, items) => items.iter().any(|item| any_table(&item.blocks)),
            _ => false,
        })
    }
    any_table(&parsed.blocks)
}
