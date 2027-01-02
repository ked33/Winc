//! 可编辑预览的多光标与列选择。文字和选区仍只保存在文档里。
//! 这里记住拖动的起点、列框的虚拟横坐标和折行处属于上一行的光标。

use super::laid::{Laid, Row};
use super::*;
use winc_core::{Selection, movement};
use winc_editor::Document;

type Point = (f32, f32);

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    doc: DocumentId,
    revision: u64,
    serial: usize,
    key: laid::Key,
}

#[derive(Clone, Copy)]
struct Columns {
    layout: Layout,
    anchor: Point,
    head: Point,
    primary: Selection,
}

struct Gesture {
    layout: Layout,
    press: Point,
    /// 追加拖选每次都从按下时的其余选区重算，反向拖回时恢复曾被并入的选区。
    base: Option<Vec<Selection>>,
    columns: bool,
    can_drag: bool,
}

#[derive(Default)]
pub(super) struct State {
    drag: Option<Gesture>,
    columns: Option<Columns>,
    revision: Option<u64>,
    upstream: HashSet<usize>,
    goals: HashMap<usize, f32>,
}

fn nearest(rows: &[Row<'_>], point: Point) -> Option<usize> {
    rows.iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.distance(point).total_cmp(&b.distance(point)))
        .map(|(i, _)| i)
}

fn position(doc: &Document, byte: usize) -> Option<usize> {
    let rope = doc.text().rope()?;
    if byte > rope.len_bytes() {
        return None;
    }
    Some(movement::snap_to_grapheme(
        doc.text(),
        rope.byte_to_char(byte),
    ))
}

/// 端点均按自然排版保存，滚动视口不改变起点。表格可在同一高度产生多个选区。
fn rectangle(
    doc: &Document,
    laid: &Laid,
    anchor: Point,
    head: Point,
    covered: Option<std::ops::Range<f32>>,
) -> Option<SelectionSet> {
    let margin = laid.key.base * 2.0;
    let rows = laid.text_rows(anchor.1.min(head.1) - margin, anchor.1.max(head.1) + margin)?;
    let first = nearest(&rows, anchor)?;
    let last = nearest(&rows, head)?;
    let y0 = rows[first].y.min(rows[last].y);
    let y1 = rows[first].y.max(rows[last].y);
    let mut result = SelectionSet::default();
    let mut distance = f32::INFINITY;
    let right = head.0 > anchor.0;
    // 从鼠标所在端开始，超出上限时多传一个选区供文档触发原有提示。
    for n in 0..rows.len() {
        if result.all.len() > winc_editor::MAX_CURSORS {
            break;
        }
        let row = &rows[if last >= first { rows.len() - 1 - n } else { n }];
        if row.y < y0 - 0.5
            || row.y > y1 + 0.5
            || !row.intersects(anchor.0, head.0)
            || covered.as_ref().is_some_and(|range| range.contains(&row.y))
        {
            continue;
        }
        let (a, _) = row.at(anchor.0, right);
        let (b, end) = row.at(head.0, head.0 < anchor.0);
        let selection = Selection::new(position(doc, a)?, position(doc, b)?);
        let d = row.distance(head);
        if d < distance {
            distance = d;
            result.primary = result.all.len();
        }
        result.push(selection, end);
    }
    (!result.all.is_empty()).then_some(result)
}

#[derive(Default)]
struct SelectionSet {
    all: Vec<Selection>,
    primary: usize,
    ends: HashSet<usize>,
}

impl SelectionSet {
    fn push(&mut self, selection: Selection, end: bool) {
        if end {
            self.ends.insert(selection.head);
        }
        self.all.push(selection);
    }
}

impl MarkdownPreview {
    fn layout_for_cursors(&self, doc: &Document) -> Option<(&Laid, Layout)> {
        let laid = self.layout.as_ref()?;
        if !self.cursor_layout_current(doc, laid) {
            return None;
        }
        Some((
            laid,
            Layout {
                doc: doc.id,
                revision: doc.revision,
                serial: laid.source,
                key: laid.key,
            },
        ))
    }

    fn last_columns(&self, doc: &Document, layout: Layout) -> Option<Columns> {
        self.multi
            .columns
            .filter(|c| c.layout == layout && c.primary == doc.selection)
    }

