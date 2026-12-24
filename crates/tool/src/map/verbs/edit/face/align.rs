//! `face align reset|fit [u,v]`. `reset` gives each face the alignment a
//! new face of its texture takes (`edit::new_face`), axes from its normal
//! as a new face's; `fit` scales each face so its texture repeats `u,v`
//! times across it, sized by `diff`'s texture rule, and changes no other
//! field.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{BTreeMap, HashMap};

use glam::DVec3;

use super::super::faces::{self, HeldFace};
use super::super::{Opening, Session, open};
use super::{path_and_rest, realign};
use crate::map::dialect::Dialect;
use crate::map::document::{Document, Face};
use crate::map::edit::uv::{self, Alignment};
use crate::map::exact::new_surface;
use crate::map::geometry::{Hull, Plane};
use crate::map::output::Output;
use crate::map::query::diff::textures::{Lookup, Size, TextureSizes};
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::Seams;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::{style, vm};

/// What `face align` does to each face.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Reset,
    /// Repeats across the face along each texture axis.
    Fit([f32; 2]),
}

pub(super) fn align(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "align")?;
    let mode = mode(&mut terms)?;
    if terms.is_empty() {
        return Err(usage("face align needs a selection before its mode"));
    }
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = faces::select(&session, &terms, args.all)?;
    match mode {
        Mode::Reset => realign(
            &mut session,
            &selected,
            &sizes,
            "face align reset",
            |_, read| reset(&opening, read),
        ),
        Mode::Fit(counts) => {
            let found = texture_sizes(&mut session, &selected, &sizes);
            if session.problems.is_empty() {
                let polygons = polygons(&opening.input.maps[0].document, &selected);
                realign(
                    &mut session,
                    &selected,
                    &sizes,
                    "face align fit",
                    |held, read| {
                        let key = read.surface.texture.to_lowercase();
                        let size = found.get(&key).ok_or("its texture's size is not known")?;
                        fit(read, polygons.get(&held.face), *size, counts)
                    },
                );
            }
        }
    }
    session.finish(seams)
}

/// The mode, the last word or, for `fit` with counts, the word before
/// them, taken off `terms`.
fn mode(terms: &mut Vec<String>) -> Result<Mode, Refusal> {
    let needs = || {
        usage("face align needs a selection, then reset, or fit with optional u,v repeats, last")
    };
    let last = terms.pop().ok_or_else(needs)?;
    match last.as_str() {
        "reset" => return Ok(Mode::Reset),
        "fit" => return Ok(Mode::Fit([1.0, 1.0])),
        _ => {}
    }
    if terms.last().map(String::as_str) != Some("fit") {
        return Err(needs());
    }
    terms.pop();
    Ok(Mode::Fit(counts(&last)?))
}

/// `fit`'s `u,v`: two repeat counts, each a finite number above 0.
fn counts(typed: &str) -> Result<[f32; 2], Refusal> {
    let bad = |reason: &str| usage(format!("face align fit `{typed}`: {reason}"));
    let numbers = typed
        .split(',')
        .map(|part| part.trim().parse::<f32>().ok().filter(|n| n.is_finite()))
        .collect::<Option<Vec<f32>>>()
        .ok_or_else(|| bad("takes two repeat counts, u,v"))?;
    let [u, v] = numbers[..] else {
        return Err(bad("takes two repeat counts, u,v"));
    };
    if u <= 0.0 || v <= 0.0 {
        return Err(bad("a repeat count is above 0"));
    }
    Ok([u, v])
}

/// `read` as a new face of its texture is aligned in this map: the new-face
/// rule's scale, offset and rotation, and on a Valve 220 face the axes
/// TrenchBroom's constructor gives a face on its plane. The name stays.
fn reset(opening: &Opening, read: &Face) -> Result<Face, String> {
    if Alignment::read(&read.surface).is_none() {
        return Err(unreadable_fields());
    }
    if read.surface.states_axes() && vm::Plane::from_points(&read.points).is_none() {
        return Err("its points lie on one line, so it has no plane to take axes from".to_string());
    }
    let texture = &read.surface.texture;
    let dialect = if read.surface.states_axes() {
        Dialect::Valve
    } else {
        Dialect::Standard
    };
    let resolved = opening.new_face(texture);
    let fresh = new_surface(texture, dialect, &read.points, &resolved.attributes);
    let alignment = Alignment::read(&fresh).expect("a new face's surface reads");
    Ok(uv::realigned(read, &alignment))
}

