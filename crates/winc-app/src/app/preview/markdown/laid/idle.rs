//! 空闲预排的工作边界：分类只在构建布局时执行，不触发图片、公式或代码渲染。

use winc_preview::markdown::{Block, Inline, Style};

const INLINE_BYTES: usize = 1024;
const TOTAL_BYTES: usize = 16 * 1024;
const NODES: usize = 256;
const DEPTH: usize = 8;

#[derive(Default)]
struct Cost {
    bytes: usize,
    nodes: usize,
    metadata: usize,
}

impl Cost {
    fn inline(&mut self, inline: &Inline) -> bool {
        self.nodes += 1;
        if inline.text.len() > INLINE_BYTES
            || self.nodes > NODES
            || !inline.images.is_empty()
            || inline.runs.len() > 32
            || inline.links.len() > 32
            || inline.ids.len() > 16
        {
            return false;
        }
        self.bytes += inline.text.len();
        if self.bytes > TOTAL_BYTES {
            return false;
        }
        for text in inline.links.iter().chain(&inline.ids) {
            if text.len() > 2048 {
                return false;
            }
            self.metadata += text.len();
            if self.metadata > TOTAL_BYTES {
                return false;
            }
        }
        !inline.runs.iter().any(|run| run.style.has(Style::MATH))
    }

    fn block(&mut self, block: &Block, depth: usize) -> bool {
        if depth > DEPTH || self.nodes >= NODES {
            return false;
        }
        match block {
            Block::Paragraph(inline) | Block::Heading(_, inline) => self.inline(inline),
            Block::Rule(_) => {
                self.nodes += 1;
                true
            }
            Block::List(_, items) => {
                self.nodes += 1;
                items.len() <= NODES
                    && items.iter().all(|item| {
                        item.task.is_none()
                            && item.blocks.iter().all(|block| self.block(block, depth + 1))
                    })
            }
            Block::Table(aligns, rows, _) => {
                self.nodes += 1;
                aligns.len() <= 8
                    && rows.len() <= NODES
                    && rows
                        .iter()
                        .all(|row| row.len() <= 8 && row.iter().all(|inline| self.inline(inline)))
            }
            // 这些类型可能启动额外渲染，或含不可分片的容器收尾；仍由接近视口时处理。
            Block::Code { .. }
            | Block::Math(..)
            | Block::Quote(..)
            | Block::Footnote(..)
            | Block::Details { .. } => false,
        }
    }
}

pub(super) fn eligible(block: &Block) -> bool {
    let mut cost = Cost::default();
    if !cost.block(block, 0) {
        return false;
    }
    // 同步块只允许小规模工作。更大容器必须支持按叶段或单元格让出，且总输出有界。
    (cost.bytes <= INLINE_BYTES && cost.nodes <= 16)
        || winc_typeset::StagedBlock::new(block).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> winc_preview::markdown::Markdown {
        winc_preview::markdown::parse(text)
    }

    #[test]
    fn idle_candidates_exclude_unbounded_or_external_work() {
        for text in [
            "![remote](https://example.com/image.png)".to_owned(),
            "Math $x^2$ in a paragraph.".to_owned(),
            "```mermaid\ngraph TD; A --> B\n```".to_owned(),
            "x".repeat(INLINE_BYTES + 1),
            format!("| A |\n|---|\n| {} |", "x".repeat(INLINE_BYTES + 1)),
        ] {
            let md = parsed(&text);
            assert!(md.blocks.iter().all(|block| !eligible(block)), "{text}");
        }
        let small = parsed("Small **formatted** paragraph.");
        assert!(eligible(&small.blocks[0]));
    }

    #[test]
    fn idle_containers_require_small_or_resumable_bounded_work() {
        let list = (0..100)
            .map(|i| format!("- Item {i}\n"))
            .collect::<String>();
        assert!(eligible(&parsed(&list).blocks[0]));
        let many = (0..1000)
            .map(|i| format!("- Item {i}\n"))
            .collect::<String>();
        assert!(!eligible(&parsed(&many).blocks[0]));
        let wide = "| A | B | C | D | E | F | G | H | I |\n|---|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 |";
        assert!(!eligible(&parsed(wide).blocks[0]));
    }
}