    pub(crate) fn cursor_layout_current(&self, doc: &Document, laid: &Laid) -> bool {
        self.doc == Some(doc.id)
            && self.checked == Some(doc.revision)
            && laid.source == self.parse_serial
            && laid.parsed_revision == self.checked
    }

    pub(crate) fn extra_upstream(&self, pos: usize, revision: u64) -> bool {
        self.multi.revision == Some(revision) && self.multi.upstream.contains(&pos)
    }

    /// 保留正在框选的区间，避免长距离拖动时起点被视口缓存释放。
    pub(crate) fn column_blocks(&self, doc: &Document) -> Option<std::ops::Range<usize>> {
        let c = self.multi.columns?;
        if c.layout.doc != doc.id || c.layout.revision != doc.revision || c.primary != doc.selection
        {
            return None;
        }
        let laid = self.layout.as_ref()?;
        if c.layout.key != laid.key || c.layout.serial != laid.source {
            return None;
        }
        let margin = laid.key.base * 2.0;
        let from = c.anchor.1.min(c.head.1) - laid.pad - margin;
        let to = c.anchor.1.max(c.head.1) - laid.pad + margin;
        Some(laid.blocks_in(from, to))
    }

    fn commit_set(&mut self, doc: &mut Document, set: SelectionSet) {
        doc.set_selections(set.all, set.primary);
        self.multi.revision = Some(doc.revision);
        self.multi.upstream = set.ends;
        self.multi.goals.clear();
        self.multi.columns = None;
        self.line_end = self
            .multi
            .upstream
            .contains(&doc.selection.head)
            .then_some((doc.selection.head, doc.revision));
        self.goal = None;
        self.scoped_selection = None;
    }

    fn set_columns(
        &mut self,
        doc: &mut Document,
        layout: Layout,
        anchor: Point,
        head: Point,
        record: bool,
    ) -> bool {
        let Some(laid) = self.layout.as_ref() else {
            return false;
        };
        // 鼠标从吸顶表头框到正文时，跳过表头自然位置与可见正文之间已滚走的行。
        let covered = laid
            .sticky_header(self.area, self.scroll(), self.motion.as_ref())
            .and_then(|sticky| {
                let origin = self.area.y - self.scroll();
                let on_header = |point: Point| {
                    sticky
                        .source
                        .contains(laid.left + point.0, origin + point.1)
                };
                (on_header(anchor) || on_header(head))
                    .then_some(sticky.source.bottom() - origin..sticky.rect.bottom() - origin)
            });
        let Some(set) = rectangle(doc, laid, anchor, head, covered) else {
            return false;
        };
        if record {
            doc.record_cursors();
        }
        self.commit_set(doc, set);
        self.multi.columns = Some(Columns {
            layout,
            anchor,
            head,
            primary: doc.selection,
        });
        true
    }
}

impl App {
    fn preview_point(&self, x: f32, y: f32) -> Option<Point> {
        let md = &self.preview.markdown;
        let laid = md.layout.as_ref()?;
        Some((
            x - laid.left,
            laid::natural_y(self, x, y) - md.area.y + md.scroll(),
        ))
    }

    /// 中键自动滚动已关闭时，按下即从这里框选。
    pub(in crate::app) fn start_preview_columns(&mut self, x: f32, y: f32) {
        if laid::in_content(self, x, y) {
            self.set_focus(Focus::Editor);
            self.click_live_button(x, y, true);
        }
    }

