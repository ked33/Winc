//! 与排版进度无关的文内锚点：按解析结果收集，供链接检查按解析代次缓存。

use std::collections::HashSet;

use super::{Block, Markdown, slug};

impl Markdown {
    /// 返回文档声明的锚点，不含链接地址的 `#`；键已转成小写，不依赖目标是否已排版或展开。
    ///
    /// 顶层标题沿用 [`Self::heading_keys`] 的同名编号；容器中的标题与排版一致，直接使用
    /// [`slug`]。HTML 锚点只读取段落和标题的 [`super::Inline::ids`]，不扫描源码或代码内容。
    /// 调用方应按解析结果缓存此集合，避免检查每个链接时重复遍历文档。
    pub fn anchor_keys(&self) -> HashSet<String> {
        let mut keys = self.heading_keys().into_iter().flatten().collect();
        collect(&self.blocks, false, &mut keys);
        keys
    }
}

fn collect(blocks: &[Block], nested: bool, keys: &mut HashSet<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(inline) | Block::Heading(_, inline) => {
                keys.extend(inline.ids.iter().cloned());
                if nested && matches!(block, Block::Heading(..)) {
                    keys.insert(slug(&inline.text));
                }
            }
            Block::Quote(_, blocks)
            | Block::Footnote(_, blocks)
            | Block::Details { blocks, .. } => collect(blocks, true, keys),
            Block::List(_, items) => {
                for item in items {
                    collect(&item.blocks, true, keys);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    #[test]
    fn html_ids_and_names_are_collected_from_the_parsed_document() {
        let doc = parse(
            "<a id=\"Category-1\"></a>\n\n## 音视频\n\n\
             正文 <a name=\"中文-Anchor\"></a>链接目标\n",
        );
        let expected: HashSet<String> = ["category-1", "音视频", "中文-anchor"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        assert_eq!(doc.anchor_keys(), expected);
    }

    #[test]
    fn anchors_inside_containers_exist_before_their_contents_are_laid_out() {
        let doc = parse(
            "> ## Quote Head\n>\n> <a id=\"quote-id\"></a>引用\n\n\
             - ## List Head\n\n  <a name=\"list-id\"></a>列表正文\n\n\
             <details>\n<summary>折叠内容</summary>\n\
             <h2><a id=\"detail-id\"></a>Hidden Head</h2>\n</details>\n\n\
             正文[^n]\n\n[^n]: 脚注 <a id=\"note-id\"></a>正文\n",
        );
        let keys = doc.anchor_keys();
        for key in [
            "quote-head",
            "quote-id",
            "list-head",
            "list-id",
            "hidden-head",
            "detail-id",
            "note-id",
        ] {
            assert!(keys.contains(key), "缺少容器中的锚点 {key}: {keys:?}");
        }
        assert!(!keys.contains("折叠内容"));
    }

    #[test]
    fn repeated_top_level_headings_keep_their_existing_keys() {
        let doc = parse("# Same\n\n> ## Same\n\n# Same\n\n## Same\n");
        let expected: HashSet<String> = ["same", "same-1", "same-2"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        assert_eq!(doc.anchor_keys(), expected);
    }

    #[test]
    fn code_samples_and_link_destinations_do_not_declare_anchors() {
        let doc = parse(
            "```html\n<a id=\"fenced\"></a>\n# Fake Heading\n```\n\n\
             `<a name=\"inline\"></a>` [不存在](#missing)\n\n\
             <a id=\"real\"></a>真实目标\n",
        );
        assert_eq!(doc.anchor_keys(), HashSet::from(["real".to_owned()]));
    }
}
