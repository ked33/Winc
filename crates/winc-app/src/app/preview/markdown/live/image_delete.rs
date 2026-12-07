//! 预览中的图片作为一个编辑单位删除，范围来自当前解析结果，不依赖图片是否已加载或重排。

use std::ops::Range;

use winc_preview::markdown::{Block, IMAGE_MARK, Inline};

use super::*;

impl App {
    /// 图片右侧退格或选区覆盖图片时，一次事务删除完整图片写法，保留外围容器与相邻文字。
    pub(super) fn live_image_backspace(&mut self) -> bool {
        if !self.markdown_live() {
            return false;
        }
        let Some(doc) = self.editor.active() else {
            return false;
        };
        if !doc.extra_selections().is_empty() {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let selected = rope.char_to_byte(doc.selection.from().min(rope.len_chars()))
            ..rope.char_to_byte(doc.selection.to().min(rope.len_chars()));
        // 普通文字退格无需遍历图片或刷新解析。所有受支持的图片写法都以这些闭符结束。
        if selected.is_empty()
            && (selected.end == 0 || !matches!(rope.byte(selected.end - 1), b'>' | b')' | b']'))
        {
            return false;
        }
        // 连续退格可以早于下一帧；以当前文档的 AST 为准，不能用旧排版范围删新文本。
        if !self.refresh_live_parse(true) {
            return false;
        }
        let md = &self.preview.markdown;
        let (Some(doc), Some(parsed)) = (self.editor.active(), md.parsed.as_ref()) else {
            return false;
        };
        if md.doc != Some(doc.id) || md.checked != Some(doc.revision) {
            return false;
        }
        let Some(rope) = doc.text().rope() else {
            return false;
        };
        let mut remove = selected.clone();
        let mut found = false;
        let mut include = |image: Range<usize>| {
            if image.start >= image.end
                || image.end > rope.len_bytes()
                || rope.char_to_byte(rope.byte_to_char(image.start)) != image.start
                || rope.char_to_byte(rope.byte_to_char(image.end)) != image.end
            {
                return;
            }
            let overlaps = if selected.is_empty() {
                selected.end == image.end
            } else {
                selected.start < image.end && image.start < selected.end
            };
            if overlaps {
                remove.start = remove.start.min(image.start);
                remove.end = remove.end.max(image.end);
                found = true;
            }
        };
        // 脚注范围可能不按源码排序；仅在与选区相交的顶层块内查找，不建立候选集合。
        for (block, range) in parsed.blocks.iter().zip(&parsed.ranges) {
            if range.start <= selected.end && selected.start <= range.end {
                image_ranges(block, range.start, &mut include);
            }
        }
        if !found {
            return false;
        }
        let first = rope.byte_to_line(remove.start);
        let last = rope.byte_to_line(remove.end);
        if self.live_collapsible_line() != Some(first)
            && (first == 0 || line_is_blank(rope, first - 1))
            && last + 1 < rope.len_lines()
            && line_is_blank(rope, last + 1)
            && rope
                .byte_slice(rope.line_to_byte(first)..remove.start)
                .chars()
                .all(char::is_whitespace)
            && rope
                .byte_slice(remove.end..rope.line_to_byte(last + 1))
                .chars()
                .all(char::is_whitespace)
        {
            // HTML 图片所在的叶子不是正文，单行和多行写法都无法走通用段落清理。
            // 仅在通用路径不会收回本段分隔行时，把完整行尾并入同一笔删除，避免重复清理。
            remove.end = rope.line_to_byte(last + 1);
        }
        let after = winc_core::Selection::point(rope.byte_to_char(remove.start));
        if self.apply_live_edit(remove, String::new(), after) {
            self.preview.markdown.goal = None;
            self.preview.markdown.line_end = None;
            self.start_live_editing();
        }
        true
    }
}

fn inline_images(inline: &Inline, base: usize, visit: &mut impl FnMut(Range<usize>)) {
    if inline.images.is_empty() {
        return;
    }
    for ((at, _), image) in inline.text.match_indices(IMAGE_MARK).zip(&inline.images) {
        if let Some(start) = inline
            .char_source_of(at)
            .and_then(|at| base.checked_add(at))
            && let Some(end) = start.checked_add(image.source_len as usize)
        {
            visit(start..end);
        }
    }
}

fn image_ranges(block: &Block, base: usize, visit: &mut impl FnMut(Range<usize>)) {
    match block {
        Block::Paragraph(inline) | Block::Heading(_, inline) => inline_images(inline, base, visit),
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) => {
            for block in blocks {
                image_ranges(block, base, visit);
            }
        }
        Block::List(_, items) => {
            for block in items.iter().flat_map(|item| &item.blocks) {
                image_ranges(block, base, visit);
            }
        }
        Block::Table(_, rows, _) => {
            for cell in rows.iter().flatten() {
                inline_images(cell, base, visit);
            }
        }
        Block::Details {
            summary, blocks, ..
        } => {
            inline_images(summary, base, visit);
            for block in blocks {
                image_ranges(block, base, visit);
            }
        }
        Block::Code { .. } | Block::Math(..) | Block::Rule(_) => {}
    }
}