    pub(super) fn press_live_cursors(
        &mut self,
        at: Point,
        middle: bool,
        before: Option<usize>,
        layout_before: Option<usize>,
    ) {
        let (x, y) = at;
        let columns =
            middle || (self.pointer.modifiers.shift_key() && self.pointer.modifiers.alt_key());
        let Some(press) = self.preview_point(x, y) else {
            return;
        };
        let Some(doc) = self.editor.active() else {
            return;
        };
        let md = &self.preview.markdown;
        let Some((laid, layout)) = md.layout_for_cursors(doc) else {
            return;
        };
        let Some(hit) = laid::hit(self, x, y, false).filter(|hit| laid.drag_geometry(hit.block))
        else {
            return;
        };
        let Some(source) = hit
            .source
            .map(|source| source + laid.ranges[hit.block].start)
        else {
            return;
        };
        if self.image_at(x, y).is_some() || self.markdown_rule_at(source).is_some() {
            return;
        }
        let Some(pos) = position(doc, source) else {
            return;
        };
        let visible = md.editing == Some(doc.id) || doc.has_cursors();
        let anchor = if !columns || middle || !visible {
            press
        } else {
            md.last_columns(doc, layout)
                .map(|c| c.anchor)
                .or_else(|| {
                    self.live_caret_source()
                        .and_then(|s| laid.caret_point(s))
                        .map(center)
                })
                .unwrap_or(press)
        };
        let count = if columns { 1 } else { self.click_count(x, y) };
        let upstream = !columns && count == 1 && self.live_row_affinity(source, y);
        let line = (count == 3).then(|| self.live_line_span(source)).flatten();
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let md = &mut self.preview.markdown;
        let mut origin = (pos, pos);
        let mut mode = LiveDragMode::Character;
        let mut base = None;
        let mut can_drag = true;
        if columns {
            if !md.set_columns(doc, layout, anchor, press, true) {
                return;
            }
        } else {
            let previous = if visible {
                doc.selections().0
            } else {
                Vec::new()
            };
            let add = !previous.iter().any(|s| (s.from()..=s.to()).contains(&pos));
            if count == 1 && visible {
                doc.toggle_cursor(pos);
            } else {
                doc.record_cursors();
                if count == 2 {
                    origin = movement::word_at(doc.text(), pos);
                    mode = LiveDragMode::Word;
                } else if let Some(span) = line {
                    origin = span;
                    mode = LiveDragMode::Line;
                }
                let selection = Selection::new(origin.0, origin.1);
                if visible {
                    doc.add_selection(selection);
                } else {
                    doc.set_selections(vec![selection], 0);
                }
            }
            if md.multi.revision != Some(doc.revision) {
                md.multi.upstream.clear();
            }
            if let Some((end, revision)) = md.line_end
                && revision == doc.revision
            {
                md.multi.upstream.insert(end);
            }
            md.multi.revision = Some(doc.revision);
            md.multi.upstream.remove(&pos);
            if upstream && add {
                md.multi.upstream.insert(pos);
            }
            md.multi.columns = None;
            md.multi.goals.clear();
            md.line_end = md
                .multi
                .upstream
                .contains(&doc.selection.head)
                .then_some((doc.selection.head, doc.revision));
            can_drag = count > 1 || add || Self::alt_drag_selects_columns();
            if count > 1 || (add && !Self::alt_drag_selects_columns()) {
                base = Some(previous);
            }
        }
        md.clicked = Some(source);
        md.goal = None;
        md.selection = None;
        md.multi.drag = Some(Gesture {
            layout,
            press,
            base,
            columns: middle,
            can_drag,
        });
        md.live_drag = Some(LiveDrag {
            origin,
            mode,
            table: None,
            before,
            layout_before,
        });
        self.pointer.drag = Drag::MarkdownText;
        self.ime.preedit.clear();
        self.start_live_editing();
        self.tell_cursors_capped();
        self.reset_blink();
        self.request_redraw();
    }

    /// 列框越过拖动阈值后始终从按下处重算。追加选区继续走原有的按词、按行扩展。
    pub(super) fn drag_live_columns(&mut self, x: f32, y: f32) -> bool {
        let Some(gesture) = &self.preview.markdown.multi.drag else {
            return false;
        };
        let Some(doc) = self.editor.active() else {
            return true;
        };
        let Some((_, layout)) = self.preview.markdown.layout_for_cursors(doc) else {
            return true;
        };
        if layout != gesture.layout {
            self.end_pointer_drag();
            return true;
        }
        if !gesture.can_drag {
            return true;
        }
        if gesture.base.is_some() {
            return false;
        }
        let Some(head) = self.preview_point(x, y) else {
            return true;
        };
        let press = gesture.press;
        if !gesture.columns
            && (press.0 - head.0).abs().max((press.1 - head.1).abs()) < self.repeat_slop()
        {
            return true;
        }
        let md = &mut self.preview.markdown;
        if let Some(drag) = &mut md.multi.drag {
            drag.columns = true;
        }
        if let Some(doc) = self.editor.active_mut()
            && md.set_columns(doc, layout, press, head, false)
        {
            self.tell_cursors_capped();
            self.reset_blink();
        }
        true
    }

    pub(in crate::app) fn reset_preview_columns(&mut self) {
        if self.preview.markdown.multi.drag.is_some() && self.pointer.drag == Drag::MarkdownText {
            self.end_pointer_drag();
        }
        self.preview.markdown.multi = State::default();
    }