/// Each texture of `selected` faces as TrenchBroom finds it, by its name
/// lowercased. One not found, or found with no readable size, joins the
/// run's problems, once per texture.
fn texture_sizes(
    session: &mut Session<'_>,
    selected: &[HeldFace],
    sizes: &TextureSizes,
) -> HashMap<String, Size> {
    let mut faces_of: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for held in selected {
        let texture = session.index.face_texture(held.face);
        faces_of
            .entry(texture.to_lowercase())
            .or_insert_with(|| (texture.to_string(), 0))
            .1 += 1;
    }
    let mut found = HashMap::new();
    for (key, (texture, faces)) in faces_of {
        let counted = super::super::retexture::faces_text(faces);
        match sizes.lookup(&texture) {
            Lookup::Found(size) => {
                found.insert(key, size);
            }
            Lookup::Missing => session.problems.push(format!(
                "texture `{texture}` ({counted}) is not found under the map's textures \
                 folder; fit needs its size"
            )),
            Lookup::Unreadable(png) => session.problems.push(format!(
                "texture `{texture}` ({counted}): {} cannot be read as a PNG; fit needs \
                 its size",
                png.display()
            )),
        }
    }
    found
}

/// Each selected face's polygon in the map as read, by view face index;
/// none for a face whose brush is not a closed solid. Each brush's hull is
/// built once.
fn polygons(document: &Document, selected: &[HeldFace]) -> HashMap<usize, Vec<DVec3>> {
    let mut hulls: HashMap<_, Option<Hull>> = HashMap::new();
    let mut out = HashMap::new();
    for held in selected {
        let hull = hulls.entry(held.node).or_insert_with(|| {
            let brush = document.entities[held.entity]
                .brushes
                .iter()
                .find(|brush| brush.id == held.node)?;
            let planes: Vec<Option<Plane>> = brush
                .faces
                .iter()
                .map(|face| Plane::from_points(&face.points))
                .collect();
            Hull::of(&planes)
        });
        let polygon = hull
            .as_ref()
            .and_then(|hull| hull.faces.iter().find(|face| face.line == held.line))
            .map(|face| face.polygon.clone())
            .filter(|polygon| !polygon.is_empty());
        if let Some(polygon) = polygon {
            out.insert(held.face, polygon);
        }
    }
    out
}

/// `read` scaled so a texture of `size` repeats `counts` times across
/// `polygon`: along each texture axis as TrenchBroom projects it
/// ([`uv::extents`]), the polygon's extent over the texture's size times
/// the count, with the sign of the scale held (read as drawn). A scale that
/// TrenchBroom would draw as 1 refuses ([`uv::draws_as_one`]).
fn fit(
    read: &Face,
    polygon: Option<&Vec<DVec3>>,
    size: Size,
    counts: [f32; 2],
) -> Result<Face, String> {
    let mut alignment = Alignment::read(&read.surface).ok_or_else(unreadable_fields)?;
    let polygon = polygon.ok_or("its brush is not a closed solid, so the face has no extent")?;
    let extents = uv::extents(read, polygon).ok_or("its plane cannot be read")?;
    for (axis, extent) in extents.into_iter().enumerate() {
        let name = ["u", "v"][axis];
        if extent.is_nan() || extent <= 0.0 {
            return Err(format!(
                "the face has no extent along the texture's {name} axis"
            ));
        }
        let held = uv::drawn_scale(alignment.attributes.scale[axis]);
        let repeat = f64::from(size[axis]) * f64::from(counts[axis]);
        let scale = (extent / repeat) as f32;
        if uv::draws_as_one(scale) {
            return Err(format!(
                "the fit needs {name} scale {}, within 0.001 of 0, which TrenchBroom draws as 1",
                style::number(uv::from_f32(scale))
            ));
        }
        alignment.attributes.scale[axis] = if held < 0.0 { -scale } else { scale };
    }
    Ok(uv::realigned(read, &alignment))
}

fn unreadable_fields() -> String {
    "its alignment fields are not all numbers, so the edit cannot read them".to_string()
}
