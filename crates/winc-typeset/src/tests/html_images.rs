//! HTML 块在光标进入后复用渲染布局，保留图片和末尾空行锚点。

use super::*;

fn with_caret(text: &str, render_html: bool) -> Vec<(Out, f32)> {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let images = images();
    lay_sized_raw_in(
        &mut renderer,
        text,
        500.0,
        &images,
        (0.0, 0.0),
        16.0,
        &mut |range| {
            let source = &text[range];
            let caret = source.find("src").or_else(|| source.find('<')).unwrap_or(0);
            let mut raw = Raw::new(
                source.into(),
                0..source.len(),
                source.len(),
                Drift::NONE,
                caret,
                false,
                None,
            );
            raw.render_html = render_html;
            Some(raw)
        },
    )
}

fn images() -> HashMap<PathBuf, ImageSlot> {
    HashMap::from([(
        PathBuf::from("a.png"),
        ImageSlot::Ready {
            width: 120,
            height: 80,
            density: 1,
            picture: None,
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    )])
}

#[test]
fn image_html_keeps_height_and_rendering_when_caret_enters() {
    for text in [
        "<img src='a.png'>\n",
        "<picture><source media='light' srcset='a.png'><img src='fallback.png'></picture>\n",
        "<div><p>before</p><img src='a.png'><p>between</p><img src='a.png'></div>\n",
        "> <img src='a.png'>\n",
        "- item\n\n  <div><img src='a.png'></div>\n",
    ] {
        for ending in ["\n", "\r\n"] {
            let text = text.replace('\n', ending);
            let plain = lay_with(&text, 500.0, &images());
            let active = with_caret(&text, true);
            assert_eq!(active.len(), plain.len(), "{text:?}");
            let mut count = 0;
            for ((before, before_height), (after, after_height)) in plain.iter().zip(&active) {
                assert_eq!(before_height, after_height, "{text:?}");
                assert_eq!(texts(before), texts(after), "{text:?}");
                let geometry = |out: &Out| {
                    out.items
                        .iter()
                        .filter_map(|item| match item {
                            Item::Image { rect, .. } => Some((rect.x, rect.y, rect.w, rect.h)),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                };
                let expected = geometry(before);
                count += expected.len();
                assert_eq!(geometry(after), expected, "{text:?}");
                assert!(
                    after.preview.is_none(),
                    "HTML image must not add a source preview: {text:?}"
                );
            }
            assert!(count > 0, "fixture must render an image: {text:?}");
        }
    }
}

#[test]
fn an_html_block_renders_and_a_fenced_example_keeps_its_literal_code() {
    let html = "<div><p>first paragraph</p><p>second paragraph</p></div>\n";
    let plain = lay_with(html, 500.0, &images());
    let active = with_caret(html, true);
    assert_eq!(plain.len(), active.len());
    for ((before, before_height), (after, after_height)) in plain.iter().zip(&active) {
        assert_eq!(before_height, after_height);
        assert_eq!(texts(before), texts(after));
        assert!(after.preview.is_none());
    }

    let code = "```html\n<img src='a.png'>\n```\n";
    let active = with_caret(code, false);
    assert!(
        active
            .iter()
            .any(|(out, _)| { texts(out).iter().any(|(_, _, _, text)| text.contains('<')) })
    );
}

#[test]
fn trailing_html_gap_is_anchored_once_after_the_container() {
    for text in [
        "<div><img src='a.png'></div>\n",
        "<ul><li><img src='a.png'></li><li><img src='a.png'></li></ul>\n",
        "<table><tr><td><img src='a.png'></td><td><img src='a.png'></td></tr></table>\n",
    ] {
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let known = images();
        let ordinary = lay_with(text, 500.0, &known);
        let active = lay_sized_raw_in(
            &mut renderer,
            text,
            500.0,
            &known,
            (0.0, 0.0),
            16.0,
            &mut |range| {
                let source = &text[range];
                let mut raw = Raw::new(
                    source.into(),
                    0..source.len(),
                    source.len(),
                    Drift::NONE,
                    source.len(),
                    true,
                    None,
                );
                raw.render_html = true;
                Some(raw)
            },
        );
        let before: f32 = ordinary.iter().map(|(_, height)| height).sum();
        let after: f32 = active.iter().map(|(_, height)| height).sum();
        assert_eq!(
            after - before,
            24.0,
            "one prose line after HTML root: {text}"
        );
        assert!(active.iter().all(|(out, _)| out.preview.is_none()));
        assert!(active.iter().flat_map(|(out, _)| &out.items).any(|item| {
                matches!(item, Item::Text { span: Some(span), .. } if span.source == Some(text.len() as u32))
        }), "EOF blank must retain a source anchor: {text}");
    }
}
