//! 首次分帧排版的高度占位。这里只估计滚动范围，不生成可点击的文字、选区或表格。

use winc_preview::markdown::Block;
use winc_typeset::{LaidBlock, margins};

/// 未排版块的高度；估计值在该块完成后一次替换为真实结果。
pub(super) fn placeholder(block: &Block, width: f32, base: f32) -> LaidBlock {
    LaidBlock::new(
        height(block, width.max(base), base),
        Vec::new(),
        Vec::new(),
        "".into(),
        0,
        Box::default(),
    )
}

fn prose(text: &str, width: f32, size: f32) -> f32 {
    // UTF-8 字节数给中文和 ASCII 一个廉价的折行估计；不查字体、不构造逐字布局。
    let columns = (width / size).max(1.0);
    let lines = text
        .split('\n')
        .map(|line| (line.len() as f32 * 0.45 / columns).ceil().max(1.0))
        .sum::<f32>();
    lines * size * 1.5
}

fn sequence(blocks: &[Block], width: f32, base: f32) -> f32 {
    let mut height = 0.0;
    let mut below: Option<f32> = None;
    for block in blocks {
        let (before, after) = margins(block, base, true);
        height += below.map_or(0.0, |below| below.max(before));
        height += self::height(block, width, base);
        below = Some(after);
    }
    height
}

fn height(block: &Block, width: f32, base: f32) -> f32 {
    match block {
        Block::Paragraph(inline) => prose(&inline.text, width, base),
        Block::Heading(level, inline) => {
            let scale = match level {
                1 => 2.0,
                2 => 1.5,
                3 => 1.4,
                4 => 1.3,
                5 => 1.2,
                _ => 1.1,
            };
            prose(&inline.text, width, base * scale)
        }
        Block::Code { text, .. } => prose(text, width, base * 0.85) + base * 2.0,
        Block::Math(..) => base * 3.0,
        Block::Rule(..) => base * 0.125,
        Block::Quote(_, blocks) | Block::Footnote(_, blocks) => {
            sequence(blocks, (width - base * 2.0).max(base), base)
        }
        Block::List(_, items) => {
            let room = (width - base * 2.0).max(base);
            items
                .iter()
                .map(|item| sequence(&item.blocks, room, base) + base * 0.25)
                .sum()
        }
        Block::Table(aligns, rows, _) => {
            let cols = rows
                .iter()
                .map(Vec::len)
                .max()
                .unwrap_or(0)
                .max(aligns.len());
            let room = (width / cols.max(1) as f32 - base * 1.625).max(base);
            rows.iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| prose(&cell.text, room, base))
                        .fold(base * 1.5, f32::max)
                        + base
                })
                .sum()
        }
        Block::Details {
            open,
            summary,
            blocks,
        } => {
            prose(&summary.text, width, base)
                + if *open {
                    sequence(blocks, width, base)
                } else {
                    0.0
                }
        }
    }
}
