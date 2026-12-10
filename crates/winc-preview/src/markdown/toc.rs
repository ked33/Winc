//! 目录：只有 `[TOC]`（或 `[[TOC]]`）的段落换成按标题层级嵌套的列表。

use super::{Block, Inline, Item, Style, slug, syntax};

/// 把只有 `[TOC]`（或 `[[TOC]]`，不分大小写）的段落换成目录：按文中标题的层级嵌套的列表，每一项
/// 链接到对应的标题（锚点见 [`slug`]）。`blocks` 是正文的顶层块，不含脚注。
///
/// 返回占位块的下标，便于在标题变化后找到重排的目录。没有标题时目录为空。
pub(super) fn contents(
    blocks: &mut [Block],
    ranges: &[std::ops::Range<usize>],
    source: &str,
) -> Vec<usize> {
    // 按完整的源段落识别占位，正文里的同名链接和行内代码仍按各自语法排版。
    let markers: Vec<_> = blocks
        .iter()
        .zip(ranges)
        .enumerate()
        .filter_map(|(i, (block, range))| {
            let Block::Paragraph(inline) = block else {
                return None;
            };
            let text = source.get(range.clone())?.trim();
            let single = text.eq_ignore_ascii_case("[toc]")
                && inline.text.trim().eq_ignore_ascii_case("[toc]");
            let wiki = text.eq_ignore_ascii_case("[[toc]]")
                && matches!(&inline.links[..], [url] if url.strip_prefix(syntax::WIKI)
                    .is_some_and(|name| name.eq_ignore_ascii_case("toc")));
            (single || wiki).then_some(i)
        })
        .collect();
    if markers.is_empty() {
        return markers;
    }
    let headings: Vec<_> = blocks.iter().filter_map(heading).collect();
    replace(blocks, &markers, list(&headings));
    markers
}

pub(super) fn heading(block: &Block) -> Option<(u8, &str)> {
    match block {
        Block::Heading(level, inline) if !inline.text.trim().is_empty() => {
            Some((*level, &inline.text))
        }
        _ => None,
    }
}

pub(super) fn list(headings: &[(u8, &str)]) -> Block {
    Block::List(None, contents_items(headings))
}

pub(super) fn replace(blocks: &mut [Block], markers: &[usize], list: Block) {
    if let Some((&last, rest)) = markers.split_last() {
        for &i in rest {
            blocks[i] = list.clone();
        }
        blocks[last] = list;
    }
}

/// 把按先后排列的（级别，标题）排成嵌套的列表项：级别比前一项高的标题排在前一项下面。
fn contents_items(headings: &[(u8, &str)]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut i = 0;
    while i < headings.len() {
        let (level, text) = headings[i];
        // 级别更深的后续标题都是这一项的子项。
        let end = headings[i + 1..]
            .iter()
            .position(|(l, _)| *l <= level)
            .map_or(headings.len(), |k| i + 1 + k);
        let mut inline = Inline::default();
        inline
            .links
            .push(format!("{}{}", syntax::CONTENTS, slug(text)));
        let link = u16::try_from(inline.links.len()).unwrap_or(u16::MAX);
        inline.push(
            text,
            Style {
                link,
                ..Style::default()
            },
        );
        let mut blocks = vec![Block::Paragraph(inline)];
        if end > i + 1 {
            blocks.push(Block::List(None, contents_items(&headings[i + 1..end])));
        }
        items.push(Item {
            task: None,
            task_source: 0,
            blocks,
            bare: false,
        });
        i = end;
    }
    items
}
