//! 可编辑预览始终隐藏语法标记，保留样式、源位置、输入空白和组字。

use super::*;

#[test]
fn active_layout_waits_for_generated_blocks_instead_of_showing_their_source() {
    for text in [
        "[ToC]",
        "[[toc]]",
        "<div><p>First paragraph.</p><p>Second paragraph.</p></div>",
        "<!-- Hidden comment. -->",
    ] {
        assert!(reveal_pending(text, Some(2), None).is_none(), "{text}");
    }
    assert!(reveal_pending("An <u>inline</u> tag", Some(4), None).is_some());
}

/// 返回光标位于 `text` 的 `|` 处时显示的文字，标记用 `‹›` 括起。
fn shown(text: &str) -> String {
    let caret = text.find('|').unwrap();
    let text = text.replace('|', "");
    let (Block::Paragraph(inline) | Block::Heading(_, inline)) = reveal(&text, Some(caret), None)
    else {
        panic!();
    };
    let mut out = String::new();
    for (range, style) in inline.runs() {
        let part = &inline.text[range];
        if style.has(Style::SYNTAX) {
            out.push_str(&format!("‹{part}›"));
        } else {
            out.push_str(part);
        }
    }
    out
}

#[test]
fn touching_elements_keeps_their_markers_hidden() {
    // 未接触任何元素时，显示结果即排版后的文字。
    assert_eq!(shown("|默认 **关** 和 `x`"), "默认 关 和 x");
    assert_eq!(shown("默认 **关|** 和 `x`"), "默认 关 和 x");
    assert_eq!(shown("默认 **关** 和 |`x`"), "默认 关 和 x");
    assert_eq!(shown("见 [文档|](a.md)。"), "见 文档。");
    // 嵌套元素的各层标记始终隐藏。
    assert_eq!(shown("**粗 *斜|* 粗**"), "粗 斜 粗");
    // 标题的 `#` 在光标接触时同样隐藏。
    assert_eq!(shown("## 标|题"), "标题");
    assert_eq!(shown("|## 标题"), "标题");
    // 行内公式仍可切入原文编辑，不改变已有的数学编辑行为。
    assert_eq!(shown("设 $x|^2$。"), "设 ‹$›x^2‹$›。");
    // 图片保持排版，不插入网址或额外一行。
    let mark = super::super::IMAGE_MARK;
    assert_eq!(shown("|![图](a.png)"), mark.to_string());
    assert_eq!(shown("见 ![图](a.png) |尾"), format!("见 {mark} 尾"));
}

#[test]
fn cjk_emphasis_markers_stay_hidden_when_touched() {
    assert_eq!(shown("前|字**“引号”**后"), "前字“引号”后");
    assert_eq!(shown("前字**“引|号”**后"), "前字“引号”后");
}

#[test]
fn cjk_emphasis_keeps_both_repaired_pairs_styled_and_mapped() {
    let source = "他说**“好”**，我说**“不”**。";
    for caret in [0, source.find('好').unwrap(), source.find('不').unwrap()] {
        let Block::Paragraph(inline) = reveal(source, Some(caret), None) else {
            panic!("应保留段落");
        };
        assert_eq!(inline.text, "他说“好”，我说“不”。");
        let strong: Vec<_> = inline
            .runs()
            .filter(|(_, style)| style.has(Style::STRONG))
            .map(|(range, _)| &inline.text[range])
            .collect();
        assert_eq!(strong, ["“好”", "“不”"]);
        for c in ['好', '不'] {
            assert_eq!(
                inline.char_source_of(inline.text.find(c).unwrap()),
                source.find(c)
            );
        }
    }
}

#[test]
fn continuation_lines_drop_container_markers() {
    // 续行的 `>` 和缩进不显示，软换行照原文换行；文字与原文逐字对照。
    let text = "一 **二**\n> 三";
    let Block::Paragraph(inline) = reveal(text, Some(0), None) else {
        panic!();
    };
    assert_eq!(inline.text, "一 二\n三");
    let three = inline.text.find('三').unwrap();
    assert_eq!(inline.source_of(three), text.find('三'));
    let two = inline.text.find('二').unwrap();
    assert_eq!(inline.source_of(two), text.find('二'));
    // 输入法组字排在光标处，其后的文字向后移动。
    let Block::Paragraph(inline) = reveal("甲乙", Some(3), Some("丙")) else {
        panic!();
    };
    assert_eq!(inline.text, "甲丙乙");
    // 组字的字都对应光标的原文位置，其后的文字仍按原文对照。
    assert_eq!(inline.char_source_of("甲".len()), Some(3));
    assert_eq!(inline.char_source_of("甲丙".len()), Some(3));
    // 已输入为其他种类的块（尚未重新解析）时逐字显示。
    let Block::Paragraph(inline) = reveal("- 一\n- 二", Some(0), None) else {
        panic!();
    };
    assert_eq!(inline.text, "- 一\n- 二");
}

