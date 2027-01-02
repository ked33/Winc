use super::*;
use cpui_render::Renderer;
use std::time::Duration;

fn generated(count: usize, nested: bool) -> Block {
    let mut text = String::from("[TOC]\n\n");
    for i in 0..count {
        let heading = if nested && i % 5 != 0 { "##" } else { "#" };
        text.push_str(&format!("{heading} Entry {i}\n\n"));
    }
    winc_preview::markdown::parse(&text).blocks.remove(0)
}

fn with_cx(mut f: impl FnMut(&mut Cx<'_, '_>, Env)) {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let mut memo = Memo::default();
    let images = HashMap::new();
    let toggled = HashSet::new();
    renderer.draw(|frame| {
        let text = Color::hex(0x202020);
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            frame,
            base: 16.0,
            prose: FontKind::Ui,
            token: &|_, _| text,
            surface: Color::hex(0xffffff),
            accent,
            colors: Colors::new(text, Color::hex(0x808080), accent, false),
            dark: false,
            images: &images,
            image_path: &|_| None,
            wanted: Vec::new(),
            memo: &mut memo,
            toggled: &toggled,
            text: String::new(),
            chars: 0,
            raw: None,
            cell: None,
            preedit: false,
            line_numbers: false,
            code_wrap: true,
            tall: f32::INFINITY,
            repeat: 0,
            toggles: HashMap::new(),
            bleed: (0.0, 0.0),
            heading_number: None,
        };
        f(
            &mut cx,
            Env {
                color: text,
                depth: 0,
            },
        );
    });
}

fn budget() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

#[test]
fn only_large_generated_directories_are_virtualized() {
    assert!(VirtualToc::new(&generated(VIRTUAL_MIN, false), 600.0, 16.0).is_none());
    assert!(VirtualToc::new(&generated(VIRTUAL_MIN + 1, false), 600.0, 16.0).is_some());
    let ordinary = winc_preview::markdown::parse(&"- ordinary item\n".repeat(200));
    assert!(VirtualToc::new(&ordinary.blocks[0], 600.0, 16.0).is_none());
}

#[test]
fn first_viewport_does_not_shape_the_rest_of_the_directory() {
    let mut toc = VirtualToc::new(&generated(2000, false), 600.0, 16.0).unwrap();
    let before = toc.placeholder();
    assert!(before.virtualized);
    assert!(before.items.is_empty());
    assert!(before.text.contains("Entry 1999\n"));
    assert!(toc.needs((0.0, 400.0)));
    with_cx(|cx, env| {
        let laid = toc.update(cx, env, (0.0, 400.0), budget());
        assert!(!laid.items.is_empty());
        assert!(!toc.needs((0.0, 400.0)));
        assert!(toc.cached.len() < 100);
        assert_eq!(laid.text, before.text);
        assert_eq!(laid.chars, before.chars);
        assert!(cx.memo.is_empty());
    });
    assert!(!toc.ready_at(toc.height() - 1.0));
    assert!(!toc.needs((toc.height() + 10.0, toc.height() + 400.0)));
}

#[test]
fn distant_scroll_shapes_its_target_and_evicts_old_items() {
    let mut toc = VirtualToc::new(&generated(2000, false), 600.0, 16.0).unwrap();
    with_cx(|cx, env| {
        toc.update(cx, env, (0.0, 400.0), budget());
        let offset = toc.rows[1500].start;
        let top = toc.offset_top(offset);
        assert_eq!(toc.offset_at_y(top), offset);
        let laid = toc.update(cx, env, (top, top + 400.0), budget());
        assert!(toc.ready_at(top + 1.0));
        assert!(!toc.needs((top, top + 400.0)));
        assert!(!toc.cached.contains_key(&0));
        assert!(toc.cached.len() < 100);
        assert!(laid.items.iter().any(|item| matches!(item,
            Item::Link { url, .. } if url.ends_with("entry-1500"))));
        let measured_height = toc.height();
        toc.clear_items();
        assert!(toc.cached.is_empty());
        assert_eq!(toc.height(), measured_height);
        assert!(toc.needs((top, top + 400.0)));
        assert_eq!(toc.placeholder().text, laid.text);
    });
}

#[test]
fn expired_budget_still_makes_progress_without_finishing_the_directory() {
    let mut toc = VirtualToc::new(&generated(2000, false), 600.0, 16.0).unwrap();
    with_cx(|cx, env| {
        toc.update(cx, env, (0.0, 400.0), Instant::now());
        assert_eq!(toc.cached.len(), 1);
        assert!(toc.needs((0.0, 400.0)));
    });
}

#[test]
fn nested_directory_preserves_list_geometry_and_complete_text() {
    let block = generated(150, true);
    let mut toc = VirtualToc::new(&block, 600.0, 16.0).unwrap();
    with_cx(|cx, env| {
        let mut ordinary = Out::default();
        let flow = cx.block(&block, 0.0, 0.0, 600.0, env, &mut ordinary);
        let text = cx.text.clone();
        let laid = toc.update(cx, env, (0.0, 100_000.0), budget());
        assert!((laid.height - flow.height).abs() < 0.1);
        assert_eq!(&*laid.text, text);
        assert_eq!(laid.items.len(), ordinary.items.len());
        let links = |items: &[Item]| {
            items
                .iter()
                .filter_map(|item| match item {
                    Item::Link { rect, url, .. } => {
                        Some((rect.x, rect.y, rect.w, rect.h, url.clone()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let actual = links(&laid.items);
        let expected = links(&ordinary.items);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            assert!((actual.0 - expected.0).abs() < 0.1);
            assert!((actual.1 - expected.1).abs() < 0.1);
            assert!((actual.2 - expected.2).abs() < 0.1);
            assert!((actual.3 - expected.3).abs() < 0.1);
            assert_eq!(actual.4, expected.4);
        }
        assert_eq!(cx.text, text);
    });
}

#[test]
fn wrapping_keeps_logical_text_and_span_offsets_stable() {
    let title = "alpha beta gamma delta epsilon zeta eta theta";
    let mut source = String::from("[TOC]\n\n");
    for i in 0..150 {
        source.push_str(&format!("# {title} {i}\n\n"));
    }
    let block = winc_preview::markdown::parse(&source).blocks.remove(0);
    let mut toc = VirtualToc::new(&block, 120.0, 16.0).unwrap();
    let before = toc.placeholder();
    with_cx(|cx, env| {
        let laid = toc.update(cx, env, (0.0, 400.0), budget());
        assert_eq!(laid.text, before.text);
        assert_eq!(laid.chars, before.chars);
        let text: Vec<char> = laid.text.chars().collect();
        for item in &laid.items {
            if let Item::Text {
                text: shown,
                span: Some(span),
                ..
            } = item
            {
                assert!(span.source.is_none());
                let end = span.start + shown.chars().count();
                assert_eq!(text[span.start..end].iter().collect::<String>(), &**shown);
            }
        }
        assert!(toc.offset_top(title.chars().count() - 1) > toc.offset_top(0));
        assert!(!toc.needs((0.0, 400.0)));
    });
}

#[test]
fn height_index_updates_suffixes_and_locates_boundaries() {
    let mut heights = Heights::new([10.0, 20.0, 30.0].into_iter());
    assert_eq!(heights.sum(3), 60.0);
    assert_eq!(heights.at(9.0), 0);
    assert_eq!(heights.at(10.0), 1);
    heights.add(1, 5.0);
    assert_eq!(heights.sum(2), 35.0);
    assert_eq!(heights.sum(3), 65.0);
    assert_eq!(heights.at(34.0), 1);
    assert_eq!(heights.at(35.0), 2);
}
