//! Tests of drawing in cells: glyphs stay on their cells, and ligatures need one font.

use crate::{Color, Font, FontSet, FontSpec, Renderer};

/// Returns the columns with ink after `paint`, on a 120 × 40 black canvas.
fn inked(mono: &[FontSpec], paint: impl FnMut(&mut crate::Frame<'_>)) -> Vec<usize> {
    let fonts = FontSet {
        mono: mono.to_vec(),
        ..FontSet::default()
    };
    let mut renderer =
        Renderer::offscreen_with(120.0, 40.0, 1.0, Color::hex(0), &fonts).expect("system fonts");
    renderer.draw(paint);
    let image = renderer.snapshot().unwrap();
    let w = image.width as usize;
    (0..w)
        .filter(|&x| (0..image.height as usize).any(|y| image.pixels[y * w + x] & 0xff > 0))
        .collect()
}

#[test]
fn a_wide_character_is_centered_in_its_cells() {
    let white = Color::hex(0xffffff);
    let cell = 20.0;
    let columns = inked(&[], |frame| {
        let all = frame.bounds();
        frame.cell_char(Font::mono(16.0), (10.0, 30.0), cell, 3, 'i', white, all);
    });
    let (Some(&left), Some(&right)) = (columns.first(), columns.last()) else {
        return;
    };
    // The ink sits around the middle of the 60 pixels from 10.
    let middle = (left + right) as f32 / 2.0;
    assert!((middle - 40.0).abs() < 4.0, "{left}..{right}");
}

#[test]
fn ligatures_need_one_font_for_the_whole_run() {
    let mut renderer = Renderer::offscreen(60.0, 30.0, 1.0, Color::hex(0)).unwrap();
    renderer.draw(|frame| {
        let all = frame.bounds();
        let white = Color::hex(0xffffff);
        let at = (2.0, 20.0);
        // A fallback character, and letters without a ligature, draw per character.
        assert!(!frame.cell_ligatures(Font::mono(14.0), at, 8.0, "=中", white, all));
        assert!(!frame.cell_ligatures(Font::mono(14.0), at, 8.0, "ab", white, all));
    });
}

/// A font with programming ligatures draws `=>` as one; only checked when one is installed.
#[test]
fn ligature_runs_stay_on_their_cells() {
    let font = FontSpec::Name("JetBrains Mono".into());
    if font.check().is_err() {
        return;
    }
    let white = Color::hex(0xffffff);
    let mut drawn = false;
    let columns = inked(std::slice::from_ref(&font), |frame| {
        let all = frame.bounds();
        let cell = frame.metrics(Font::mono(16.0)).cell;
        let at = (10.0, 30.0);
        drawn = frame.cell_ligatures(Font::mono(16.0), at, cell, "=>", white, all);
        assert!(frame.metrics(Font::mono(16.0)).cell * 2.0 + 10.0 < 120.0);
    });
    assert!(drawn);
    let right = columns.last().copied().unwrap_or(0);
    assert!(right < 40, "{right}");
}
