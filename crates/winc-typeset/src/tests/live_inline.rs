//! 活动正文、单元格复用文档解析环境；公式只展开自身叶子。

use super::*;

fn active(text: &str, caret: usize, pending: bool) -> Vec<(Out, f32)> {
    let parsed = winc_preview::markdown::parse(text);
    let leaf = parsed
        .leaves
        .iter()
        .find(|leaf| leaf.range.contains(&caret))
        .unwrap();
    let mut images = HashMap::new();
    parsed.visit_image_urls(|url| {
        images.insert(
            PathBuf::from(url.as_str()),
            ImageSlot::Ready {
                width: 120,
                height: 80,
                density: 1,
                picture: None,
                pixels: Vec::new(),
                drawing: Vec::new(),
            },
        );
    });
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    lay_sized_raw_in(
        &mut renderer,
        text,
        500.0,
        &images,
        (0.0, 0.0),
        16.0,
        &mut |range| {
            if !range.contains(&caret) {
                return None;
            }
            let mut raw = Raw::new(
                text[range.clone()].into(),
                leaf.range.start - range.start..leaf.range.end - range.start,
                leaf.range.end - range.start,
                Drift::NONE,
                caret - range.start,
                leaf.prose,
                None,
            );
            raw.table = leaf.table;
            raw.pending = pending;
            Some(raw)
        },
    )
}

fn visible(laid: &[(Out, f32)]) -> String {
    laid.iter()
        .flat_map(|(out, _)| texts(out).into_iter().map(|(_, _, _, text)| text))
        .collect()
}

fn image_count(laid: &[(Out, f32)]) -> usize {
    laid.iter()
        .flat_map(|(out, _)| &out.items)
        .filter(|item| matches!(item, Item::Image { .. }))
        .count()
}

#[test]
fn external_image_and_link_references_remain_rendered() {
    for pending in [false, true] {
        let text = "# [label][link] ![image][picture]\n\n[link]: https://example.com\n[picture]: data:image/png;base64,Zm9v\n";
        let laid = active(text, text.find("label").unwrap(), pending);
        let shown = visible(&laid);
        assert!(shown.contains("label"));
        assert!(!shown.contains("[link]"));
        assert!(!shown.contains("![image]"));
        assert_eq!(image_count(&laid), 1);
    }
}

#[test]
fn cell_block_prefixes_and_html_keep_their_original_inline_meaning() {
    for cell in [
        "- ![image](data:image/png;base64,Zm9v)",
        "<div><p>label</p><img src='data:image/png;base64,Zm9v'></div>",
        "![image][picture]",
    ] {
        let text =
            format!("| content |\n|---|\n| {cell} |\n\n[picture]: data:image/png;base64,Zm9v\n");
        for pending in [false, true] {
            let laid = active(&text, text.find(cell).unwrap() + 2, pending);
            let shown = visible(&laid);
            assert!(!shown.contains("base64"), "{cell}");
            assert!(!shown.contains("![image]"), "{cell}");
            assert_eq!(image_count(&laid), 1, "{cell}");
            if cell.starts_with("- ") {
                assert!(shown.contains('-'));
            }
        }
    }
}

#[test]
fn nested_math_source_does_not_expand_sibling_image_source() {
    let text = "- image ![a](data:image/png;base64,Zm9v)\n\n  $$\n  x^2\n  $$\n";
    let laid = active(text, text.find("x^2").unwrap() + 1, false);
    let shown = visible(&laid);
    assert!(shown.contains("x^2"), "math leaf keeps source editing");
    assert!(!shown.contains("base64"));
    assert!(!shown.contains("![a]"));
    assert_eq!(image_count(&laid), 1);
}
