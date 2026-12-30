//! A small TrueType font holding the glyphs a document uses (#27417), for a PDF's `FontFile2`: the
//! tables a CIDFontType2 needs (ISO 32000-1 9.9) and nothing else of the face.
//!
//! - **Glyphs** are the outlines the scene already holds: lines and parabolas, a `glyf` table's own
//!   curves, so nothing is refitted and no font file is read. A face whose outlines hold cubics
//!   (CFF) has no such font ([`units`] gives none).
//! - **Units** are the face's own when its points are whole numbers, as a static face's are. A
//!   variable face's points are between them, so its em is counted finer, up to the format's 16384.
//! - **No hinting:** the face's instructions belong to its own glyph numbers and tables, and are left
//!   out.
//! - **Hostile sizes:** a point, advance or table past what its field holds gives no font, and the
//!   caller keeps its Type 3 one.

use cad_values::{Seg2, Vec2};
use solidcraft_geom::paper::text::{Font, FontGlyph};
use solidcraft_geom::prelude::*;

/// The most units to the em a TrueType font has.
const MAX_UNITS_PER_EM: u16 = 16384;
/// How far from a whole number a point counts as on it, in font units.
const WHOLE: f64 = 1e-6;
/// The flag of a point that is on its curve.
const ON_CURVE: u8 = 1;

/// One glyph as the font's tables hold it.
pub(super) struct Glyph {
    advance: u16,
    /// Its left, bottom, right and top.
    bounds: [i16; 4],
    points: u16,
    contours: u16,
    /// Its `glyf` record, padded to 4 bytes; empty for a glyph with no outline.
    record: Vec<u8>,
}

/// How many of the font file's units each of `font`'s is, when all its glyphs fit a TrueType font.
pub(super) fn units(font: &Font) -> Option<u16> {
    let points = || font.glyphs.values().flat_map(|g| &g.outline).flat_map(|l| &l.segs).flat_map(ends);
    let whole = points().all(|p| is_whole(p.x) && is_whole(p.y));
    let scale = if whole { 1 } else { MAX_UNITS_PER_EM.checked_div(font.units_per_em)?.max(1) };
    font.glyphs.values().all(|g| glyph(g, scale).is_some()).then_some(scale)
}

/// Whether a font unit count has no fraction but rounding.
fn is_whole(v: f64) -> bool {
    (v - v.round()).abs() <= WHOLE
}

/// A piece's points.
fn ends(seg: &Seg2) -> [Vec2; 3] {
    match *seg {
        Seg2::Conic { a, apex, b, .. } => [a, apex, b],
        _ => [seg.start(), seg.start(), seg.end()],
    }
}

