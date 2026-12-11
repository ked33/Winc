//! Shaping: text to positioned glyphs, with a plan kept per font and settings.

use std::ops::Range;

use harfrust::{
    Buffer, BufferFlags, Direction, Feature, Script, ShapeOptions, ShapePlan, ShaperFont, Tag,
};
use skrifa::Font;
use skrifa::raw::TableProvider as _;

use crate::cache::FastMap;

/// A shaped glyph: ID, offsets right and up, and advance.
pub(crate) type ShapedGlyph = (u16, f32, f32, f32);

/// Font, plan and output settings used to shape a run.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Settings {
    /// The slot of the face, which fixes the font and its weight.
    pub(crate) slot: u8,
    /// The optical-size coordinate the face is shaped at.
    pub(crate) optical: i16,
    pub(crate) script: Script,
    pub(crate) rtl: bool,
    /// Whether the `liga` and `calt` features are on.
    pub(crate) ligatures: bool,
    /// Remove leftover selectors and joiners after shaping an emoji unit; ordinary text keeps
    /// the shaper's invisible placeholders so its source clusters remain available.
    pub(crate) remove_ignorables: bool,
    /// Whether the `tnum` feature is on.
    pub(crate) tabular: bool,
    /// Whether the `kern` feature is on.
    pub(crate) kerning: bool,
}

/// Maximum plans kept; cleared when full.
const PLANS: usize = 256;

#[derive(Default)]
pub(crate) struct Shaper {
    /// Reused between calls, as are the two below.
    buffer: Buffer,
    /// With each plan, the tracking to take out again: see [`tracking`].
    plans: FastMap<Settings, (ShapePlan, i32)>,
    /// The glyphs of the last call, in the order shaped.
    glyphs: Vec<ShapedGlyph>,
    /// Its clusters in that order: the first byte and the glyphs of each.
    clusters: Vec<(u32, Range<usize>)>,
}

impl Shaper {
    /// Shapes `text` in `font` and passes each cluster to `each` from left to right: its byte
    /// range in `text` and its glyphs, with distances in font units times `scale`.
    pub(crate) fn shape(
        &mut self,
        font: &Font,
        settings: Settings,
        text: &str,
        scale: f32,
        mut each: impl FnMut(Range<u32>, &[ShapedGlyph]),
    ) {
        let direction = match settings.rtl {
            true => Direction::RightToLeft,
            false => Direction::LeftToRight,
        };
        let value = u32::from(settings.ligatures);
        let features = [
            Feature::new(Tag::new(b"liga"), value, ..),
            Feature::new(Tag::new(b"calt"), value, ..),
            Feature::new(Tag::new(b"kern"), u32::from(settings.kerning), ..),
            Feature::new(Tag::new(b"tnum"), 1, ..),
        ];
        let features = &features[..if settings.tabular { 4 } else { 3 }];
        if self.plans.len() >= PLANS && !self.plans.contains_key(&settings) {
            self.plans.clear();
        }
        // Positions in 64ths of a font unit keep the fractions of variable fonts.
        let shaper = ShaperFont::new(font).with_scale(i32::from(font.units_per_em()) * 64);
        let buffer = &mut self.buffer;
        let (plan, tracked) = self.plans.entry(settings).or_insert_with(|| {
            let plan = ShapePlan::new(font, direction, Some(settings.script), None, features);
            let tracked = tracking(font, &shaper, buffer, (&plan, direction, settings.script));
            (plan, tracked)
        });
        buffer.clear();
        // clear() retains flags. Set both modes explicitly when the buffer is reused by text
        // and emoji; remove controls after GSUB, never before they have joined the sequence.
        buffer.set_flags(if settings.remove_ignorables {
            BufferFlags::REMOVE_DEFAULT_IGNORABLES
        } else {
            BufferFlags::empty()
        });
        buffer.push_str(text);
        buffer.set_direction(direction);
        buffer.set_script(Some(settings.script));
        let options = ShapeOptions::new().plan(Some(plan)).features(features);
        self.glyphs.clear();
        self.clusters.clear();
        if harfrust::shape(&shaper, buffer, options).is_err() {
            return;
        }
        let scale = scale / 64.0;
        let infos = buffer.glyph_infos();
        for (at, (info, position)) in infos.iter().zip(buffer.glyph_positions()).enumerate() {
            // Tracking is on the first glyph of each cluster.
            let first = self
                .clusters
                .last()
                .is_none_or(|(cluster, _)| *cluster != info.cluster);
            let advance = position.x_advance - if first { *tracked } else { 0 };
            self.glyphs.push((
                info.glyph_id as u16,
                position.x_offset as f32 * scale,
                position.y_offset as f32 * scale,
                advance as f32 * scale,
            ));
            // Glyphs of a cluster are adjacent.
            match self.clusters.last_mut() {
                Some((cluster, glyphs)) if *cluster == info.cluster => glyphs.end = at + 1,
                _ => self.clusters.push((info.cluster, at..at + 1)),
            }
        }
        // A cluster ends where the next in the text starts: to the left in right-to-left text.
        let clusters = &self.clusters;
        for (at, (start, glyphs)) in clusters.iter().enumerate() {
            let next = match settings.rtl {
                true => at.checked_sub(1).map(|at| &clusters[at]),
                false => clusters.get(at + 1),
            };
            let end = next.map_or(text.len() as u32, |next| next.0);
            each(*start..end, &self.glyphs[glyphs.clone()]);
        }
    }
}

