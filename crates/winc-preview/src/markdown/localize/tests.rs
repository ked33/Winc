//! 保存图片时只改当前引用的回归。

use super::*;

fn rewrite(text: &str, at: usize, old: &str) -> String {
    let expected = ImageUrl::from(old);
    let (range, new) = replace_image_url(text, at, &expected, "./images/local.png", false)
        .expect("当前图片应可改写");
    format!("{}{new}{}", &text[..range.start], &text[range.end..])
}

#[test]
fn inline_keeps_alt_dimensions_title_link_and_other_images() {
    let text = "前 [![a [b] |300x200](<https://host/a(1).png> '标题')](https://link)\r\n![other](https://host/a(1).png)\r\n";
    let at = text.find("![").unwrap();
    assert_eq!(
        rewrite(text, at, "https://host/a(1).png"),
        "前 [![a [b] |300x200](./images/local.png '标题')](https://link)\r\n![other](https://host/a(1).png)\r\n"
    );
    let escaped = "![a `]` b](https://host/a\\(1\\).png \"title\")";
    assert_eq!(
        rewrite(escaped, 0, "https://host/a(1).png"),
        "![a `]` b](./images/local.png \"title\")"
    );
}

#[test]
fn base64_multiline_close_replaces_only_destination() {
    let uri = "data:image/png;base64,Zm9v";
    let text = format!("![图片|256]({uri}\n)\n");
    assert_eq!(
        rewrite(&text, 0, uri),
        "![图片|256](./images/local.png\n)\n"
    );
}

#[test]
fn each_reference_form_is_localized_without_editing_definition_or_peers() {
    for image in ["![图|100][shared]", "![shared][]", "![shared]"] {
        let text = format!(
            "[{image}](https://link)\n\n![peer][shared]\n\n[shared]: https://host/image.png \"a \\\"title\\\"\"\n"
        );
        let actual = rewrite(&text, 1, "https://host/image.png");
        let alt = if image.starts_with("![图") {
            "图|100"
        } else {
            "shared"
        };
        let wanted = format!(
            "[![{alt}](./images/local.png \"a \\\"title\\\"\")](https://link)\n\n![peer][shared]\n\n[shared]: https://host/image.png \"a \\\"title\\\"\"\n"
        );
        assert_eq!(actual, wanted, "{image}");
    }
}

#[test]
fn html_keeps_all_attributes_and_selects_current_theme_source() {
    let text = "<div><img alt='hello' src = 'https://host/a.png?x=1&amp;y=2' width='300' height=200 style=\"zoom: 80%\"></div>\n";
    let at = text.find("<img").unwrap();
    assert_eq!(
        rewrite(text, at, "https://host/a.png?x=1&y=2"),
        "<div><img alt='hello' src = \"./images/local.png\" width='300' height=200 style=\"zoom: 80%\"></div>\n"
    );
    let picture = "<picture><source media='(prefers-color-scheme: dark)' srcset='https://host/dark.png'><img src='https://host/light.png'></picture>";
    let at = picture.find("<img").unwrap();
    for dark in [false, true] {
        let expected = if dark {
            "https://host/dark.png"
        } else {
            "https://host/light.png"
        };
        let (span, new) =
            replace_image_url(picture, at, expected, "./images/local.png", dark).unwrap();
        let rewritten = format!("{}{new}{}", &picture[..span.start], &picture[span.end..]);
        let wanted = if dark {
            picture.replace("https://host/dark.png", "./images/local.png")
        } else {
            picture.replace("src='https://host/light.png'", "src=\"./images/local.png\"")
        };
        assert_eq!(rewritten, wanted);
    }
}

