//! `markdown` 解析的测试：块与行内样式、表格与行内文字、HTML、脚注、数学与 mermaid 代码块。

use super::*;

fn paragraph(block: &Block) -> &Inline {
    match block {
        Block::Paragraph(inline) => inline,
        other => panic!("不是段落：{other:?}"),
    }
}

/// 各样式段的文字和样式标志。
fn spans(inline: &Inline) -> Vec<(&str, u16)> {
    inline
        .runs()
        .map(|(range, style)| (&inline.text[range], style.flags))
        .collect()
}

#[test]
fn cjk_emphasis_keeps_original_text_and_byte_offsets() {
    let text = "𠀀**«&amp;引号»**后";
    let doc = parse(text);
    let inline = paragraph(&doc.blocks[0]);
    assert_eq!(
        spans(inline),
        [("𠀀", 0), ("«&引号»", Style::STRONG), ("后", 0)]
    );
    for (at, c) in inline.text.char_indices() {
        let source = inline.char_source_of(at).unwrap() + doc.ranges[0].start;
        assert_eq!(source, text.find(c).unwrap(), "{c}");
        assert!(text[source..].starts_with(c), "{c}");
    }
}

#[test]
fn empty_table_cells_know_where_they_are() {
    // 引用中的表格：位置相对顶层块（引用）的起点。
    let text = "前\n\n> | a |  |\n> |---|---|\n> |  | b |\n";
    let doc = parse(text);
    let Block::Quote(_, blocks) = &doc.blocks[1] else {
        panic!("{:?}", doc.blocks[1]);
    };
    let Block::Table(_, rows, _) = &blocks[0] else {
        panic!("{:?}", blocks[0]);
    };
    let start = doc.ranges[1].start;
    // 空单元格位于左侧 `|` 之后一个空格处（规则同 `cells::cells`）。
    let at = |cell: &Inline| &text[start + cell.source - 2..start + cell.source];
    assert_eq!(at(&rows[0][1]), "| ");
    assert_eq!(at(&rows[1][0]), "| ");
    assert_eq!(text[start + rows[1][1].source..].chars().next(), Some('b'));
}

/// 表格里行内公式中的 `|` 不分隔单元格，Tab 跳过公式到下一格；与 GFM 相同，`\|` 仍是转义的
/// `|`。代码块中的示例、表格以外的公式不受影响。
#[test]
fn pipes_in_table_formulas_stay_in_the_cell() {
    let text = "| $|x|$ | Note |\n|---|---|\n| $2^{|W|}$ | end |\n| $\\|v\\|$ | x |\n";
    let doc = parse(text);
    let Block::Table(_, rows, _) = &doc.blocks[0] else {
        panic!("expected a table");
    };
    let expected = [("|x|", "Note"), ("2^{|W|}", "end"), ("|v|", "x")];
    assert_eq!(rows.len(), expected.len());
    for (row, (formula, neighbor)) in rows.iter().zip(expected) {
        assert_eq!(row.len(), 2);
        assert_eq!(row[0].text, formula);
        assert_ne!(row[0].runs[0].style.flags & Style::MATH, 0);
        assert_eq!(row[1].text, neighbor);
    }
    let target = cells::step(text, text.find('W').unwrap(), cells::Step::Next).unwrap();
    assert_eq!(&text[target.select], "end");

    let text = "```\n| $|x|$ |\n```\n\n$|y|$\n\n| h | note |\n|---|---|\n| $|z|$ | end |\n";
    let (masked, _) = table_math::mask(text);
    assert_eq!(masked.unwrap(), text.replace("|z|", ":z:"));
    assert!(table_math::formulas(r"| `$|x|$` | \$ | unmatched $ |").is_empty());
}