    pub(in crate::app) fn finish_live_drag(&mut self) {
        self.preview.markdown.multi.drag = None;
        self.preview.markdown.live_drag = None;
        self.request_redraw();
    }
}

impl MarkdownPreview {
    pub(super) fn apply_live_drag(
        &mut self,
        doc: &mut Document,
        selection: Selection,
        drag: LiveDrag,
    ) {
        if let Some(base) = self.multi.drag.as_ref().and_then(|drag| drag.base.as_ref()) {
            let mut all = base.clone();
            all.push(selection);
            doc.set_selections(all, base.len());
            return;
        }
        // 仅从单个点光标发起的普通拖选参与结构扩选，保留多光标、按词、按行和分隔线的语义。
        if self.multi.drag.is_none()
            && drag.mode == LiveDragMode::Character
            && drag.origin.0 == drag.origin.1
            && self.extend_selection(doc, drag.table, selection, true)
        {
            return;
        }
        doc.selection = selection;
    }
}

fn center((x, y, h): laid::Point) -> Point {
    (x, y + h / 2.0)
}

/// 查找相邻显示行。先取附近几行，遇到高图、折叠区或块间留白再扩大范围。
fn vertical(laid: &Laid, (x, y): Point, down: bool, page: f32) -> Option<(Point, usize, bool)> {
    let sign = if down { 1.0 } else { -1.0 };
    let target = y + sign * page;
    let mut reach = laid.key.base * 4.0;
    loop {
        let edge = (target + sign * reach).clamp(0.0, laid.height());
        let rows = laid.text_rows(y, edge)?;
        let row = rows
            .iter()
            .filter(|row| (row.y - y) * sign > laid.key.base * 0.35)
            .min_by(|a, b| a.distance((x, target)).total_cmp(&b.distance((x, target))));
        if let Some(row) = row {
            let (source, end) = row.at(x, false);
            return Some(((x, row.y), source, end));
        }
        if edge == 0.0 || edge >= laid.height() {
            return None;
        }
        reach *= 2.0;
    }
}

impl MarkdownPreview {
    fn cursor_point(&self, doc: &Document, laid: &Laid, pos: usize) -> Option<Point> {
        let rope = doc.text().rope()?;
        let byte = rope.char_to_byte(pos.min(rope.len_chars()));
        let upstream =
            self.line_end == Some((pos, doc.revision)) || self.extra_upstream(pos, doc.revision);
        laid::point_with_affinity(laid, byte, upstream).map(center)
    }

    fn goal_for(&self, revision: u64, pos: usize, fallback: f32) -> f32 {
        self.multi
            .goals
            .get(&pos)
            .copied()
            .filter(|_| self.multi.revision == Some(revision))
            .unwrap_or(fallback)
    }
}

impl App {
    /// 仅控制可编辑的 Markdown 预览，未配置时开启。
    pub(crate) fn markdown_multi_cursor_on(&self) -> bool {
        self.config.markdown_multi_cursor != Some(false)
    }

    /// 关闭设置或重载配置时结束框选，不改动源码及分栏里的选区。
    pub(in crate::app) fn sync_preview_cursors(&mut self) {
        if self.markdown_multi_cursor_on() {
            return;
        }
        self.reset_preview_columns();
        if let Some(doc) = self.editor.active_mut()
            && doc.preview_mode() == PreviewMode::Preview
            && doc.preview_kind() == Some(PreviewKind::Markdown)
            && doc.readonly_reason().is_none()
        {
            doc.collapse_selections();
        }
    }

    pub(in crate::app) fn live_drag_stale(&self) -> bool {
        let md = &self.preview.markdown;
        let Some(drag) = &md.multi.drag else {
            return false;
        };
        !self.markdown_live()
            || !self.markdown_multi_cursor_on()
            || self
                .editor
                .active()
                .and_then(|doc| md.layout_for_cursors(doc))
                .is_none_or(|(_, layout)| layout != drag.layout)
    }

