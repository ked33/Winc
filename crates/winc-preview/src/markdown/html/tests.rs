//! 图片必须映射到完整原文写法，供预览中的选取与原子删除使用。

use crate::markdown::{Block, IMAGE_MARK, Inline, parse};

fn image_sources(source: &str) -> Vec<&str> {
    fn inline<'a>(source: &'a str, base: usize, inline: &Inline, found: &mut Vec<&'a str>) {
        for ((at, _), image) in inline.text.match_indices(IMAGE_MARK).zip(&inline.images) {
            let start = base + inline.source_of(at).expect("图片必须有原文起点");
            let end = start + image.source_len as usize;
            found.push(
                source
                    .get(start..end)
                    .expect("图片范围必须位于原文字节边界"),
            );
        }
    }
    fn block<'a>(source: &'a str, base: usize, node: &Block, found: &mut Vec<&'a str>) {
        match node {
            Block::Paragraph(text) | Block::Heading(_, text) => inline(source, base, text, found),
            Block::Quote(_, blocks) | Block::Footnote(_, blocks) => {
                for node in blocks {
                    block(source, base, node, found);
                }
            }
            Block::List(_, items) => {
                for item in items {
                    for node in &item.blocks {
                        block(source, base, node, found);
                    }
                }
            }
            Block::Table(_, rows, _) => {
                for row in rows {
                    for text in row {
                        inline(source, base, text, found);
                    }
                }
            }
            Block::Details {
                summary, blocks, ..
            } => {
                inline(source, base, summary, found);
                for node in blocks {
                    block(source, base, node, found);
                }
            }
            _ => {}
        }
    }
    let doc = parse(source);
    let mut found = Vec::new();
    for (node, range) in doc.blocks.iter().zip(&doc.ranges) {
        block(source, range.start, node, &mut found);
    }
    found
}

#[test]
fn html_image_source_contains_the_complete_tag() {
    let image =
        r#"<img src="./assets/image77.png" alt="image-20250428135113677" style="zoom:25%;"/>"#;
    assert_eq!(image_sources(image), [image]);
    assert_eq!(image_sources(&format!("前 {image} 后\n")), [image]);
    let doc = parse(image);
    let Block::Paragraph(inline) = &doc.blocks[0] else {
        panic!("图片必须形成段落");
    };
    assert_eq!(inline.images[0].zoom, Some(25));
}