/// 回归：不同单元格中的 `$` 不应跨列配对并吞掉列分隔符 `|`。后紧跟数字的闭合 `$`（货币写法，
/// 如 `+$20`、`$10~$20`）在表格和正文中都不应误判为行内公式。
#[test]
fn currency_and_cross_cell_dollars_do_not_merge_cells_or_form_math() {
    // 货币 `$` 跨列：相邻两格分别含 `$80` 与 `+$20` 时不应合并，格内代码保持完整。
    let text = "| Item | Base | Discount | Note |\n\
                | :--- | :---: | :---: | :--- |\n\
                | A | $100 | $80 | use `opt` (+$20) |\n";
    let doc = parse(text);
    let Block::Table(_, rows, _) = &doc.blocks[0] else {
        panic!("expected a table");
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].len(), 4);
    assert_eq!(rows[1][1].text, "$100");
    assert_eq!(rows[1][2].text, "$80");
    assert_eq!(rows[1][3].text, "use opt (+$20)");
    assert!(
        rows[1]
            .iter()
            .flat_map(|cell| &cell.runs)
            .all(|run| run.style.flags & Style::MATH == 0)
    );
    assert!(
        rows[1][3]
            .runs
            .iter()
            .any(|run| run.style.flags & Style::CODE != 0)
    );
    let next = cells::step(text, text.find("80").unwrap(), cells::Step::Next).unwrap();
    assert_eq!(&text[next.select], "use `opt` (+$20)");

    // 非数字结尾的 `$` 跨列：受表格列数约束，同样不吞掉列分隔符，Tab 正常切到下一格。
    let cross = "| A | B |\n| --- | --- |\n| $10 | 20$ |\n";
    let doc = parse(cross);
    let Block::Table(_, rows, _) = &doc.blocks[0] else {
        panic!("expected a table");
    };
    assert_eq!(rows[1].len(), 2);
    assert_eq!(rows[1][0].text, "$10");
    assert_eq!(rows[1][1].text, "20$");
    assert!(
        rows[1]
            .iter()
            .flat_map(|cell| &cell.runs)
            .all(|run| run.style.flags & Style::MATH == 0)
    );
    let next = cells::step(cross, cross.find("10").unwrap(), cells::Step::Next).unwrap();
    assert_eq!(&cross[next.select], "20$");

    // 单元格少于表头的行：公式中的 `|` 仍不分隔单元格，Tab 在公式之后补齐缺少的一格。
    let short = "| A | B |\n| --- | --- |\n| $|x|$ |\n";
    let doc = parse(short);
    let Block::Table(_, rows, _) = &doc.blocks[0] else {
        panic!("expected a table");
    };
    assert_eq!(rows[1][0].text, "|x|");
    assert_ne!(rows[1][0].runs[0].style.flags & Style::MATH, 0);
    let next = cells::step(short, short.find('x').unwrap(), cells::Step::Next).unwrap();
    assert_eq!(next.insert, Some((short.len() - 1, "  |".to_owned())));

    // 同一段落里的货币写法不形成公式，且不干扰同行内代码和真正的行内公式。
    let prose = "Range $10~$20, code `foo +$20`, math $x + 1$, and +$20$.\n";
    let doc = parse(prose);
    let p = paragraph(&doc.blocks[0]);
    assert_eq!(p.text, "Range $10~$20, code foo +$20, math x + 1, and +20.");
    let spans = |flag: u16| -> Vec<&str> {
        let mut start = 0;
        let mut out = Vec::new();
        for run in &p.runs {
            if run.style.flags & flag != 0 {
                out.push(&p.text[start..run.end]);
            }
            start = run.end;
        }
        out
    };
    assert_eq!(spans(Style::MATH), ["x + 1", "20"]);
    assert_eq!(spans(Style::CODE), ["foo +$20"]);
}

/// 回归：自动链接对每个候选都从头扫到这一段文字的末尾，去末尾的 `)` 时每去一个都重数括号，
/// `(www.(www.…` 和一长串 `)` 都是平方级，数十 KB 的一段文字能让预览长时间无响应。
#[test]
fn autolinking_long_runs_stays_linear() {
    let nested = format!("{}x.com\n", "(www.".repeat(20_000));
    let doc = parse(&nested);
    assert_eq!(paragraph(&doc.blocks[0]).links, ["http://www.x.com"]);
    let closes = format!("www.a.com{}\n", ")".repeat(50_000));
    let doc = parse(&closes);
    assert_eq!(paragraph(&doc.blocks[0]).links, ["http://www.a.com"]);
}

/// 第 `block` 个顶层块的行内文字 `inline` 中，`shown` 第一次出现处在原文中的字节偏移。
fn source_of(doc: &Markdown, block: usize, inline: &Inline, shown: &str) -> usize {
    let at = inline.text.find(shown).expect("文字中没有");
    doc.ranges[block].start + inline.source_of(at).expect("没有对照")
}