/// The tracking shaping adds to every cluster of a font with a `trak` table, in the units shaped.
///
/// Given no size, the shaper takes it to be 12 points, and has no way to leave tracking out. Text
/// that needs no shaping has none, so a Chinese character would widen as soon as a Latin letter
/// joined its line.
fn tracking(
    font: &Font,
    shaper: &ShaperFont<'_, '_>,
    buffer: &mut Buffer,
    (plan, direction, script): (&ShapePlan, Direction, Script),
) -> i32 {
    if font.tables().trak().is_err() {
        return 0;
    }
    // A lone space, which nothing kerns, is as wide as its glyph and the tracking.
    buffer.clear();
    buffer.push_str(" ");
    buffer.set_direction(direction);
    buffer.set_script(Some(script));
    let options = ShapeOptions::new().plan(Some(plan));
    if harfrust::shape(shaper, buffer, options).is_err() {
        return 0;
    }
    let shaped = buffer
        .glyph_infos()
        .first()
        .zip(buffer.glyph_positions().first());
    shaped.map_or(0, |(info, position)| {
        let own = font.glyph_metrics().h_advance(info.glyph_id.into());
        position.x_advance - (own * 64.0).round() as i32
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{font::glyph, test_font};

    /// Emoji controls disappear after shaping, without dropping visible zero-advance marks or
    /// leaking that choice into the next ordinary text run on the same reusable buffer.
    #[test]
    fn emoji_controls_are_removed_without_losing_visible_marks_or_text_placeholders() {
        let bytes = test_font::font_with_glyphs(
            "EmojiControls",
            &[
                (' ', 500, [0, 0, 0, 0]),
                ('a', 600, [0, 0, 500, 700]),
                ('\u{0301}', 0, [-200, 600, 0, 800]),
                ('❤', 1000, [0, 0, 900, 900]),
            ],
        );
        let font = Font::new(bytes, 0).unwrap();
        let heart = glyph(&font, '❤');
        let space = glyph(&font, ' ');
        let accent = glyph(&font, '\u{0301}');
        assert_ne!(
            space, 0,
            "the default invisible placeholder has a nonzero glyph ID"
        );
        let ink = font.glyph_metrics().extents(accent.into()).unwrap();
        assert!(
            ink.width > 0.0 && ink.height > 0.0,
            "the zero-advance mark is visible"
        );
        let blank = font.glyph_metrics().extents(space.into()).unwrap();
        assert_eq!((blank.width, blank.height), (0.0, 0.0));
        let mut shaper = Shaper::default();
        let mut shape = |text: &str, remove_ignorables| {
            let settings = Settings {
                slot: 0,
                optical: 0,
                script: Script::COMMON,
                rtl: false,
                ligatures: true,
                remove_ignorables,
                tabular: false,
                kerning: true,
            };
            let mut glyphs = Vec::new();
            shaper.shape(&font, settings, text, 1.0, |_, run| {
                glyphs.extend_from_slice(run)
            });
            glyphs
        };
        let emoji = shape("❤\u{fe0f}", true);
        assert_eq!(emoji.iter().map(|g| g.0).collect::<Vec<_>>(), [heart]);
        let joined = shape("❤\u{200d}❤", true);
        assert_eq!(
            joined.iter().map(|g| g.0).collect::<Vec<_>>(),
            [heart, heart]
        );
        let marked = shape("a\u{0301}", true);
        assert_eq!(
            marked.iter().map(|g| g.0).collect::<Vec<_>>(),
            [glyph(&font, 'a'), accent]
        );
        assert_eq!(marked[1].3, 0.0);

        // Default shaping leaves a zero-width space for the selector, and the visible glyph's
        // position and advance are identical. This also checks that clear() did not leak flags.
        let text = shape("❤\u{fe0f}", false);
        assert_eq!(text.len(), 2);
        assert_eq!(text[0], emoji[0]);
        assert_eq!(text[1].0, space);
        assert_eq!((text[1].1, text[1].2, text[1].3), (0.0, 0.0, 0.0));
    }
}
