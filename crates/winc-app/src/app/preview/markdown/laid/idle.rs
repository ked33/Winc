//! 空闲预排的工作边界与优先级；分类只在构建布局时执行，不触发图片或绘制。

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use winc_preview::markdown::{Block, Inline, Style};

const INLINE_BYTES: usize = 1024;
const CELL_BYTES: usize = 2 * 1024;
const TOTAL_BYTES: usize = 64 * 1024;
const NODES: usize = 2048;
const COLUMNS: usize = 32;
const DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Priority {
    Normal,
    Deferred,
}

struct Cost<'a> {
    bytes: usize,
    nodes: usize,
    metadata: usize,
    deferred: bool,
    repeat: u32,
    toggled: &'a HashSet<u64>,
    occurrences: HashMap<u64, u32>,
}

impl Cost<'_> {
    fn charge(&mut self, bytes: usize, nodes: usize) -> bool {
        self.bytes = self.bytes.saturating_add(bytes);
        self.nodes = self.nodes.saturating_add(nodes);
        self.bytes <= TOTAL_BYTES && self.nodes <= NODES
    }

    fn inline(&mut self, inline: &Inline, limit: usize) -> bool {
        if inline.text.len() > limit
            || !inline.images.is_empty()
            || inline.runs.len() > 32
            || inline.links.len() > 32
            || inline.ids.len() > 16
            || !self.charge(inline.text.len(), 1)
        {
            return false;
        }
        for text in inline.links.iter().chain(&inline.ids) {
            if text.len() > 2048 {
                return false;
            }
            self.metadata = self.metadata.saturating_add(text.len());
            if self.metadata > TOTAL_BYTES {
                return false;
            }
        }
        let mut formulas = 0;
        let mut math_bytes = 0;
        for (range, style) in inline.runs() {
            if style.has(Style::MATH) {
                self.deferred = true;
                formulas += 1;
                math_bytes += range.len();
                if formulas > 8 || math_bytes > 512 || !winc_typeset::idle_math(&inline.text[range])
                {
                    return false;
                }
            }
        }
        true
    }

    fn blocks(&mut self, blocks: &[Block], depth: usize) -> bool {
        blocks.len() <= NODES && blocks.iter().all(|block| self.block(block, depth))
    }

    fn block(&mut self, block: &Block, depth: usize) -> bool {
        if depth > DEPTH || !self.charge(0, 1) {
            return false;
        }
        match block {
            Block::Paragraph(inline) | Block::Heading(_, inline) => {
                self.inline(inline, INLINE_BYTES)
            }
            Block::Rule(_) => true,
            Block::List(_, items) => {
                items.len() <= NODES
                    && items
                        .iter()
                        .all(|item| self.charge(0, 1) && self.blocks(&item.blocks, depth + 1))
            }
            Block::Table(aligns, rows, _) => {
                let cols = rows
                    .iter()
                    .map(Vec::len)
                    .max()
                    .unwrap_or(0)
                    .max(aligns.len());
                // 不规则 HTML 表格会补齐空格；也计入矩形工作量，防止稀疏输入放大输出。
                cols <= COLUMNS
                    && rows.len() <= NODES
                    && rows.len().saturating_mul(cols) <= NODES
                    && rows.iter().all(|row| {
                        self.charge(0, cols.saturating_sub(row.len()))
                            && row.iter().all(|inline| self.inline(inline, CELL_BYTES))
                    })
            }
            Block::Quote(_, blocks) => self.blocks(blocks, depth + 1),
            Block::Footnote(label, blocks) => {
                label.len() <= INLINE_BYTES
                    && self.charge(label.len(), 0)
                    && self.blocks(blocks, depth + 1)
            }
            Block::Details {
                summary, blocks, ..
            } => {
                let key = winc_typeset::memo_key(|h| block.hash(h));
                let occurrence = self.occurrences.entry(key).or_default();
                let open =
                    winc_typeset::details_open(block, self.repeat, *occurrence, self.toggled);
                *occurrence += 1;
                self.inline(summary, INLINE_BYTES) && (!open || self.blocks(blocks, depth + 1))
            }
            Block::Code { lang, text, .. } => {
                self.deferred = true;
                lang != "mermaid"
                    && lang.len() <= 128
                    && text.len() <= TOTAL_BYTES
                    && text
                        .split('\n')
                        .all(|line| line.len() <= CELL_BYTES && self.charge(line.len() + 1, 1))
            }
            Block::Math(tex, _) => {
                self.deferred = true;
                self.charge(tex.len(), 1) && winc_typeset::idle_math(tex)
            }
        }
    }
}