#[test]
fn inline_text_maps_back_to_the_source() {
    let cases = [
        // 跳过样式标记、链接地址和转义；中文之间的软换行不生成空格，其后的文字仍能对应到原文。
        ("# 标题\n\n第一段 **粗体** 文字", 1, "文字"),
        ("第一段\n第二行", 0, "第二行"),
        ("> 引用\n> 第二行", 0, "第二行"),
        ("[链接](https://example.com/a) 之后", 0, "之后"),
        ("a\\*b* 星号之后", 0, "星号之后"),
        ("前 :tada: 后", 0, "后"),
        ("`code` 与 $x^2$ 之后", 0, "之后"),
        ("前面\n\n- 一\n- 二\n  续行", 1, "续行"),
    ];
    for (text, block, shown) in cases {
        let doc = parse(text);
        let inline = match &doc.blocks[block] {
            Block::Paragraph(inline) | Block::Heading(_, inline) => inline,
            Block::Quote(_, blocks) => paragraph(&blocks[0]),
            Block::List(_, items) => paragraph(items.last().unwrap().blocks.last().unwrap()),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            source_of(&doc, block, inline, shown),
            text.find(shown).unwrap(),
            "{text}"
        );
    }
}

#[test]
fn code_lines_map_back_to_the_source() {
    let text = "段落\n\n> ```rust\n> let a = 1;\n> let b = 2;\n> ```\n";
    let doc = parse(text);
    let Block::Quote(_, blocks) = &doc.blocks[1] else {
        panic!("{:?}", doc.blocks);
    };
    let Block::Code {
        text: code, map, ..
    } = &blocks[0]
    else {
        panic!("{blocks:?}");
    };
    let at = code.find("let b").unwrap();
    let source = doc.ranges[1].start + map.source(at).unwrap();
    assert_eq!(source, text.find("let b").unwrap());
}

#[test]
fn deep_containers_are_flattened() {
    fn depth(blocks: &[Block]) -> usize {
        let inner = |b: &Block| match b {
            Block::Quote(_, blocks)
            | Block::Footnote(_, blocks)
            | Block::Details { blocks, .. } => 1 + depth(blocks),
            Block::List(_, items) => 1 + items.iter().map(|i| depth(&i.blocks)).max().unwrap_or(0),
            _ => 0,
        };
        blocks.iter().map(inner).max().unwrap_or(0)
    }
    // 回归：两万层 `>`、数百层缩进的列表、两万层 HTML 的 `<blockquote>`，在收缩容量、
    // 调整原文位置、比较和释放时使后台线程（2 MB）栈溢出。超过上限的部分不再嵌套，文字仍然保留。
    let lists: String = (0..300)
        .map(|i| format!("{}- x{i}\n", "  ".repeat(i)))
        .collect();
    for text in [
        format!("{} deep\n", ">".repeat(20_000)),
        lists,
        format!("{}\n\ndeep\n", "<blockquote>".repeat(20_000)),
    ] {
        let (depth, same) = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let doc = parse(&text);
                (depth(&doc.blocks), doc.blocks.clone() == doc.blocks)
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(depth <= MAX_NESTING && same, "{depth}");
    }
    let doc = parse(&format!("{} deep\n", ">".repeat(200)));
    let mut blocks = &doc.blocks;
    while let [Block::Quote(_, inner)] = blocks.as_slice() {
        blocks = inner;
    }
    assert_eq!(paragraph(&blocks[0]).text, "deep");
}

#[test]
fn toc_marker_becomes_a_nested_list_of_heading_links() {
    let md = parse("# 概述\n\n[TOC]\n\n## 安装 winc\n\n### 下载\n\n## 使用\n\n正文\n");
    let Block::List(None, items) = &md.blocks[1] else {
        panic!("[TOC] 没有换成目录：{:?}", md.blocks[1]);
    };
    // 「概述」一项，其下是「安装 winc」（含「下载」）和「使用」。
    assert_eq!(items.len(), 1);
    let link = |item: &Item| paragraph(&item.blocks[0]).links.clone();
    assert_eq!(link(&items[0]), [format!("{}概述", syntax::CONTENTS)]);
    let Block::List(None, children) = &items[0].blocks[1] else {
        panic!("没有子项");
    };
    assert_eq!(children.len(), 2);
    assert_eq!(
        link(&children[0]),
        [format!("{}安装-winc", syntax::CONTENTS)]
    );
    assert_eq!(link(&children[1]), [format!("{}使用", syntax::CONTENTS)]);
    let Block::List(None, grand) = &children[0].blocks[1] else {
        panic!("没有第三级");
    };
    assert_eq!(link(&grand[0]), [format!("{}下载", syntax::CONTENTS)]);

    // 没有标题时生成空目录，后面的正文保持可见。
    let none = parse("[TOC]\n\n正文\n");
    assert_eq!(none.toc_blocks, [0]);
    assert!(matches!(&none.blocks[0], Block::List(None, items) if items.is_empty()));
    assert_eq!(paragraph(&none.blocks[1]).text, "正文");
    // 双括号与大小写变体同样生成导航目录。
    let wiki = parse("# 标题\n\n[[toc]]\n");
    assert!(matches!(&wiki.blocks[1], Block::List(None, _)));
}

