//! 行内代码背景不跨显示行叠色；小数字号、缩放与缓存平移保持同一边界。

use super::*;

const HARD_BREAK: &str =
    "**ID：** `#webrtc-pqc-for-dtls`  \n**定位地址：** `chrome://flags/#webrtc-pqc-for-dtls`";

fn code_backgrounds(out: &Out) -> Vec<Item> {
    let code = Colors::new(TEXT, Color::hex(0x808080), Color::hex(0x3574f0), false).code_inline;
    out.items
        .iter()
        .filter(|item| match item {
            Item::Fill { color, .. } | Item::Highlight { color, .. } => *color == code,
            _ => false,
        })
        .map(|item| item.moved(0.0, 0.0, 0))
        .collect()
}

#[test]
fn inline_code_backgrounds_stay_inside_hard_and_wrapped_display_lines() {
    for base in [15.0, 15.5, 16.0] {
        for (source, width) in [
            (HARD_BREAK, 600.0),
            ("`alpha beta gamma delta epsilon zeta eta theta`", 135.0),
            ("==高亮== `alpha`  \n==下一行== `beta`", 600.0),
        ] {
            let laid = lay_sized(source, width, &HashMap::new(), (0.0, 0.0), base);
            let (out, height) = &laid[0];
            let backgrounds = code_backgrounds(out);
            assert_eq!(backgrounds.len(), lines(out));
            assert!(backgrounds.len() >= 2);
            for item in &backgrounds {
                let (top, bottom) = item.span_y();
                assert!(top >= 0.0 && bottom > top && bottom <= *height);
            }
            for pair in backgrounds.windows(2) {
                assert!(
                    pair[0].span_y().1 <= pair[1].span_y().0,
                    "代码底色不可跨行重叠：base {base}, {source:?}"
                );
            }
        }
        let single = lay_sized("`single`", 600.0, &HashMap::new(), (0.0, 0.0), base);
        assert_eq!(lines(&single[0].0), 1);
        assert_eq!(code_backgrounds(&single[0].0).len(), 1);
    }
}

#[test]
fn inline_code_backgrounds_blend_once_after_fractional_scaling_and_translation() {
    let background = Color::hex(0x252930);
    let tint = Color::hex(0x80b0f0).alpha(0.35);
    for base in [15.0, 15.5] {
        let laid = lay_sized(HARD_BREAK, 600.0, &HashMap::new(), (0.0, 0.0), base);
        let items: Vec<_> = code_backgrounds(&laid[0].0)
            .iter()
            .map(|item| {
                // 模拟流片段先放进块、再放进窗口的两次平移。
                let mut item = item.moved(7.37, 5.25, 0).moved(0.13, 3.12, 0);
                match &mut item {
                    Item::Fill { color, .. } | Item::Highlight { color, .. } => *color = tint,
                    _ => unreachable!(),
                }
                item
            })
            .collect();
        assert_eq!(items.len(), 2);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut renderer = Renderer::offscreen(620.0, 120.0, scale, background).unwrap();
            for offset in [8.0, 8.37] {
                // 分别绘制后取更亮的像素，得到每个像素至多混色一次的参考结果。
                let mut expected = Vec::<u32>::new();
                for item in &items {
                    renderer.draw(|frame| {
                        let clip = frame.bounds();
                        frame.rect(clip, background);
                        item.draw_background(frame, (0.0, offset), clip);
                    });
                    let image = renderer.snapshot().unwrap();
                    if expected.is_empty() {
                        expected = image.pixels.to_vec();
                    } else {
                        for (pixel, other) in expected.iter_mut().zip(image.pixels.iter()) {
                            *pixel = (*pixel).max(*other);
                        }
                    }
                }
                renderer.draw(|frame| {
                    let clip = frame.bounds();
                    frame.rect(clip, background);
                    for item in &items {
                        item.draw_background(frame, (0.0, offset), clip);
                    }
                });
                let actual = renderer.snapshot().unwrap();
                assert!(expected.iter().any(|pixel| pixel & 0xffffff != 0x252930));
                assert!(
                    actual.pixels.iter().eq(expected.iter()),
                    "背景不能重复叠色：base {base}, scale {scale}, offset {offset}"
                );
            }
        }
    }
}