#[test]
fn highlight_markers_stay_hidden_when_touched() {
    // 光标在高亮里或标记中：两个 `==` 都保持隐藏。
    assert_eq!(shown("前面 ==高|亮== 后面"), "前面 高亮 后面");
    assert_eq!(shown("前面 =|=高亮== 后面"), "前面 高亮 后面");
    assert_eq!(shown("前面 ==高亮==| 后面"), "前面 高亮 后面");
    // 光标在别处：标记不显示。
    assert_eq!(shown("前面| ==高亮== 后面"), "前面 高亮 后面");
    // 不成对的 `==` 是文字。
    assert_eq!(shown("前面 == 高|亮 后面"), "前面 == 高亮 后面");
    // 转义的 `\==` 是文字，不随光标显示为标记。
    assert_eq!(shown("前面 \\==高|亮== 后面"), "前面 ==高亮== 后面");
}

#[test]
fn trailing_spaces_show_at_the_caret() {
    assert_eq!(shown("风格 |"), "风格 ");
    assert_eq!(shown("风格|  "), "风格  ");
    assert_eq!(shown("|风格 "), "风格");
    assert_eq!(shown("甲 |\n乙"), "甲 \n乙");
    assert_eq!(shown("|甲 \n乙"), "甲\n乙");
    // 段首的空格和紧贴行内标记的行尾空格在光标接触时同样显示；续行的缩进不显示。
    assert_eq!(shown(" |风格"), " 风格");
    assert_eq!(shown("风格 **粗**| "), "风格 粗 ");
    assert_eq!(shown("风格 **粗|** "), "风格 粗");
    assert_eq!(shown("甲\n  |乙"), "甲\n乙");
}

/// 隐藏标记后字节映射与样式仍对应源文档；在格式边缘组字也不会带出标记。
#[test]
fn hidden_markers_preserve_source_positions_styles_and_preedit() {
    let text = "## **粗体** 和 `code` 与 [链接](https://a.dev)";
    for caret in text.char_indices().map(|(at, _)| at).chain([text.len()]) {
        let Block::Heading(2, inline) = reveal(text, Some(caret), None) else {
            panic!("标题应保留样式");
        };
        assert_eq!(inline.text, "粗体 和 code 与 链接");
        assert!(!inline.runs().any(|(_, style)| style.has(Style::SYNTAX)));
        for word in ["粗体", "code", "链接"] {
            assert_eq!(
                inline.source_of(inline.text.find(word).unwrap()),
                text.find(word)
            );
        }
        assert!(inline.runs().any(|(_, style)| style.has(Style::STRONG)));
        assert!(inline.runs().any(|(_, style)| style.has(Style::CODE)));
    }
    for (text, at, expected) in [
        ("**甲乙**", 5, "甲中乙"),
        ("`甲乙`", 4, "甲中乙"),
        ("## 标题", 3, "中标题"),
    ] {
        let (Block::Paragraph(inline) | Block::Heading(_, inline)) =
            reveal(text, Some(at), Some("中"))
        else {
            panic!();
        };
        assert_eq!(inline.text, expected);
        let inserted = inline.text.find('中').unwrap();
        assert_eq!(inline.char_source_of(inserted), Some(at));
        assert!(
            inline
                .runs()
                .any(|(range, style)| range.contains(&inserted) && style.has(Style::UNDERLINE))
        );
    }
}

#[test]
fn long_trailing_whitespace_is_preserved_only_at_the_caret() {
    let text = format!("正文{}", " ".repeat(16_384));
    let Block::Paragraph(inline) = reveal(&text, Some(text.len()), None) else {
        panic!()
    };
    assert_eq!(inline.text, text);
    let Block::Paragraph(inline) = reveal(&text, Some(0), None) else {
        panic!()
    };
    assert_eq!(inline.text, "正文");
}