#[test]
fn block_markers_need_a_space_to_take_effect() {
    // 只有记号、后面没有空格：按文字显示，不成为列表项、标题、引用。
    for text in ["-", "1.", "   -", "  2)", "#", "##", ">"] {
        let doc = parse(text);
        let block = match &doc.blocks[0] {
            Block::List(_, items) => {
                assert!(items[0].bare, "{text}");
                &items[0].blocks[0]
            }
            block => block,
        };
        assert_eq!(paragraph(block).text, text);
        assert_eq!(paragraph(block).source_of(text.len()), Some(text.len()));
        assert_eq!(doc.leaves[0].range, 0..text.len(), "{text}");
    }
    // 输入空格之后生效。
    assert!(matches!(&parse("- ").blocks[0], Block::List(None, items) if !items[0].bare));
    assert!(matches!(&parse("# ").blocks[0], Block::Heading(1, _)));
    assert!(matches!(&parse("> ").blocks[0], Block::Quote(..)));
    // 有内容的项不受影响。
    assert!(matches!(&parse("- 甲\n- 乙").blocks[0], Block::List(None, items) if !items[1].bare));
}

#[test]
fn highlight_needs_a_well_formed_pair() {
    // 只有一个标记、中间是空白、或者标记连成三个 `=` 时都是普通文字。
    for text in ["a ==b", "a == b ==", "a == == b", "a === b"] {
        let doc = parse(text);
        let inline = paragraph(&doc.blocks[0]);
        assert!(inline.text.contains("=="), "{text}");
        assert!(
            inline.runs().all(|(_, style)| !style.has(Style::MARK)),
            "{text}"
        );
    }
    // 相邻的两段各算一段。
    let doc = parse("==一== 和 ==二==");
    let inline = paragraph(&doc.blocks[0]);
    assert_eq!(
        spans(inline),
        vec![("一", Style::MARK), (" 和 ", 0), ("二", Style::MARK)]
    );
    // 高亮可以跨行。
    let doc = parse("==跨\n行==");
    assert_eq!(
        spans(paragraph(&doc.blocks[0])),
        vec![("跨\n行", Style::MARK)]
    );
    let doc = parse("==跨  \n行==");
    assert_eq!(
        spans(paragraph(&doc.blocks[0])),
        vec![("跨\n行", Style::MARK)]
    );
    // 标记里面可以再套别的样式。
    let doc = parse("==**粗**文==");
    assert_eq!(
        spans(paragraph(&doc.blocks[0])),
        vec![("粗", Style::MARK | Style::STRONG), ("文", Style::MARK)]
    );
}

#[test]
fn highlight_skips_code_and_escaped_marks() {
    // 行内代码里的 `==` 是文字。
    let doc = parse("`==x==`");
    let inline = paragraph(&doc.blocks[0]);
    assert_eq!(inline.text, "==x==");
    assert_eq!(spans(inline), vec![("==x==", Style::CODE)]);
    // 转义的 `\==` 是文字，不成对。
    let doc = parse("a \\==b\\==");
    let inline = paragraph(&doc.blocks[0]);
    assert_eq!(inline.text, "a ==b==");
    assert!(inline.runs().all(|(_, style)| !style.has(Style::MARK)));
    // 转义的标记不参与配对：其前后的标记仍然成对。
    let doc = parse("==a\\==b==");
    assert_eq!(
        spans(paragraph(&doc.blocks[0])),
        vec![("a==b", Style::MARK)]
    );
    // 两个反斜杠是转义的反斜杠，其后的 `==` 仍是标记。
    let doc = parse("\\\\==a==");
    assert_eq!(
        spans(paragraph(&doc.blocks[0])),
        vec![("\\", 0), ("a", Style::MARK)]
    );
}

