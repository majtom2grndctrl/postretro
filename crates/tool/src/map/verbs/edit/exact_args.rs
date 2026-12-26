//! What the geometry verbs read from the command line, exactly: typed
//! coordinates, boxes, the grid, and textures by face normal.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use num_traits::{Signed, Zero};

use crate::map::exact::{Plane, Point, Q, Solid, decimal, on_grid, printed};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::select::suggest::close_matches;
use crate::map::verbs::refusal::{Refusal, usage};

/// A typed number: a plain decimal that a face line can print exactly.
pub(super) fn number(verb: &str, text: &str) -> Result<Q, Refusal> {
    let value = decimal(text, false).ok_or_else(|| {
        usage(format!(
            "{verb}: `{text}` is not a plain decimal number (no exponent form)"
        ))
    })?;
    if printed(&value).is_none() {
        return Err(usage(format!(
            "{verb}: `{text}` has more digits than a map can state exactly"
        )));
    }
    Ok(value)
}

/// `x,y,z`.
pub(super) fn point(verb: &str, text: &str) -> Result<Point, Refusal> {
    let parts: Vec<&str> = text.split(',').collect();
    let [x, y, z] = parts[..] else {
        return Err(usage(format!("{verb}: `{text}` is not a point x,y,z")));
    };
    Ok(Point([
        number(verb, x)?,
        number(verb, y)?,
        number(verb, z)?,
    ]))
}

/// `x,y,z..x,y,z`, corners in any order, as least and greatest corner.
pub(super) fn corners(verb: &str, text: &str) -> Result<(Point, Point), Refusal> {
    // `0,0,0...64,64,64` would split as `0,0,0` .. `.64,64,64`; refuse it.
    let (a, b) = text
        .split_once("..")
        .filter(|_| !text.contains("..."))
        .ok_or_else(|| usage(format!("{verb}: `{text}` is not a box x,y,z..x,y,z")))?;
    let (a, b) = (point(verb, a)?, point(verb, b)?);
    let low = Point(std::array::from_fn(|axis| {
        a.0[axis].clone().min(b.0[axis].clone())
    }));
    let high = Point(std::array::from_fn(|axis| {
        a.0[axis].clone().max(b.0[axis].clone())
    }));
    Ok((low, high))
}

/// The solid between two corners. `Err` names the axis on which it is flat.
pub(super) fn box_solid(low: &Point, high: &Point) -> Result<Solid, &'static str> {
    let mut planes = Vec::with_capacity(6);
    for (axis, name) in ["x", "y", "z"].into_iter().enumerate() {
        if low.0[axis] == high.0[axis] {
            return Err(name);
        }
        // Callers may pass the corners in either order.
        let (least, greatest) = (
            low.0[axis].clone().min(high.0[axis].clone()),
            low.0[axis].clone().max(high.0[axis].clone()),
        );
        planes.push(Plane::axial(axis, &least).flipped());
        planes.push(Plane::axial(axis, &greatest));
    }
    Ok(Solid::from_planes(planes).expect("a box with volume is a closed solid"))
}

/// `--grid`: a step every vertex a run creates or moves lies on, or none.
pub(super) fn grid(verb: &str, typed: Option<&str>) -> Result<Option<Q>, Refusal> {
    match typed {
        None => Ok(Some(Q::from_integer(1.into()))),
        Some("none") => Ok(None),
        Some(text) => {
            let step = number(verb, text)?;
            if !step.is_positive() {
                return Err(usage(format!(
                    "{verb}: --grid takes a step above 0, or none"
                )));
            }
            Ok(Some(step))
        }
    }
}

/// The first vertex of `solid` off `grid`, as text.
pub(super) fn off_grid(solid: &Solid, grid: &Option<Q>) -> Option<String> {
    let step = grid.as_ref()?;
    solid
        .vertices()
        .into_iter()
        .find(|vertex| vertex.0.iter().any(|value| !on_grid(value, step)))
        .map(point_text)
}

/// A point as `x,y,z`, each as [`coordinate_text`] gives it.
pub(super) fn point_text(point: &Point) -> String {
    point
        .0
        .iter()
        .map(coordinate_text)
        .collect::<Vec<_>>()
        .join(",")
}

/// A coordinate, exact where a number states it and otherwise as the
/// nearest double.
pub(super) fn coordinate_text(value: &Q) -> String {
    printed(value).unwrap_or_else(|| {
        let approx = num_traits::ToPrimitive::to_f64(value).unwrap_or(f64::NAN);
        format!("{approx}…")
    })
}

/// A solid's bounds as a brush descriptor prints them.
pub(super) fn bounds_text(solid: &Solid) -> String {
    let vertices = solid.vertices();
    let pick = |greatest: bool| {
        Point(std::array::from_fn(|axis| {
            let values = vertices.iter().map(|vertex| vertex.0[axis].clone());
            if greatest { values.max() } else { values.min() }.unwrap_or_else(Q::zero)
        }))
    };
    format!(
        "brush[{}..{}]",
        point_text(&pick(false)),
        point_text(&pick(true))
    )
}

/// `+x=<name>`, `-z=<name>` … : a texture for the faces whose normal is
/// that axis direction.
pub(super) fn axis_texture(word: &str) -> Option<(usize, bool, &str)> {
    let (axis, name) = word.split_once('=')?;
    let positive = match axis.as_bytes().first()? {
        b'+' => true,
        b'-' => false,
        _ => return None,
    };
    let index = match &axis[1..] {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        _ => return None,
    };
    Some((index, positive, name))
}

/// The face's axis direction, when the plane is axial.
pub(super) fn plane_direction(plane: &Plane) -> Option<(usize, bool)> {
    let axis = plane.axis()?;
    Some((axis, plane.normal[axis].is_positive()))
}

/// Refuses a typed texture name TrenchBroom could not read back from a face
/// line, as a bad argument: an empty name, whitespace other than a space or
/// a tab (written unquoted, the map's next read splits it), a double quote
/// or line break, or a trailing backslash that would escape the closing quote.
pub(super) fn unwritable_texture(verb: &str, name: &str) -> Result<(), Refusal> {
    if name.is_empty() {
        return Err(usage(format!("{verb}: a texture name cannot be empty")));
    }
    if let Some(blank) = name
        .chars()
        .find(|&c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n' | '\r'))
    {
        return Err(usage(format!(
            "{verb}: texture `{name}` holds whitespace U+{:04X}; a texture name may hold \
             spaces and tabs, no other whitespace",
            u32::from(blank)
        )));
    }
    if name.contains(['"', '\n', '\r']) {
        return Err(usage(format!(
            "{verb}: texture `{name}` holds a double quote or a line break, which a face line \
             cannot hold"
        )));
    }
    if name.ends_with('\\') {
        return Err(usage(format!(
            "{verb}: texture `{name}` ends in a backslash, which would escape its closing quote"
        )));
    }
    Ok(())
}

/// The warning for a texture TrenchBroom does not find, with close matches.
pub(super) fn texture_warning(sizes: &TextureSizes, name: &str) -> Option<String> {
    if sizes.knows(name) {
        return None;
    }
    let mut warning = format!("texture `{name}` is not under the map's textures folder");
    let close = close_matches(name, sizes.names());
    if let Some(suggestion) = crate::map::fgd::did_you_mean(&close) {
        warning.push_str(&format!("; {suggestion}?"));
    }
    warning.push_str("; written as typed");
    Some(warning)
}