#[test]
fn generated_text_keeps_its_source_anchor_without_showing_markup() {
    for (text, shown) in [
        (":tada:", "🎉"),
        ("&amp;", "&"),
        ("![图](a.png)", "\u{FFFC}"),
    ] {
        for caret in [0, text.len()] {
            let Block::Paragraph(inline) = reveal(text, Some(caret), None) else {
                panic!()
            };
            assert_eq!(inline.text, shown);
            assert_eq!(inline.char_source_of(0), Some(0), "{text}");
            assert!(!inline.map.is_empty());
        }
        let Block::Paragraph(inline) = reveal(text, Some(0), Some("中")) else {
            panic!()
        };
        assert_eq!(inline.text, format!("中{shown}"));
        assert_eq!(inline.char_source_of(0), Some(0));
        assert_eq!(inline.char_source_of("中".len()), Some(0));
    }
}

#[test]
fn list_leaf_ranges_keep_opening_inline_html_styles_when_revealed() {
    for source in [
        "<u>中文 English</u>\n",
        "- <u>中文 English</u>\n- 后文\n",
        "+ <u>中文 English</u>\n+ 后文\n",
        "* <u>中文 English</u>\n* 后文\n",
        "- <u>中文 English</u>\n\n- 后文\n",
        "- 父项\n  - <u>中文 English</u>\n",
        "> - <u>中文 English</u>\n",
        "- <u><b>中文 English</b></u>\n",
    ] {
        let parsed = parse(source);
        let start = source.find("中文").unwrap();
        let leaf = parsed
            .leaves
            .iter()
            .find(|leaf| leaf.range.contains(&start))
            .unwrap();
        assert!(leaf.prose, "{source}");
        assert_eq!(leaf.range.start, source.find("<u>").unwrap(), "{source}");
        let text = &source[leaf.range.clone()];
        for caret in text.char_indices().map(|(at, _)| at).chain([text.len()]) {
            let Block::Paragraph(inline) = reveal(text, Some(caret), None) else {
                panic!("段落应保持排版：{source}");
            };
            assert_eq!(inline.text, "中文 English", "{source}");
            for word in ["中文", "English"] {
                let at = inline.text.find(word).unwrap();
                assert_eq!(inline.source_of(at), text.find(word), "{source}");
                let (_, style) = inline
                    .runs()
                    .find(|(range, _)| range.contains(&at))
                    .unwrap();
                assert!(style.has(Style::UNDERLINE), "光标 {caret}：{source}");
                if source.contains("<b>") {
                    assert!(style.has(Style::STRONG));
                }
            }
        }
    }
}

#[test]
fn empty_inline_html_tags_keep_the_existing_empty_item_fallback() {
    for source in ["- <u></u>\n- 后文\n", "- <a id=\"anchor\"></a>\n- 后文\n"] {
        let parsed = parse(source);
        let [Block::List(_, items)] = parsed.blocks.as_slice() else {
            panic!();
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].blocks.len(), 1, "不因建立行内 HTML 叶子而多出段落");
        let Block::Paragraph(inline) = &items[0].blocks[0] else {
            panic!();
        };
        // 标签没有生成可见文字：沿用 empty_item 的原文回退，不是只有 `- ` 的空列表项。
        // 回退原文保留可编辑位置，不能误断言为空或为修复下划线而更改此行为。
        assert_eq!(inline.text, source.lines().next().unwrap(), "{source}");
        assert!(items[0].bare);
        let Block::Paragraph(inline) = &items[1].blocks[0] else {
            panic!();
        };
        assert_eq!(inline.text, "后文");
        assert!(!inline.runs().any(|(_, style)| style.has(Style::UNDERLINE)));
    }
    let parsed = parse("- \n- 后文\n");
    let [Block::List(_, items)] = parsed.blocks.as_slice() else {
        panic!();
    };
    let [Block::Paragraph(inline)] = items[0].blocks.as_slice() else {
        panic!();
    };
    assert!(inline.text.is_empty());
    assert!(!items[0].bare);
}