/// 列表中多出的空行：单个空行只是松散列表的分隔。顶层两项之间多出的空行各成一个顶层空段落，
/// 列表在那里分段，有序列表下面一段的序号接着上一段（按 `CommonMark` 仍是一个列表）；项里面
/// 多出的空行归在那一项里。代码块里的空行属于代码。
#[test]
fn extra_blank_lines_inside_lists_become_empty_paragraphs() {
    let loose = "- 甲\n\n- 乙\n";
    let md = parse(loose).with_blank_lines(loose);
    assert_eq!((md.blocks.len(), md.leaves.len()), (1, 2));

    let text = "- 追踪\n- 监控\n\n\n\n- 调试\n- 评估\n";
    let md = parse(text).with_blank_lines(text);
    let empty = |b: &Block| matches!(b, Block::Paragraph(i) if i.text.is_empty());
    let [Block::List(None, upper), a, b, Block::List(None, lower)] = md.blocks.as_slice() else {
        panic!("{:?}", md.blocks);
    };
    assert_eq!((upper.len(), lower.len()), (2, 2));
    assert!(empty(a) && empty(b));
    let first = text.find("\n\n\n\n").unwrap() + 2;
    let blanks: Vec<usize> = (md.leaves.iter())
        .filter(|l| l.range.is_empty())
        .map(|l| l.range.start)
        .collect();
    assert_eq!(blanks, [first, first + 1]);
    assert!(md.leaves.is_sorted_by_key(|l| l.range.start));

    // 下面一段的序号接着上一段，不按原文写的 `1.` 重新开始。
    let ordered = "1. aa\n2. ff\n\n\n1. dd\n2. ff\n";
    let md = parse(ordered).with_blank_lines(ordered);
    let [
        Block::List(Some(1), upper),
        blank,
        Block::List(Some(3), lower),
    ] = md.blocks.as_slice()
    else {
        panic!("{:?}", md.blocks);
    };
    assert_eq!((upper.len(), lower.len()), (2, 2));
    assert!(empty(blank));

    let fenced = "- 甲\n\n  ```rust\n  fn a() {}\n\n\n  fn b() {}\n  ```\n\n- 乙\n";
    let md = parse(fenced).with_blank_lines(fenced);
    assert_eq!(md.blocks.len(), 1);
    assert!(md.leaves.iter().all(|l| !l.range.is_empty()));

    // 记号的写法各异时也找得到分段处：空的围栏代码块、0 到 3 个空格的缩进、空记号下的子列表。
    for (text, parts) in [
        ("- ```\n  ```\n\n\n- 乙\n", (1, 1)),
        ("- 甲\n\n\n- ```\n  ```\n- 乙\n", (1, 2)),
        ("1. a\n\n\n 1. b\n", (1, 1)),
        ("- a\n\n\n-\n\n  - sub\n", (1, 2)),
    ] {
        let md = parse(text).with_blank_lines(text);
        let [Block::List(_, upper), blank, Block::List(_, lower)] = md.blocks.as_slice() else {
            panic!("{text:?}: {:?}", md.blocks);
        };
        assert_eq!((upper.len(), lower.len()), parts, "{text:?}");
        assert!(empty(blank), "{text:?}");
    }

    // 嵌套列表中多出的空行插在内层的项里，不分开外层的列表。
    let nested = "- 外一\n  - 内一\n\n\n  - 内二\n- 外二\n";
    let md = parse(nested).with_blank_lines(nested);
    let [Block::List(None, outer)] = md.blocks.as_slice() else {
        panic!("{:?}", md.blocks);
    };
    let Block::List(None, inner) = &outer[0].blocks[1] else {
        panic!("{:?}", outer[0].blocks);
    };
    assert_eq!(inner[0].blocks.len(), 2);
    assert!(empty(&inner[0].blocks[1]));
}

