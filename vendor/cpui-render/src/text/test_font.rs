//! Minimal TrueType fonts for tests, with chosen names, weight and style.

/// Returns a minimal TrueType font without characters, whose typographic names equal the legacy
/// ones.
pub(crate) fn font(family: &str, subfamily: &str, weight: u16, italic: bool) -> Vec<u8> {
    font_covering(family, subfamily, weight, italic, &[])
}

/// Like [`font`], mapping each of `chars` to a blank glyph.
pub(crate) fn font_covering(
    family: &str,
    subfamily: &str,
    weight: u16,
    italic: bool,
    chars: &[char],
) -> Vec<u8> {
    let names = Names {
        family,
        subfamily,
        typographic_family: Some(family),
        typographic_subfamily: Some(subfamily),
    };
    build(&names, weight, italic, chars)
}

/// A face's names: the legacy family of up to four styles, and the typographic names of the whole
/// family, which some fonts omit.
pub(crate) struct Names<'a> {
    pub(crate) family: &'a str,
    pub(crate) subfamily: &'a str,
    pub(crate) typographic_family: Option<&'a str>,
    pub(crate) typographic_subfamily: Option<&'a str>,
}

/// Returns a minimal TrueType font named by `names`, without characters.
pub(crate) fn named(names: &Names<'_>, weight: u16, italic: bool) -> Vec<u8> {
    build(names, weight, italic, &[])
}

fn build(names: &Names<'_>, weight: u16, italic: bool, chars: &[char]) -> Vec<u8> {
    let bold = weight >= 600;
    // `.notdef`, then one glyph per character.
    let glyphs = chars.len() as u16 + 1;
    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"OS/2", os2(weight, bold, italic)),
        (b"cmap", cmap(chars)),
        (b"glyf", Vec::new()),
        (b"head", head(bold, italic)),
        (b"hhea", hhea(glyphs)),
        (b"hmtx", hmtx(glyphs)),
        (b"loca", loca(glyphs)),
        (b"maxp", maxp(glyphs)),
        (b"name", name(names)),
        (b"post", post()),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let count = tables.len() as u16;
    let mut power = 1u16;
    while power * 2 <= count {
        power *= 2;
    }
    let mut out = Vec::new();
    be32(&mut out, 0x0001_0000);
    be16(&mut out, count);
    be16(&mut out, power * 16);
    be16(&mut out, power.trailing_zeros() as u16);
    be16(&mut out, count * 16 - power * 16);

    let mut offset = 12 + 16 * u32::from(count);
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        be32(&mut out, checksum(data));
        be32(&mut out, offset);
        be32(&mut out, data.len() as u32);
        body.extend_from_slice(data);
        let padded = (data.len() + 3) & !3;
        body.resize(body.len() + padded - data.len(), 0);
        offset += padded as u32;
    }
    out.extend_from_slice(&body);
    out
}

/// Returns a minimal TrueType collection.
pub(crate) fn collection(faces: &[(&str, &str, u16, bool)]) -> Vec<u8> {
    let mut fonts: Vec<Vec<u8>> = faces
        .iter()
        .map(|(family, subfamily, weight, italic)| font(family, subfamily, *weight, *italic))
        .collect();
    let header = 12 + 4 * fonts.len() as u32;
    let mut offsets = Vec::new();
    let mut start = header;
    for font in &fonts {
        offsets.push(start);
        start += font.len() as u32;
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    be32(&mut out, 0x0001_0000);
    be32(&mut out, fonts.len() as u32);
    for offset in &offsets {
        be32(&mut out, *offset);
    }
    for (font, start) in fonts.iter_mut().zip(offsets) {
        // Table offsets in a collection are from the start of the file.
        let count = u16::from_be_bytes([font[4], font[5]]) as usize;
        for index in 0..count {
            let at = 12 + 16 * index + 8;
            let offset = u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
            font[at..at + 4].copy_from_slice(&(start + offset).to_be_bytes());
        }
        out.extend_from_slice(font);
    }
    out
}

/// Sums big-endian 4-byte words, zero-padding the tail.
fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

fn be16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn be32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// `head` table. Style only sets `macStyle`; fontconfig mainly reads `OS/2`.
fn head(bold: bool, italic: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(54);
    be32(&mut out, 0x0001_0000);
    be32(&mut out, 0x0001_0000);
    be32(&mut out, 0);
    be32(&mut out, 0x5F0F_3CF5);
    be16(&mut out, 0x0003);
    be16(&mut out, 1000);
    out.extend_from_slice(&[0; 16]);
    for value in [0i16, 0, 1000, 1000] {
        be16(&mut out, value as u16);
    }
    be16(&mut out, u16::from(bold) | u16::from(italic) << 1);
    be16(&mut out, 8);
    be16(&mut out, 2);
    be16(&mut out, 0);
    be16(&mut out, 0);
    assert_eq!(out.len(), 54);
    out
}

fn hhea(glyphs: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    be32(&mut out, 0x0001_0000);
    for value in [800i16, -200, 0] {
        be16(&mut out, value as u16);
    }
    be16(&mut out, 500);
    for value in [0i16, 0, 500] {
        be16(&mut out, value as u16);
    }
    be16(&mut out, 1);
    be16(&mut out, 0);
    be16(&mut out, 0);
    out.extend_from_slice(&[0; 8]);
    be16(&mut out, 0);
    be16(&mut out, glyphs);
    assert_eq!(out.len(), 36);
    out
}

fn maxp(glyphs: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    be32(&mut out, 0x0001_0000);
    be16(&mut out, glyphs);
    out.extend_from_slice(&[0; 26]);
    assert_eq!(out.len(), 32);
    out
}

fn hmtx(glyphs: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 * usize::from(glyphs));
    for _ in 0..glyphs {
        be16(&mut out, 500);
        be16(&mut out, 0);
    }
    out
}

