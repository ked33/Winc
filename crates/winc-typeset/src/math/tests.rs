//! 小公式缓存的重用、条件隔离和容量边界。

use super::*;
use crate::{Colors, Memo};
use std::collections::{HashMap, HashSet};

fn with_cx(mut check: impl FnMut(&mut Cx<'_, '_>)) {
    let mut renderer =
        cpui_render::Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let images = HashMap::new();
    let toggled = HashSet::new();
    let mut memo = Memo::default();
    renderer.draw(|frame| {
        let color = Color::hex(0x202020);
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            frame,
            base: 16.0,
            prose: FontKind::Ui,
            token: &|_, _| color,
            surface: Color::hex(0xffffff),
            accent,
            colors: Colors::new(color, Color::hex(0x808080), accent, false),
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
        check(&mut cx);
    });
}

#[test]
fn cached_formula_keeps_geometry_and_isolates_returned_items() {
    with_cx(|cx| {
        let color = Color::hex(0x202020);
        let tex = r"\frac{x^2 + 1}{\sqrt{y}}";
        let first = cx.math(tex, 16.0, true, color);
        let keys = cx.memo.take_touched();
        assert_eq!(keys.len(), 1);
        assert_eq!(cx.memo.math.len(), 1);
        let stored = Arc::clone(&cx.memo.math[&keys[0]]);
        let mut second = cx.math(tex, 16.0, true, color);
        assert_eq!(
            (first.w, first.asc, first.desc),
            (second.w, second.asc, second.desc)
        );
        assert_eq!(first.items.len(), second.items.len());
        assert_eq!(&*cx.memo.take_touched(), &*keys);
        assert!(Arc::ptr_eq(&stored, &cx.memo.math[&keys[0]]));
        second.items.clear();
        assert!(!cx.math(tex, 16.0, true, color).items.is_empty());
        assert!(cx.text.is_empty());
        assert_eq!(cx.chars, 0);

        // 行内公式和独立公式都复用 math，显示模式、字号与配色必须独立。
        cx.math(tex, 16.0, false, color);
        cx.math(tex, 18.0, true, color);
        cx.math(tex, 16.0, true, Color::hex(0x123456));
        cx.prose = FontKind::Mono;
        cx.math(tex, 16.0, true, color);
        cx.colors.math_error = Color::hex(0x654321);
        cx.math(tex, 16.0, true, color);
        assert_eq!(cx.memo.math.len(), 6);
        cx.memo.prepare(1);
        assert!(cx.memo.math.is_empty());
    });
}

#[test]
fn cache_limits_do_not_change_foreground_formula_output() {
    with_cx(|cx| {
        let color = Color::hex(0x202020);
        let tex = "x + y";
        let expected = cx.math(tex, 16.0, true, color);
        let formula_key = cx.memo.take_touched()[0];
        cx.memo.math.clear();
        for key in (0u64..)
            .filter(|&key| key != formula_key)
            .take(CACHE_ENTRIES)
        {
            cx.memo.math.insert(key, Arc::new(MathBox::default()));
        }
        let uncached = cx.math(tex, 16.0, true, color);
        assert_eq!(cx.memo.math.len(), CACHE_ENTRIES);
        assert!(cx.memo.take_touched().is_empty());
        assert_eq!(
            (expected.w, expected.asc, expected.desc),
            (uncached.w, uncached.asc, uncached.desc)
        );
        assert_eq!(expected.items.len(), uncached.items.len());

        cx.memo.math.clear();
        let large = format!(r"\text{{{}}}", "x".repeat(idle::SOURCE_BYTES));
        assert!(!cx.math(&large, 16.0, true, color).items.is_empty());
        assert!(cx.memo.math.is_empty());
        assert!(cx.memo.take_touched().is_empty());
        let many = "x+".repeat(40);
        assert!(!idle_math(&many));
        assert!(!cx.math(&many, 16.0, true, color).items.is_empty());
        assert!(cx.memo.math.is_empty());
    });
}