/// 严格换行（#1228）：段落和列表项中的单个换行按空格连接，中日韩文字之间不加空格；行尾两个
/// 空格、反斜杠仍是换行。默认保留换行；局部重解析沿用解析时的方式。
#[test]
fn strict_soft_breaks_join_lines() {
    let text = "first\nsecond  \nthird\\\nfourth\n中文\n接着\n\n- one\n  two\n";
    let shown = |doc: &Markdown| {
        let Block::List(_, items) = &doc.blocks[1] else {
            panic!("expected a list");
        };
        (
            paragraph(&doc.blocks[0]).text.clone(),
            paragraph(&items[0].blocks[0]).text.clone(),
        )
    };
    let joined = parse_with(text, SoftBreaks::Joined);
    assert_eq!(
        shown(&joined),
        (
            "first second\nthird\nfourth 中文接着".into(),
            "one two".into()
        )
    );
    assert_eq!(
        shown(&parse(text)),
        (
            "first\nsecond\nthird\nfourth\n中文\n接着".into(),
            "one\ntwo".into()
        )
    );

    let mut local = joined;
    let next = text.replacen("first", "1st", 1);
    let edited = (0..5, 0..3);
    let line_of = |b: usize| next[..b].matches('\n').count();
    assert!(
        local
            .reparse_local(edited, (next.len(), usize::MAX), line_of, |r| next[r]
                .to_owned())
            .is_some()
    );
    assert_eq!(local, parse_with(&next, SoftBreaks::Joined));
}

#[test]
fn contents_requires_a_standalone_source_marker() {
    let source = "[TOC]\n\n[[tOc]]\n\nBefore [[TOC]] after\n\n`[toc]`\n\n";
    let parsed = parse(source);
    assert_eq!(parsed.toc_blocks, [0, 1]);
    for &index in &parsed.toc_blocks {
        assert!(matches!(&parsed.blocks[index], Block::List(None, items) if items.is_empty()));
    }
    assert!(paragraph(&parsed.blocks[2]).text.contains("Before"));
    assert_eq!(paragraph(&parsed.blocks[3]).text, "[toc]");
}

#[test]
fn contents_indices_follow_split_lists_and_visible_blank_lines() {
    let source = "\n- 第一项\n\n\n- 第二项\n\n[TOC]\n\n\n# 标题\n\n[[TOC]]\n";
    let parsed = parse(source).with_blank_lines(source);
    assert_eq!(parsed.toc_blocks.len(), 2);
    for &index in &parsed.toc_blocks {
        let marker = source[parsed.ranges[index].clone()].trim();
        assert!(matches!(marker, "[TOC]" | "[[TOC]]"), "{marker:?}");
        let Block::List(None, items) = &parsed.blocks[index] else {
            panic!("目录索引未指向目录块");
        };
        assert_eq!(
            paragraph(&items[0].blocks[0]).links,
            [format!("{}标题", syntax::CONTENTS)]
        );
    }
}

#[test]
fn only_a_leading_block_between_dashes_is_front_matter() {
    let doc = parse("---\ntitle: 标题\n---\n\n---\n正文\n---\n\n尾\n");
    assert!(
        matches!(doc.blocks[0], Block::Table(..)),
        "{:?}",
        doc.blocks
    );
    // 文中的一对 `---` 是分隔线与二级标题，其后内容照常解析。
    assert!(matches!(doc.blocks[1], Block::Rule(_)), "{:?}", doc.blocks);
    assert!(matches!(&doc.blocks[2], Block::Heading(2, h) if h.text == "正文"));
    assert_eq!(paragraph(&doc.blocks[3]).text, "尾");
}

#[test]
fn html_table_cells_keep_mermaid_blocks_and_code_runs() {
    let doc = parse(
        "<table><tr><th><h3>Head\n\n```mermaid\ngraph LR\n  A --> B\n```\n\nAfter\n\n</th><td><code> </code></td><td>Plain</td></tr></table>",
    );
    assert_eq!(doc.blocks.len(), 2, "{:?}", doc.blocks);
    assert!(matches!(&doc.blocks[0], Block::Code { lang, .. } if lang == "mermaid"));
    let Block::Table(_, rows, head) = &doc.blocks[1] else {
        panic!("{:?}", doc.blocks[1]);
    };
    assert!(head);
    assert_eq!(rows[0][0].text, "Head \nAfter");
    assert_eq!(rows[0][0].ids, vec!["head"]);
    assert_eq!(rows[0][1].text, " ");
    assert!(rows[0][1].runs.iter().any(|r| r.style.has(Style::CODE)));
    assert_eq!(rows[0][2].text, "Plain");
    assert!(rows[0][2].runs.iter().all(|r| !r.style.has(Style::STRONG)));
    assert!(
        doc.leaves
            .windows(2)
            .all(|w| w[0].range.end <= w[1].range.start)
    );
}