/// `loca` table (short format) for empty glyphs.
fn loca(glyphs: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 * usize::from(glyphs) + 2);
    for _ in 0..=glyphs {
        be16(&mut out, 0);
    }
    out
}

/// `cmap` table: one format 4 Windows BMP subtable mapping `chars` to glyphs 1 onward.
fn cmap(chars: &[char]) -> Vec<u8> {
    let mut chars: Vec<u16> = chars.iter().map(|&c| c as u16).collect();
    chars.sort_unstable();
    // One segment per character, then the required 0xFFFF segment.
    let segments = chars.len() as u16 + 1;
    let search = 2 * (1u16 << (15 - segments.leading_zeros()));
    let mut table = Vec::new();
    be16(&mut table, 4);
    be16(&mut table, 16 + 8 * segments);
    be16(&mut table, 0);
    be16(&mut table, 2 * segments);
    be16(&mut table, search);
    be16(&mut table, (search / 2).trailing_zeros() as u16);
    be16(&mut table, 2 * segments - search);
    for &c in &chars {
        be16(&mut table, c);
    }
    be16(&mut table, 0xFFFF);
    be16(&mut table, 0);
    for &c in &chars {
        be16(&mut table, c);
    }
    be16(&mut table, 0xFFFF);
    for (glyph, &c) in (1u16..).zip(&chars) {
        be16(&mut table, glyph.wrapping_sub(c));
    }
    be16(&mut table, 1);
    for _ in 0..segments {
        be16(&mut table, 0);
    }

    let mut out = Vec::with_capacity(12 + table.len());
    be16(&mut out, 0);
    be16(&mut out, 1);
    be16(&mut out, 3);
    be16(&mut out, 1);
    be32(&mut out, 12);
    out.extend_from_slice(&table);
    out
}

/// `name` table with Windows Unicode records.
fn name(names: &Names<'_>) -> Vec<u8> {
    let (family, subfamily) = (names.family, names.subfamily);
    let full = format!("{family} {subfamily}");
    let postscript: String = family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let postscript = format!("{postscript}-{subfamily}");
    let mut entries = vec![
        (1u16, family),
        (2, subfamily),
        (4, full.as_str()),
        (6, postscript.as_str()),
    ];
    entries.extend(names.typographic_family.map(|family| (16, family)));
    entries.extend(names.typographic_subfamily.map(|subfamily| (17, subfamily)));

    let mut records = Vec::new();
    let mut storage = Vec::new();
    let mut offset = 0u16;
    for &(id, value) in &entries {
        let mut bytes = Vec::new();
        for unit in value.encode_utf16() {
            be16(&mut bytes, unit);
        }
        be16(&mut records, 3);
        be16(&mut records, 1);
        be16(&mut records, 0x0409);
        be16(&mut records, id);
        be16(&mut records, bytes.len() as u16);
        be16(&mut records, offset);
        offset += bytes.len() as u16;
        storage.extend_from_slice(&bytes);
    }

    let mut out = Vec::new();
    be16(&mut out, 0);
    be16(&mut out, entries.len() as u16);
    be16(&mut out, 6 + 12 * entries.len() as u16);
    out.extend_from_slice(&records);
    out.extend_from_slice(&storage);
    out
}

/// `OS/2` table, where fontconfig reads weight and slant.
fn os2(weight: u16, bold: bool, italic: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(96);
    be16(&mut out, 4);
    be16(&mut out, 500);
    be16(&mut out, weight);
    be16(&mut out, 5);
    be16(&mut out, 0);
    for value in [650i16, 600, 0, 75] {
        be16(&mut out, value as u16);
    }
    for value in [650i16, 600, 0, 350] {
        be16(&mut out, value as u16);
    }
    for value in [50i16, 250] {
        be16(&mut out, value as u16);
    }
    be16(&mut out, 0);
    out.extend_from_slice(&[0; 10]);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(b"CPUI");
    let mut selection = if bold { 0x20 } else { 0 };
    if italic {
        selection |= 0x01;
    }
    if !bold && !italic {
        selection |= 0x40;
    }
    be16(&mut out, selection);
    be16(&mut out, 0xFFFF);
    be16(&mut out, 0);
    for value in [800i16, -200, 0] {
        be16(&mut out, value as u16);
    }
    be16(&mut out, 800);
    be16(&mut out, 200);
    be32(&mut out, 1);
    be32(&mut out, 0);
    be16(&mut out, 500);
    be16(&mut out, 700);
    be16(&mut out, 0);
    be16(&mut out, 32);
    be16(&mut out, 1);
    assert_eq!(out.len(), 96);
    out
}

/// `post` table, version 3 (no glyph names).
fn post() -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    be32(&mut out, 0x0003_0000);
    be32(&mut out, 0);
    be16(&mut out, (-100i16) as u16);
    be16(&mut out, 50);
    be32(&mut out, 0);
    for _ in 0..4 {
        be32(&mut out, 0);
    }
    assert_eq!(out.len(), 32);
    out
}
