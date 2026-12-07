//! Colours a render paints with: a stable fill per texture name, a glyph
//! colour per class, and the fixed colours of outlines, notes and text.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;

use crate::map::index::Index;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rgb(pub(crate) u8, pub(crate) u8, pub(crate) u8);

impl Rgb {
    /// `#rrggbb`.
    pub(crate) fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

pub(crate) const BACKGROUND: Rgb = Rgb(255, 255, 255);
/// The edge drawn around a fill.
pub(crate) const FILL_EDGE: Rgb = Rgb(32, 32, 32);
/// A brush beyond the cut, or seen in elevation.
pub(crate) const BEYOND: Rgb = Rgb(144, 144, 144);
/// A brush of a class the game config draws see-through.
pub(crate) const SEE_THROUGH: Rgb = Rgb(32, 112, 208);
pub(crate) const REGION: Rgb = Rgb(208, 32, 140);
pub(crate) const NOTE: Rgb = Rgb(240, 208, 64);
pub(crate) const GLYPH_EDGE: Rgb = Rgb(0, 0, 0);
pub(crate) const TEXT: Rgb = Rgb(0, 0, 0);

/// A colour from a name that every run, platform and build picks alike:
/// FNV-1a with a final mix, never the standard library's seeded hasher.
/// Each channel stays mid-range, clear of the background and the edges.
pub(crate) fn of_name(name: &str) -> Rgb {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.to_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // splitmix64's finalizer, so names that differ in one late byte
    // differ in every channel.
    hash ^= hash >> 30;
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 27;
    hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
    hash ^= hash >> 31;
    let channel = |shift: u32| 56 + ((hash >> shift) & 0xff) as u8 % 144;
    Rgb(channel(0), channel(8), channel(16))
}

/// The texture covering most of a brush's face area; ties go to the name
/// that sorts first. Areas compare rounded to a thousandth of a square
/// unit, so the order the faces are written in cannot change the pick.
pub(crate) fn fill_texture(index: &Index<'_>, brush: usize) -> Option<String> {
    let view = &index.view;
    let brush_view = &view.brushes[brush];
    let hull = brush_view.hull.as_ref()?;
    let mut areas: BTreeMap<String, f64> = BTreeMap::new();
    for face in &hull.faces {
        let texture = index.face_texture(brush_view.faces.start + face.line);
        *areas.entry(texture.to_lowercase()).or_default() +=
            crate::map::geometry::area(&face.polygon);
    }
    let rounded = |area: f64| (area * 1000.0).round() as i64;
    // `BTreeMap` iterates by name, so the first of equal areas wins.
    areas
        .into_iter()
        .fold(
            None,
            |best: Option<(String, i64)>, (name, area)| match best {
                Some((_, best_area)) if best_area >= rounded(area) => best,
                _ => Some((name, rounded(area))),
            },
        )
        .map(|(name, _)| name)
}
