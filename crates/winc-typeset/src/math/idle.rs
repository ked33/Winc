//! 空闲公式的成本边界；仅解析结构，不访问字体、不生成绘制项。

use winc_preview::markdown::math::{self, Node};

pub(super) const SOURCE_BYTES: usize = 512;
const NODES: usize = 64;
const DEPTH: usize = 8;
const TEXT_BYTES: usize = 512;
const PART_BYTES: usize = 128;
const GRID_SIDE: usize = 8;
const GRID_CELLS: usize = 32;

/// 公式是否适合在空闲许可内同步排完。
///
/// 限制源码、结构树、文本和矩阵规模；字体首次测量仍不可抢占，这不是耗时的硬保证。
/// 不符合边界的公式继续由前台按需排版，不改写其内容或显示效果。
pub fn idle_math(tex: &str) -> bool {
    tex.len() <= SOURCE_BYTES && bounded(&math::parse(tex))
}

pub(super) fn bounded(node: &Node) -> bool {
    Cost::default().node(node, 1)
}

#[derive(Default)]
struct Cost {
    nodes: usize,
    bytes: usize,
    cells: usize,
}

impl Cost {
    fn text(&mut self, text: &str) -> bool {
        self.bytes += text.len();
        text.len() <= PART_BYTES && self.bytes <= TEXT_BYTES
    }

    fn node(&mut self, node: &Node, depth: usize) -> bool {
        self.nodes += 1;
        if self.nodes > NODES || depth > DEPTH {
            return false;
        }
        let next = depth + 1;
        match node {
            Node::Sym(text, ..) | Node::Op(text, ..) | Node::Big(text, ..) | Node::Error(text) => {
                self.text(text)
            }
            Node::Row(nodes) => nodes.iter().all(|node| self.node(node, next)),
            Node::Frac(a, b, ..) => self.node(a, next) && self.node(b, next),
            Node::Sqrt(index, body) => {
                index.as_deref().is_none_or(|node| self.node(node, next)) && self.node(body, next)
            }
            Node::Scripts(base, over, under) | Node::Stack(base, over, under) => {
                self.node(base, next)
                    && over.as_deref().is_none_or(|node| self.node(node, next))
                    && under.as_deref().is_none_or(|node| self.node(node, next))
            }
            Node::XArrow(_, above, below) => {
                self.node(above, next) && below.as_deref().is_none_or(|node| self.node(node, next))
            }
            Node::Fenced(left, body, right) => {
                self.text(left) && self.text(right) && self.node(body, next)
            }
            Node::Accent(_, body)
            | Node::Style(_, body)
            | Node::Class(_, body)
            | Node::Boxed(body)
            | Node::Phantom(body) => self.node(body, next),
            Node::Color(color, body) => self.text(color) && self.node(body, next),
            Node::Space(_) => true,
            Node::Grid(grid) => {
                if grid.rows.len() > GRID_SIDE
                    || grid.align.len() > GRID_SIDE
                    || !self.text(&grid.left)
                    || !self.text(&grid.right)
                {
                    return false;
                }
                grid.rows.iter().all(|row| {
                    self.cells += row.len();
                    row.len() <= GRID_SIDE
                        && self.cells <= GRID_CELLS
                        && row.iter().all(|node| self.node(node, next))
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winc_preview::markdown::math::{Class, Font, Grid};

    fn symbol(text: &str) -> Node {
        Node::Sym(text.into(), Class::Ord, Font::Roman)
    }

    fn grid(rows: usize, cols: usize) -> Node {
        Node::Grid(Box::new(Grid {
            rows: vec![vec![Node::Space(1); cols]; rows],
            align: vec!['c'; cols],
            col_rules: Vec::new(),
            row_rules: Vec::new(),
            left: String::new(),
            right: String::new(),
            gap: true,
            display: false,
        }))
    }

    #[test]
    fn common_formulas_and_small_matrices_fit_idle_work() {
        for tex in [
            "x^2 + y^2 = z^2",
            r"\frac{a+b}{c} + \sqrt{x}",
            r"\sum_{i=1}^{n} i",
            r"a \xrightarrow[b]{c} d",
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}",
        ] {
            assert!(idle_math(tex), "{tex}");
        }
        assert!(!idle_math(&" ".repeat(SOURCE_BYTES + 1)));
        assert!(!idle_math(&format!(
            r"\text{{{}}}",
            "x".repeat(PART_BYTES + 1)
        )));
    }

    #[test]
    fn structure_text_and_grid_limits_are_independent() {
        assert!(bounded(&Node::Row(vec![Node::Space(1); NODES - 1])));
        assert!(!bounded(&Node::Row(vec![Node::Space(1); NODES])));
        let mut nested = Node::Space(1);
        for _ in 1..DEPTH {
            nested = Node::Boxed(Box::new(nested));
        }
        assert!(bounded(&nested));
        assert!(!bounded(&Node::Boxed(Box::new(nested))));
        let part = symbol(&"x".repeat(PART_BYTES));
        assert!(bounded(&Node::Row(vec![
            part.clone();
            TEXT_BYTES / PART_BYTES
        ])));
        assert!(!bounded(&Node::Row(vec![
            part;
            TEXT_BYTES / PART_BYTES + 1
        ])));
        let long_label = "x".repeat(PART_BYTES + 1);
        for tex in [
            format!(r"\xrightarrow{{\text{{{long_label}}}}}"),
            format!(r"\xrightarrow[\text{{{long_label}}}]{{a}}"),
        ] {
            assert!(!idle_math(&tex), "上下标签都必须遵守文本预算");
        }
        assert!(bounded(&grid(4, 8)));
        assert!(!bounded(&grid(5, 8)));
        assert!(!bounded(&grid(9, 1)));
        assert!(!bounded(&grid(1, 9)));
        assert!(!bounded(&Node::Row(vec![grid(3, 8), grid(2, 8)])));
    }
}