#[test]
fn parsed_inline_context_preserves_external_image_and_link_definitions() {
    let source = "前 ![**图片**][image] 和 [链接][link]\n\n[image]: data:image/png;base64,////\n[link]: https://example.test/path\n";
    let parsed = parse(source);
    let Block::Paragraph(original) = &parsed.blocks[0] else {
        panic!("引用图片和链接应在同一段落");
    };
    let text = source.split("\n\n").next().unwrap();
    for caret in text.char_indices().map(|(at, _)| at).chain([text.len()]) {
        let Block::Paragraph(shown) = reveal_with_inline(text, Some(caret), None, original, 0)
        else {
            panic!("上下文排版必须返回段落");
        };
        assert_eq!(shown.text, format!("前 {IMAGE_MARK} 和 链接"));
        assert_eq!(shown.images, original.images);
        assert_eq!(shown.links, original.links);
        for (at, _) in shown.text.char_indices() {
            assert_eq!(shown.char_source_of(at), original.char_source_of(at));
        }
    }
    let at = text.find("![").unwrap();
    let Block::Paragraph(shown) = reveal_with_inline(text, Some(at), Some("中"), original, 0)
    else {
        panic!();
    };
    assert_eq!(shown.text, format!("前 中{IMAGE_MARK} 和 链接"));
    assert_eq!(shown.char_source_of("前 ".len()), Some(at));
    assert_eq!(shown.char_source_of("前 中".len()), Some(at));
}

#[test]
fn parsed_table_cell_context_does_not_turn_inline_content_into_blocks() {
    for cell in [
        "- ![图片](data:image/png;base64,////)",
        "> <img src='data:image/png;base64,////'>",
        "<table><tr><td><img src='data:image/png;base64,////'></td></tr></table>",
        "![图片][image] [链接][link]",
    ] {
        let source = format!(
            "| 列 |\n|---|\n| {cell} |\n\n[image]: data:image/png;base64,////\n[link]: https://example.test\n"
        );
        let parsed = parse(&source);
        let Block::Table(_, rows, _) = &parsed.blocks[0] else {
            panic!("测试必须保持 GFM 表格");
        };
        let original = &rows[1][0];
        assert_eq!(original.images.len(), 1, "{cell}");
        let start = source.find(cell).unwrap() - parsed.ranges[0].start;
        for caret in cell.char_indices().map(|(at, _)| at).chain([cell.len()]) {
            let Block::Paragraph(shown) =
                reveal_with_inline(cell, Some(caret), None, original, start)
            else {
                panic!();
            };
            assert_eq!(shown.text, original.text, "{cell}, caret={caret}");
            assert_eq!(shown.images, original.images);
            assert_eq!(shown.links, original.links);
            for (at, _) in shown.text.char_indices() {
                assert_eq!(
                    shown.char_source_of(at).map(|s| s + start),
                    original.char_source_of(at)
                );
            }
        }
    }
}

#[test]
fn parsed_context_keeps_container_source_positions_and_typed_edge_spaces() {
    for ending in ["\n", "\r\n"] {
        let source = "> 前 ![图片][image]\n> 后 [链接][link]  \n\n[image]: data:image/png;base64,////\n[link]: https://example.test\n".replace('\n', ending);
        let parsed = parse(&source);
        let Block::Quote(_, blocks) = &parsed.blocks[0] else {
            panic!()
        };
        let Block::Paragraph(original) = &blocks[0] else {
            panic!()
        };
        let leaf = parsed.leaves.iter().find(|leaf| leaf.prose).unwrap();
        let text = source[leaf.range.clone()].trim_end_matches(['\n', '\r']);
        let start = leaf.range.start - parsed.ranges[0].start;
        let Block::Paragraph(shown) =
            reveal_with_inline(text, Some(text.len()), None, original, start)
        else {
            panic!()
        };
        assert!(
            shown.text.ends_with("链接  "),
            "{ending:?}: {:?}",
            shown.text
        );
        assert_eq!(shown.images.len(), 1);
        let at = shown.text.find('后').unwrap();
        assert_eq!(
            shown
                .char_source_of(at)
                .map(|offset| leaf.range.start + offset),
            source.find('后')
        );
        let at = text.find('后').unwrap();
        let Block::Paragraph(composed) =
            reveal_with_inline(text, Some(at), Some("中"), original, start)
        else {
            panic!()
        };
        assert!(composed.text.contains("中后"));
        let at = composed.text.find('中').unwrap();
        assert_eq!(
            composed
                .char_source_of(at)
                .map(|offset| leaf.range.start + offset),
            source.find('后')
        );
    }
}
