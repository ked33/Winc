//! 生成目录保留完整逻辑文字，仅对当前视口附近的条目生成字形与交互范围。

use std::sync::Arc;

use cpui_render::Frame;
use winc_preview::markdown::Markdown;

use super::Laid;
use super::block::with_cx;
use crate::app::App;

impl Laid {
    /// 目录内部滚动也需要更新条目窗口；未显示的条目只估高，不加入全文续排队列。
    /// 高度校正以当前条目或正文块为锚，避免按整个目录的高度比例移动阅读位置。
    pub(crate) fn refresh_tocs(
        &mut self,
        app: &mut App,
        frame: &mut Frame<'_>,
        parsed: &Markdown,
        pad: f32,
    ) -> bool {
        if self.virtual_tocs.is_empty() {
            self.toc_pending = false;
            app.preview.markdown.catch_up.pending = self.pending();
            return false;
        }
        let scroll = crate::layout::drawn_scroll(app.preview.markdown.scroll());
        let rows = (scroll - pad, scroll - pad + app.preview.markdown.area.h);
        let needs_update = self.virtual_tocs.iter().any(|(&i, toc)| {
            let local = (rows.0 - self.tops[i], rows.1 - self.tops[i]);
            local.0 < toc.height()
                && local.1 > 0.0
                && (toc.needs(local) || self.blocks[i].block.is_shed())
        });
        for (&i, toc) in &mut self.virtual_tocs {
            if rows.0 >= self.tops[i] + toc.height() || rows.1 <= self.tops[i] {
                // 外层可能已 shed 绘制块，目录自身的字形缓存也必须释放。
                toc.clear_items();
                if !self.blocks[i].block.items.is_empty() {
                    self.blocks[i].block = Arc::new(toc.placeholder());
                }
            }
        }
        if !needs_update {
            self.toc_pending = false;
            app.preview.markdown.catch_up.pending = self.pending();
            return false;
        }
        // 分栏中，只有源码滚动仍停在已同步位置时才保留右侧的条目锚点。目录多项
        // 对应同一行 [TOC]，不能在估高校正后再按源码行反算，否则会跳回目录开头。
        let split_sync = app.editor.active().and_then(|doc| {
            let old = app.preview.markdown.synced?;
            (doc.preview_mode() == winc_editor::PreviewMode::Split
                && old.0 == doc.id
                && crate::layout::drawn_scroll_line(old.1, app.fonts.line_height)
                    == crate::layout::drawn_scroll_line(doc.scroll_line, app.fonts.line_height)
                && old.2 == self.height + pad * 2.0 - app.preview.markdown.area.h)
                .then_some((doc.id, old.1))
        });
        let anchor = self.place_at(rows.0).map(|(i, offset)| {
            let entry = self.virtual_tocs.get(&i).map(|toc| {
                let at = toc.offset_at_y(offset);
                (at, offset - toc.offset_top(at))
            });
            (i, offset, entry)
        });
        // 目录数量通常很少，按文档顺序处理；高度后缀统一更新，再检查新视口是否缺项。
        let mut indices: Vec<_> = self.virtual_tocs.keys().copied().collect();
        indices.sort_unstable();
        let key = self.key;
        let deadline = app.preview.markdown.catch_up.deadline();
        let mut changed = Vec::new();
        let mut height_from: Option<usize> = None;
        self.toc_pending = false;
        with_cx(app, frame, key, |cx, env| {
            for i in indices {
                let toc = self.virtual_tocs.get_mut(&i).expect("已收集目录索引");
                let local = (rows.0 - self.tops[i], rows.1 - self.tops[i]);
                let visible = local.0 < toc.height() && local.1 > 0.0;
                if !visible {
                    // 仅保留条目高度与逻辑文字，离开目录后释放其字形窗口。
                    toc.clear_items();
                    continue;
                }
                if !toc.needs(local) && !self.blocks[i].block.is_shed() {
                    continue;
                }
                let block = toc.update(cx, env, local, deadline);
                self.toc_pending |= toc.needs(local);
                if block.height.to_bits() != self.blocks[i].block.height.to_bits() {
                    height_from = Some(height_from.map_or(i, |first| first.min(i)));
                    if let Ok(index) = parsed.toc_blocks.binary_search(&i) {
                        self.toc[index].1 = block.height;
                    }
                }
                self.blocks[i].block = Arc::new(block);
                changed.push(i);
            }
        });
        self.update_positions(height_from, None);
        if height_from.is_some() {
            if let Some((i, offset, entry)) = anchor {
                let offset = entry.map_or(offset, |(at, within)| {
                    self.virtual_tocs[&i].offset_top(at) + within
                });
                let corrected = self.tops[i] + offset + pad;
                if (corrected - scroll).abs() >= 0.5 {
                    let current = app.preview.markdown.scroll();
                    let delta = corrected - scroll;
                    self.shift_near(delta);
                    app.preview.markdown.set_scroll(current + delta);
                }
            }
            if let Some((id, line)) = split_sync {
                app.preview.markdown.synced = Some((
                    id,
                    line,
                    self.height + pad * 2.0 - app.preview.markdown.area.h,
                ));
            }
            self.queue_near_shed();
            // 前方高度校正可能使另一个目录进入视口，下一帧补齐它的条目。
            let top = crate::layout::drawn_scroll(app.preview.markdown.scroll()) - pad;
            let bottom = top + app.preview.markdown.area.h;
            self.toc_pending |= self.virtual_tocs.iter().any(|(&i, toc)| {
                let local = (top - self.tops[i], bottom - self.tops[i]);
                local.0 < toc.height() && local.1 > 0.0 && toc.needs(local)
            });
        }
        if !changed.is_empty() {
            self.caret.set(None);
            if app.layout.markdown_minimap.w > 0.0 {
                let fit =
                    app.config.minimap_mode.unwrap_or_default() == winc_config::MinimapMode::Fit;
                app.preview.markdown.minimap.update(
                    self,
                    parsed,
                    &changed,
                    height_from,
                    frame,
                    fit,
                );
            }
        }
        app.preview.markdown.catch_up.pending = self.pending();
        !changed.is_empty()
    }
}