/// `glyph` with `scale` file units to each of its own; none when it holds a curve or a size a
/// `glyf` table can't.
pub(super) fn glyph(glyph: &FontGlyph, scale: u16) -> Option<Glyph> {
    let at = |p: Vec2| Some((whole(p.x * f64::from(scale))?, whole(p.y * f64::from(scale))?));
    let mut points: Vec<(i16, i16, u8)> = Vec::new();
    let mut last_points: Vec<u16> = Vec::new();
    for l in &glyph.outline {
        let from = points.len();
        for seg in &l.segs {
            let start = at(seg.start())?;
            points.push((start.0, start.1, ON_CURVE));
            match *seg {
                Seg2::Line { .. } => {}
                Seg2::Conic { apex, w, .. } if (w - 1.0).abs() <= 1e-12 => {
                    let control = at(apex)?;
                    points.push((control.0, control.1, 0));
                }
                _ => return None,
            }
        }
        if points.len() > from {
            last_points.push(u16::try_from(points.len()).ok()?.checked_sub(1)?);
        }
    }
    let advance = glyph.advance.checked_mul(scale)?;
    let count = u16::try_from(points.len()).ok()?;
    let Some(first) = points.first() else {
        return Some(Glyph { advance, bounds: [0; 4], points: 0, contours: 0, record: Vec::new() });
    };
    let bounds = points.iter().fold([first.0, first.1, first.0, first.1], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
    let mut record = Vec::new();
    put(&mut record, i16::try_from(last_points.len()).ok()?);
    bounds.iter().for_each(|b| put(&mut record, *b));
    last_points.iter().for_each(|last| record.extend(last.to_be_bytes()));
    put(&mut record, 0); // no instructions
    record.extend(points.iter().map(|p| p.2));
    for of in [|p: &(i16, i16, u8)| p.0, |p: &(i16, i16, u8)| p.1] {
        let mut before = 0i16;
        for p in &points {
            put(&mut record, of(p).checked_sub(before)?);
            before = of(p);
        }
    }
    record.resize(record.len().next_multiple_of(4), 0);
    Some(Glyph { advance, bounds, points: count, contours: u16::try_from(last_points.len()).ok()?, record })
}

fn whole(x: f64) -> Option<i16> {
    let x = x.round();
    (f64::from(i16::MIN) <= x && x <= f64::from(i16::MAX)).then_some(x as i16)
}

fn put(out: &mut Vec<u8>, x: i16) {
    out.extend(x.to_be_bytes());
}

/// What the font's own tables say of the face.
pub(super) struct Face {
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
    pub italic: bool,
}

/// The font file: `glyphs` numbered from 1, after an empty `.notdef`. None when a table would be
/// longer than its fields can say.
pub(super) fn file<'a>(face: &Face, glyphs: impl Iterator<Item = &'a Glyph>) -> Option<Vec<u8>> {
    static MISSING: Glyph = Glyph { advance: 0, bounds: [0; 4], points: 0, contours: 0, record: Vec::new() };
    let glyphs: Vec<&Glyph> = std::iter::once(&MISSING).chain(glyphs).collect();
    let count = u16::try_from(glyphs.len()).ok()?;
    let (mut glyf, mut loca, mut hmtx) = (Vec::new(), vec![0u8; 4], Vec::new());
    for g in &glyphs {
        glyf.extend_from_slice(&g.record);
        loca.extend(u32::try_from(glyf.len()).ok()?.to_be_bytes());
        hmtx.extend(g.advance.to_be_bytes());
        put(&mut hmtx, g.bounds[0]);
    }
    let drawn = || glyphs.iter().filter(|g| g.points > 0);
    let least = |side: usize| drawn().filter_map(|g| g.bounds.get(side).copied()).min().unwrap_or(0);
    let most = |side: usize| drawn().filter_map(|g| g.bounds.get(side).copied()).max().unwrap_or(0);
    let bounds = [least(0), least(1), most(2), most(3)];
    let right = drawn().map(|g| i32::from(g.advance) - i32::from(g.bounds[2])).min().unwrap_or(0);

    let mut head = Vec::new();
    head.extend([0, 1, 0, 0, 0, 1, 0, 0]); // version 1.0, revision 1.0
    head.extend([0; 4]); // the whole file's checksum, set last
    head.extend(0x5F0F_3CF5_u32.to_be_bytes());
    head.extend(3u16.to_be_bytes()); // the baseline is at y = 0 and each left side at x = 0
    head.extend(face.units_per_em.to_be_bytes());
    head.extend([0; 16]); // no dates, so a scene always gives the same bytes
    bounds.iter().for_each(|b| put(&mut head, *b));
    head.extend(if face.italic { 2u16 } else { 0 }.to_be_bytes());
    head.extend(6u16.to_be_bytes()); // the smallest readable size, in pixels
    put(&mut head, 2); // glyphs run both ways
    put(&mut head, 1); // `loca` holds 4-byte offsets
    put(&mut head, 0);

    let mut hhea = vec![0, 1, 0, 0];
    put(&mut hhea, face.ascent);
    put(&mut hhea, face.descent);
    put(&mut hhea, 0);
    hhea.extend(glyphs.iter().map(|g| g.advance).max().unwrap_or(0).to_be_bytes());
    put(&mut hhea, bounds[0]);
    put(&mut hhea, i16::try_from(right).unwrap_or(i16::MIN));
    put(&mut hhea, bounds[2]);
    put(&mut hhea, 1); // an upright caret
    hhea.extend([0; 14]);
    hhea.extend(count.to_be_bytes());

    let mut maxp = vec![0, 1, 0, 0];
    maxp.extend(count.to_be_bytes());
    maxp.extend(glyphs.iter().map(|g| g.points).max().unwrap_or(0).to_be_bytes());
    maxp.extend(glyphs.iter().map(|g| g.contours).max().unwrap_or(0).to_be_bytes());
    maxp.extend([0; 4]); // no composite glyphs
    maxp.extend(2u16.to_be_bytes());
    maxp.extend([0; 16]); // no instructions

    // In the order of their tags, as the directory must be.
    let tables: [(&[u8; 4], &[u8]); 6] = [(b"glyf", &glyf), (b"head", &head), (b"hhea", &hhea), (b"hmtx", &hmtx), (b"loca", &loca), (b"maxp", &maxp)];
    let mut out = vec![0, 1, 0, 0];
    // Six tables: the largest power of two in it is 4, 16 bytes to a record.
    [6u16, 64, 2, 32].iter().for_each(|n| out.extend(n.to_be_bytes()));
    let mut at = out.len().checked_add(tables.len().checked_mul(16)?)?;
    let head_at = at.checked_add(glyf.len())?;
    for (tag, table) in tables {
        out.extend_from_slice(tag);
        out.extend(sum(table).to_be_bytes());
        out.extend(u32::try_from(at).ok()?.to_be_bytes());
        out.extend(u32::try_from(table.len()).ok()?.to_be_bytes());
        at = at.checked_add(table.len().checked_next_multiple_of(4)?)?;
    }
    for (_, table) in tables {
        out.extend_from_slice(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(sum(&out));
    out.get_mut(head_at.checked_add(8)?..head_at.checked_add(12)?)?.copy_from_slice(&adjustment.to_be_bytes());
    Some(out)
}

/// A table's checksum: its bytes as big-endian words, padded with zeros, added up.
fn sum(table: &[u8]) -> u32 {
    table.chunks(4).fold(0u32, |total, word| {
        let mut bytes = [0u8; 4];
        bytes.iter_mut().zip(word).for_each(|(to, from)| *to = *from);
        total.wrapping_add(u32::from_be_bytes(bytes))
    })
}