    pub(in crate::app) fn extend_live_columns(&mut self, dx: isize, dy: isize) {
        if !self.markdown_multi_cursor_on() {
            return;
        }
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let md = &mut self.preview.markdown;
        let Some((laid, layout)) = md.layout_for_cursors(doc) else {
            return;
        };
        let (anchor, mut head) = if let Some(c) = md.last_columns(doc, layout) {
            (c.anchor, c.head)
        } else {
            let Some(point) = md.cursor_point(doc, laid, doc.selection.head) else {
                return;
            };
            (point, point)
        };
        if dy != 0 {
            let Some((next, _, _)) = vertical(laid, head, dy > 0, 0.0) else {
                return;
            };
            head = next;
        } else {
            let Some(rows) = laid.text_rows(head.1 - laid.key.base, head.1 + laid.key.base) else {
                return;
            };
            let Some(i) = nearest(&rows, head) else {
                return;
            };
            head.0 = rows[i].step_x(head.0, dx > 0, laid.key.base * 0.5);
        }
        if md.set_columns(doc, layout, anchor, head, true) {
            self.cursors_changed();
        }
    }

    pub(in crate::app) fn add_live_cursor(&mut self, down: bool) {
        if !self.markdown_multi_cursor_on() {
            return;
        }
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let md = &mut self.preview.markdown;
        let Some((laid, _)) = md.layout_for_cursors(doc) else {
            return;
        };
        let (all, _) = doc.selections();
        let edge = if down {
            all[all.len() - 1].head
        } else {
            all[0].head
        };
        let Some((x, y)) = md.cursor_point(doc, laid, edge) else {
            return;
        };
        let x = md.goal_for(doc.revision, edge, x);
        let Some((_, byte, end)) = vertical(laid, (x, y), down, 0.0) else {
            return;
        };
        let Some(pos) = position(doc, byte) else {
            return;
        };
        if all.iter().any(|s| (s.from()..=s.to()).contains(&pos)) {
            return;
        }
        let primary = all.len();
        let mut set = SelectionSet {
            all,
            primary,
            ..Default::default()
        };
        if md.multi.revision == Some(doc.revision) {
            set.ends.clone_from(&md.multi.upstream);
        }
        if let Some((old, revision)) = md.line_end
            && revision == doc.revision
        {
            set.ends.insert(old);
        }
        set.push(Selection::point(pos), end);
        doc.record_cursors();
        md.commit_set(doc, set);
        md.multi.goals.insert(pos, x);
        self.cursors_changed();
    }

    /// 预览特有的显示行移动逐个计算。其余按键返回编辑器，统一由多选区命令执行。
    pub(super) fn live_cursor_key(&mut self, key: &Key, height: f32) -> bool {
        let Key::Named(named) = key else { return false };
        let (down, page) = match named {
            NamedKey::ArrowUp | NamedKey::Home | NamedKey::End => (false, 0.0),
            NamedKey::ArrowDown => (true, 0.0),
            NamedKey::PageUp => (false, height * 0.9),
            NamedKey::PageDown => (true, height * 0.9),
            _ => return false,
        };
        let extend = self.pointer.modifiers.shift_key();
        let Some(doc) = self.editor.active_mut() else {
            return false;
        };
        let md = &mut self.preview.markdown;
        let Some((laid, _)) = md.layout_for_cursors(doc) else {
            return false;
        };
        let (all, primary) = doc.selections();
        let mut set = SelectionSet {
            primary,
            ..Default::default()
        };
        let mut goals = HashMap::new();
        for selection in all {
            let Some((x, y)) = md.cursor_point(doc, laid, selection.head) else {
                return false;
            };
            let goal = md.goal_for(doc.revision, selection.head, x);
            let (source, end) = if matches!(named, NamedKey::Home | NamedKey::End) {
                let Some(rows) = laid.text_rows(y - laid.key.base, y + laid.key.base) else {
                    return false;
                };
                let Some(i) = nearest(&rows, (x, y)) else {
                    return false;
                };
                let end = *named == NamedKey::End;
                rows[i].at(if end { f32::MAX } else { f32::MIN }, !end)
            } else if let Some((_, source, end)) = vertical(laid, (goal, y), down, page) {
                (source, end)
            } else {
                set.push(selection, md.extra_upstream(selection.head, doc.revision));
                continue;
            };
            let Some(pos) = position(doc, source) else {
                return false;
            };
            if !matches!(named, NamedKey::Home | NamedKey::End) {
                goals.insert(pos, goal);
            }
            set.push(selection.moved_to(pos, extend), end);
        }
        md.commit_set(doc, set);
        md.multi.goals = goals;
        self.cursors_changed();
        true
    }
}