pub(super) fn priority(block: &Block, repeat: u32, toggled: &HashSet<u64>) -> Option<Priority> {
    let mut cost = Cost {
        bytes: 0,
        nodes: 0,
        metadata: 0,
        deferred: false,
        repeat,
        toggled,
        occurrences: HashMap::new(),
    };
    if !cost.block(block, 0) {
        return None;
    }
    // 单个叶段有严格长度限制，其余由可续排容器逐叶、逐行或逐格让出。
    if cost.bytes > INLINE_BYTES && winc_typeset::StagedBlock::for_idle(block).is_none() {
        return None;
    }
    Some(if cost.deferred {
        Priority::Deferred
    } else {
        Priority::Normal
    })
}

#[cfg(test)]
fn eligible(block: &Block) -> bool {
    priority(block, 0, &HashSet::new()).is_some()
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
            "```mermaid\ngraph TD; A --> B\n```".to_owned(),
            "x".repeat(INLINE_BYTES + 1),
            format!("| A |\n|---|\n| {} |", "x".repeat(CELL_BYTES + 1)),
            "| A |\n|---|\n| ![remote](https://example.com/image.png) |".to_owned(),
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
        let many = (0..NODES)
            .map(|i| format!("- Item {i}\n"))
            .collect::<String>();
        assert!(!eligible(&parsed(&many).blocks[0]));
        let wide = format!(
            "|{}\n|{}\n|{}",
            " A |".repeat(COLUMNS + 1),
            "---|".repeat(COLUMNS + 1),
            " 1 |".repeat(COLUMNS + 1)
        );
        assert!(!eligible(&parsed(&wide).blocks[0]));
    }

    #[test]
    fn ordinary_markdown_and_html_tables_can_use_idle_cell_steps() {
        let table = format!(
            "| A | B |\n|---|---|\n{}",
            "| first | second |\n".repeat(10)
        );
        let html = format!("<table><tr><td>{}</td></tr></table>", "文字".repeat(256));
        for text in [table, html] {
            let md = parsed(&text);
            let block = &md.blocks[0];
            assert!(matches!(block, Block::Table(..)));
            assert!(winc_typeset::StagedBlock::new(block).is_none());
            assert!(eligible(block));
        }
        let bytes = format!(
            "| A |\n|---|\n{}",
            format!("| {} |\n", "x".repeat(CELL_BYTES)).repeat(TOTAL_BYTES / CELL_BYTES + 1)
        );
        assert!(!eligible(&parsed(&bytes).blocks[0]));
        let cells = format!("| A | B |\n|---|---|\n{}", "| a | b |\n".repeat(NODES / 2));
        assert!(!eligible(&parsed(&cells).blocks[0]));
    }

    #[test]
    fn code_and_small_formulas_are_deferred_while_plain_containers_are_normal() {
        for text in [
            "> Quoted paragraph.",
            "- [ ] First task\n- [x] Second task",
            "<details open><summary>Summary</summary>\n\nBody.\n\n</details>",
        ] {
            assert_eq!(
                priority(&parsed(text).blocks[0], 0, &HashSet::new()),
                Some(Priority::Normal)
            );
        }
        for text in [
            "```rust\nlet x = 1;\n```",
            "$$x^2$$",
            "Inline $x^2$.",
            "> Inline $x^2$.",
            "| A |\n|---|\n| $x^2$ |",
        ] {
            assert_eq!(
                priority(&parsed(text).blocks[0], 0, &HashSet::new()),
                Some(Priority::Deferred)
            );
        }
        for text in [
            format!("```text\n{}\n```", "x".repeat(CELL_BYTES + 1)),
            format!("$$ {} $$", "x+".repeat(300)),
            "$x$ ".repeat(9),
        ] {
            assert!(parsed(&text).blocks.iter().all(|block| !eligible(block)));
        }
    }

    #[test]
    fn closed_details_ignore_the_body_but_opening_them_rechecks_its_cost() {
        let md = parsed(
            "<details><summary>Summary</summary>\n\n![remote](https://example.invalid/image.png)\n\n</details>",
        );
        let block = &md.blocks[0];
        assert!(matches!(block, Block::Details { .. }));
        assert!(eligible(block));
        let base = winc_typeset::memo_key(|h| block.hash(h));
        let id = winc_typeset::memo_key(|h| (base, 0u32, 0u32).hash(h));
        assert_eq!(priority(block, 0, &HashSet::from([id])), None);
        // 重复的 details 有独立开合状态，另一份仍只排摘要。
        assert_eq!(
            priority(block, 1, &HashSet::from([id])),
            Some(Priority::Normal)
        );
    }
}