#[test]
fn picture_keeps_fallback_other_theme_and_remaining_srcset_candidates() {
    let text = concat!(
        "<picture>\r\n",
        "  <source media='(prefers-color-scheme: dark)' srcset='data:image/png;base64,Zm9v 1x, https://host/dark@2x.png 2x'>\r\n",
        "  <source media='(prefers-color-scheme: light)' srcset=\" https://host/light.png?x=1&amp;y=2 1x, https://host/light@2x.png 2x\">\r\n",
        "  <img alt='图片' width=300 src='https://host/fallback.png'>\r\n</picture>\r\n"
    );
    let at = text.find("<img").unwrap();
    for (dark, old, raw) in [
        (
            true,
            "data:image/png;base64,Zm9v",
            "data:image/png;base64,Zm9v",
        ),
        (
            false,
            "https://host/light.png?x=1&y=2",
            "https://host/light.png?x=1&amp;y=2",
        ),
    ] {
        let key = ImageUrl::from(old);
        let (span, new) = replace_image_url(text, at, &key, "./images/saved.png", dark).unwrap();
        let rewritten = format!("{}{new}{}", &text[..span.start], &text[span.end..]);
        assert_eq!(rewritten, text.replace(raw, "./images/saved.png"));
        assert_eq!(
            parsed_url(&rewritten, at - span.len() + new.len(), dark)
                .unwrap()
                .as_str(),
            "./images/saved.png"
        );
    }
}

#[test]
fn ambiguous_or_unclosed_picture_and_stale_theme_are_rejected() {
    for text in [
        "<picture><source media='dark' srcset='https://host/a.png'><img src='fallback.png'><img src='second.png'></picture>",
        "<picture><source media='dark' srcset='https://host/a.png'><img src='fallback.png'>",
    ] {
        let at = text.find("<img").unwrap();
        assert!(
            replace_image_url(text, at, "https://host/a.png", "./images/saved.png", true).is_none()
        );
    }
    let text = "<picture><source media='dark' srcset='https://host/a.png'><img src='https://host/fallback.png'></picture>";
    let at = text.find("<img").unwrap();
    assert!(
        replace_image_url(text, at, "https://host/a.png", "./images/saved.png", false).is_none()
    );
}

#[test]
fn picture_attributes_may_span_crlf_lines() {
    let text = "<picture>\r\n<source\r\n media=\"dark\"\r\n srcset=\"https://host/a.png 1x, https://host/b.png 2x\">\r\n<img\r\n src=\"https://host/fallback.png\"\r\n alt=\"图\">\r\n</picture>";
    let at = text.find("<img").unwrap();
    let (span, new) =
        replace_image_url(text, at, "https://host/a.png", "./images/saved.png", true).unwrap();
    assert_eq!(
        format!("{}{new}{}", &text[..span.start], &text[span.end..]),
        text.replace("https://host/a.png", "./images/saved.png")
    );
}

#[test]
fn stale_positions_code_and_ambiguous_html_cannot_be_rewritten() {
    let old = "https://host/image.png";
    let text = format!("![x]({old})");
    assert!(replace_image_url(&text, 1, old, "./images/x.png", false).is_none());
    assert!(
        replace_image_url(
            &text,
            0,
            "https://host/changed.png",
            "./images/x.png",
            false
        )
        .is_none()
    );
    for text in [
        format!("`![x]({old})`"),
        format!("```\n<img src='{old}'>\n```\n"),
    ] {
        let at = text.find("![").or_else(|| text.find("<img")).unwrap();
        assert!(replace_image_url(&text, at, old, "./images/x.png", false).is_none());
    }
    let text = "<img alt=\" src='https://host/fake.png'\" src='https://host/real.png'>";
    assert!(replace_image_url(text, 0, "https://host/fake.png", "./images/x.png", false).is_none());
}

#[test]
fn localizing_picture_srcset_preserves_tab_and_crlf_descriptors() {
    for whitespace in ["\t", "\r\n"] {
        let text = format!(
            "<picture><source media='light' srcset='https://host/first.png{whitespace}1x, https://host/second.png 2x'><img src='fallback.png'></picture>"
        );
        let at = text.find("<img").unwrap();
        assert_eq!(
            rewrite(&text, at, "https://host/first.png"),
            text.replace("https://host/first.png", "./images/local.png"),
        );
    }
}