#[test]
fn markdown_and_html_image_forms_keep_their_own_source_ranges() {
    let cases = [
        ("前 ![标志](logo.svg) 后", "![标志](logo.svg)"),
        (
            "前 ![标志](<logo.svg> \"标题\") 后",
            "![标志](<logo.svg> \"标题\")",
        ),
        (
            "前 ![标志](folder/logo(1).svg) 后",
            "![标志](folder/logo(1).svg)",
        ),
        (
            "前 ![标志|300x200](logo.svg) 后",
            "![标志|300x200](logo.svg)",
        ),
        ("[![标志](logo.svg)](target.md)", "![标志](logo.svg)"),
        ("![标志][图]\n\n[图]: logo.svg\n", "![标志][图]"),
        ("![标志][]\n\n[标志]: logo.svg\n", "![标志][]"),
        ("![标志]\n\n[标志]: logo.svg\n", "![标志]"),
        ("前 <img src='logo.svg'> 后", "<img src='logo.svg'>"),
        ("前 <IMG src='logo.svg' /> 后", "<IMG src='logo.svg' />"),
        (
            "| 图片 |\n|---|\n| <img src='logo.svg'/> |\n",
            "<img src='logo.svg'/>",
        ),
        (
            "<picture><source media='dark' srcset='dark.svg'><img src='logo.svg'></picture>\n",
            "<img src='logo.svg'>",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(image_sources(source), [expected], "{source}");
    }
}

#[test]
fn collapsed_image_references_include_only_the_consumed_brackets() {
    let cases = [
        ("![标志][] 后", "![标志][]", " 后"),
        ("![标志][][] 后", "![标志][]", "[] 后"),
        ("![标志][] [] 后", "![标志][]", " [] 后"),
        ("![标志] [] 后", "![标志]", " [] 后"),
        ("![标志](logo.svg)[] 后", "![标志](logo.svg)", "[] 后"),
        ("![标志][图][] 后", "![标志][图]", "[] 后"),
    ];
    for (body, image, trailing) in cases {
        let source = format!("{body}\n\n[标志]: logo.svg\n[图]: logo.svg\n");
        assert_eq!(image_sources(&source), [image], "{body}");
        let doc = parse(&source);
        let Block::Paragraph(inline) = &doc.blocks[0] else {
            panic!("图片和后文必须形成段落");
        };
        assert_eq!(inline.text, format!("{IMAGE_MARK}{trailing}"), "{body}");
        for shown in ["[]", "后"] {
            if let Some(at) = inline.text.find(shown) {
                let mapped = doc.ranges[0].start + inline.source_of(at).unwrap();
                let expected = source[image.len()..].find(shown).unwrap() + image.len();
                assert_eq!(mapped, expected, "{body}: {shown}");
            }
        }
    }
}

#[test]
fn escaped_brackets_after_an_image_stay_outside_its_source_range() {
    // pulldown-cmark 0.13.5 会把转义的 [] 当折叠引用跳过显示；这里验证删除依据的真实范围，
    // 不把上游未提供的文字事件作为本次范围修复的前提。
    let source = "![标志]\\[] 后\n\n[标志]: logo.svg\n";
    assert_eq!(image_sources(source), ["![标志]"]);
}

#[test]
fn html_image_ranges_ignore_comments_and_quoted_fake_tags() {
    let first = r#"<img alt="左 > 右" src='first.svg'/>"#;
    let second = r#"<IMG alt='上 > 下' src="second.svg">"#;
    let source = format!(
        "<div data-note='<img hidden>'>\n<!-- <img src='ignored.svg'> -->\n{first}{second}\n</div>\n"
    );
    assert_eq!(image_sources(&source), [first, second]);
    let doc = parse(&source);
    let Block::Paragraph(inline) = &doc.blocks[0] else {
        panic!("两张图片必须形成段落");
    };
    assert_eq!(inline.images[0].alt, "左 > 右");
    assert_eq!(inline.images[1].alt, "上 > 下");
    assert_eq!(inline.text, format!("{IMAGE_MARK}{IMAGE_MARK}"));
}

#[test]
fn multiline_html_image_ranges_include_original_container_prefixes() {
    for newline in ["\n", "\r\n"] {
        let image = "<img\n src='logo.svg'\n alt='左 > 右'\n style='zoom:25%;' />";
        for prefix in ["", "> ", "  "] {
            let image = image.replace('\n', &format!("{newline}{prefix}"));
            let (open, close) = if prefix == "  " {
                ("- <div>", "  </div>")
            } else if prefix == "> " {
                ("> <div>", "> </div>")
            } else {
                ("<div>", "</div>")
            };
            let source = format!("{open}{newline}{prefix}{image}{newline}{close}{newline}");
            assert_eq!(image_sources(&source), [image.as_str()], "{source}");

            // 行内 HTML 由单个事件提供，折行时同样会省略引用和列表前缀。
            let before = match prefix {
                "> " => "> 前 ",
                "  " => "- 前 ",
                _ => "前 ",
            };
            let source = format!("{before}{image} 后{newline}");
            assert_eq!(image_sources(&source), [image.as_str()], "{source}");
        }
    }
}

#[test]
fn image_attributes_preserve_unquoted_urls_and_ignore_quoted_fake_attributes() {
    use crate::data_image::ImageUrl;
    for (source, url) in [
        (
            "<img src=data:image/png;base64,//// alt=图片>",
            "data:image/png;base64,////",
        ),
        (
            "<img src=https://host/path/image.png />",
            "https://host/path/image.png",
        ),
        (
            "<img alt=\" src='https://host/fake.png'\" src='https://host/real.png'>",
            "https://host/real.png",
        ),
        (
            "<IMG\r\n ALT='图 > 片'\r\n SRC = \"data:image/png;base64,////\"\r\n/>",
            "data:image/png;base64,////",
        ),
        (
            "<img SRC='data:image/svg+xml;base64,PHN2Zy8+' />",
            "data:image/svg+xml;base64,PHN2Zy8+",
        ),
    ] {
        let parsed = parse(source);
        let Block::Paragraph(inline) = &parsed.blocks[0] else {
            panic!("图片标签应形成段落: {source}");
        };
        assert_eq!(inline.images.len(), 1, "{source}");
        assert_eq!(inline.images[0].url, ImageUrl::from(url), "{source}");
        assert_eq!(image_sources(source), [source]);
    }
}

#[test]
fn picture_srcset_candidate_ends_at_any_html_whitespace() {
    for whitespace in [" ", "\t", "\r\n"] {
        let source = format!(
            "<picture><source media='light' srcset='https://host/first.png{whitespace}1x, https://host/second.png 2x'><img src='fallback.png'></picture>"
        );
        let parsed = parse(&source);
        let Block::Paragraph(inline) = &parsed.blocks[0] else {
            panic!("picture 应形成图片段落");
        };
        assert_eq!(
            inline.images[0].url, "https://host/first.png",
            "{whitespace:?}"
        );
    }
}

#[test]
fn standalone_multiline_image_closing_lines_keep_the_image_and_source_range() {
    for ending in ["\n", "\r\n"] {
        for close in [">", " >", "  >", "/>"] {
            for prefix in ["", "> ", "  "] {
                let tag = format!(
                    "<IMG{ending}{prefix} src='data:image/png;base64,////'{ending}{prefix} alt='左 > 右'{ending}{prefix}{close}"
                );
                let before = match prefix {
                    "> " => "> 前 ",
                    "  " => "- 前 ",
                    _ => "前 ",
                };
                for source in [
                    format!("{before}{tag}{ending}{ending}后文{ending}"),
                    format!("{prefix}{tag}{ending}"),
                ] {
                    // 列表缩进本身不是一个容器，独立样例仍是合法的缩进段落。
                    assert_eq!(image_sources(&source), [tag.as_str()], "{source}");
                    let doc = parse(&source);
                    let mut urls = Vec::new();
                    doc.visit_image_urls(|url| urls.push(url.clone()));
                    assert_eq!(
                        urls,
                        [crate::data_image::ImageUrl::from(
                            "data:image/png;base64,////"
                        )],
                        "{source}"
                    );
                }
            }
        }
    }
}

#[test]
fn multiline_image_protection_keeps_literal_and_incomplete_input_unchanged() {
    for source in [
        "```html\n<img\n src='a.png'\n>\n```\n",
        "    <img\n     src='a.png'\n    >\n",
        "`<img src='a.png'>`\n",
        "<!-- <img\n src='a.png'\n> -->\n",
        "\\<img\n src='a.png'\n>\n",
        "<img\n src='a.png'\n\n> 引用\n",
        "<img\n src='unclosed\n>\n",
        "正文\n> 引用\n",
        "<div data-note=\"<img\n src='a.png'\n>\"></div>\n",
    ] {
        assert!(super::multiline::mask(source).0.is_none(), "{source}");
        assert!(image_sources(source).is_empty(), "{source}");
    }
}
