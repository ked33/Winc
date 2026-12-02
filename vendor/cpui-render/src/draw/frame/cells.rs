//! Drawing in monospaced cells: single characters, shaped clusters, emoji sequences and
//! ligature runs, each kept on its cells so that columns stay aligned.

use super::Frame;
use crate::{Color, Direction, Font, Rect, TextCluster};

impl Frame<'_> {
    /// Draws `c` in `cells` cells of `cell` logical pixels from `x`, centered when narrower.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Font};
    /// # cpui_render::doctest::frame(|frame| {
    /// let clip = frame.bounds();
    /// let ink = Color::hex(0x18181b);
    /// let cell = frame.metrics(Font::mono(14.0)).cell;
    /// for (column, c) in "ls -a".chars().enumerate() {
    ///     let x = 10.0 + column as f32 * cell;
    ///     frame.cell_char(Font::mono(14.0), (x, 30.0), cell, 1, c, ink, clip);
    /// }
    /// // A wide character takes two cells.
    /// frame.cell_char(Font::mono(14.0), (10.0, 60.0), cell, 2, '中', ink, clip);
    /// # });
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn cell_char(
        &mut self,
        font: Font,
        (x, baseline): (f32, f32),
        cell: f32,
        cells: usize,
        c: char,
        color: Color,
        clip: Rect,
    ) {
        let (kind, style, size) = font.parts();
        let width = cell * cells as f32;
        let resolved = self.glyphs.lookup_styled(kind, style, size, c);
        let offset = ((width - resolved.advance) / 2.0).max(0.0);
        let synthesized = (self.slanted(style, resolved.slot), resolved.widen);
        let found = (resolved.slot, resolved.glyph);
        self.draw_glyph(
            synthesized,
            size,
            (x + offset, baseline),
            c,
            found,
            color,
            clip,
        );
    }

    /// Draws `text`, shaped, in `cells` cells of `cell` logical pixels from `x`, centered when
    /// narrower.
    ///
    /// For what one character cannot say: a letter with its marks, an Indic conjunct, or any
    /// cluster [`Self::clusters`] gives. The cells it needs come from its width, which its
    /// characters' widths do not tell.
    ///
    /// Scripts whose letters join, such as Devanagari, Khmer and Myanmar, read best when a
    /// whole word is drawn at once in the cells its width needs: cluster by cluster, each is
    /// centered in its own cells and gaps open inside the word.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Direction, Font};
    /// # cpui_render::doctest::frame(|frame| {
    /// let clip = frame.bounds();
    /// let ink = Color::hex(0x18181b);
    /// let font = Font::mono(14.0);
    /// let cell = frame.metrics(font).cell;
    /// let line = "ที่นี่ क्ष";
    /// let mut clusters = Vec::new();
    /// frame.clusters(font, line, Direction::of(line), |cluster| clusters.push(cluster));
    /// let mut column = 0;
    /// for cluster in clusters {
    ///     let cells = (cluster.width / cell).ceil().max(1.0) as usize;
    ///     let at = (10.0 + column as f32 * cell, 30.0);
    ///     frame.cell_text(font, at, cell, cells, &line[cluster.range], ink, clip);
    ///     column += cells;
    /// }
    /// # });
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn cell_text(
        &mut self,
        font: Font,
        (x, baseline): (f32, f32),
        cell: f32,
        cells: usize,
        text: &str,
        color: Color,
        clip: Rect,
    ) {
        let (kind, style, size) = font.parts();
        let dir = Some(Direction::of(text));
        let natural = self.glyphs.line(kind, style, size, text, dir).width;
        let offset = ((cell * cells as f32 - natural) / 2.0).max(0.0);
        self.draw_line(
            kind,
            style,
            size,
            (x + offset, baseline),
            text,
            dir,
            color,
            clip,
        );
    }

    /// Passes the clusters of `text` to `each`, as
    /// [`FontSystem::clusters`](crate::FontSystem::clusters) does.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Direction, Font};
    /// # cpui_render::doctest::frame(|frame| {
    /// let mut count = 0;
    /// frame.clusters(Font::mono(14.0), "abc", Direction::Ltr, |_| count += 1);
    /// assert_eq!(count, 3);
    /// # });
    /// ```
    pub fn clusters(
        &mut self,
        font: Font,
        text: &str,
        dir: Direction,
        each: impl FnMut(TextCluster),
    ) {
        self.glyphs.clusters(font.parts(), text, dir, each);
    }

    /// Draws the emoji sequence `unit` in `cells` cells of `cell` logical pixels from `x`, and
    /// returns whether it was drawn.
    ///
    /// The emoji font composes it. A narrower picture is centered in the cells it needs, a wider
    /// one scaled down to fit. Returns `false`, to draw per character, for sequences with text
    /// presentation or without an emoji font.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Font};
    /// # cpui_render::doctest::frame(|frame| {
    /// let clip = frame.bounds();
    /// let ink = Color::hex(0x18181b);
    /// let cell = frame.metrics(Font::mono(14.0)).cell;
    /// let family = "👨\u{200d}👩\u{200d}👧";
    /// if !frame.cell_sequence(14.0, (10.0, 30.0), cell, 2, family, ink, clip) {
    ///     // Draw each character with `cell_char` instead.
    /// }
    /// # });
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn cell_sequence(
        &mut self,
        size: f32,
        (x, baseline): (f32, f32),
        cell: f32,
        cells: usize,
        unit: &str,
        color: Color,
        clip: Rect,
    ) -> bool {
        let Some(shaped) = self.glyphs.shaped(unit) else {
            return false;
        };
        let room = cell * cells.max(1) as f32;
        let advance = shaped.advance() * size;
        let size = if advance > room {
            size * room / advance
        } else {
            size
        };
        let advance = advance.min(room);
        // A joined sequence may take more cells than its picture: center it in those it needs.
        let used = (advance / cell).ceil().max(1.0) * cell;
        let at = (x + (used.min(room) - advance) / 2.0, baseline);
        let base = unit.chars().next().unwrap_or(' ');
        self.draw_shaped(size, at, (&shaped, base), color, clip);
        true
    }

    /// Draws the symbol run `run` in the style `style` with the font's ligatures, one character
    /// per cell of `cell` logical pixels, and returns whether it was drawn.
    ///
    /// `(x, baseline)` is the left end of the first cell on the baseline. Ligature glyphs sit on
    /// their characters' cells, so columns stay put. Returns `false`, to draw per character, when
    /// the font has no ligature for the run or a character needs a fallback font.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Font};
    /// # cpui_render::doctest::frame(|frame| {
    /// let clip = frame.bounds();
    /// let ink = Color::hex(0x18181b);
    /// let cell = frame.metrics(Font::mono(14.0)).cell;
    /// let run = "=>";
    /// let at = (10.0, 30.0);
    /// if !frame.cell_ligatures(Font::mono(14.0), at, cell, run, ink, clip) {
    ///     for (column, c) in run.chars().enumerate() {
    ///         let x = 10.0 + column as f32 * cell;
    ///         frame.cell_char(Font::mono(14.0), (x, 30.0), cell, 1, c, ink, clip);
    ///     }
    /// }
    /// # });
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn cell_ligatures(
        &mut self,
        font: Font,
        (x, baseline): (f32, f32),
        cell: f32,
        run: &str,
        color: Color,
        clip: Rect,
    ) -> bool {
        let (kind, style, size) = font.parts();
        let Some(ligated) = self.glyphs.ligatures(kind, style.italic, run) else {
            return false;
        };
        let chars: Vec<char> = run.chars().collect();
        for &(at, glyph, dx, dy) in &ligated.glyphs {
            let pen = (x + at as f32 * cell + dx * size, baseline - dy * size);
            let base = chars.get(at).copied().unwrap_or(' ');
            let synthesized = (self.slanted(style, ligated.slot), 0);
            self.draw_glyph(
                synthesized,
                size,
                pen,
                base,
                (ligated.slot, glyph),
                color,
                clip,
            );
        }
        true
    }
}

#[cfg(test)]
mod tests;
