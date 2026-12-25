//! Map text builders for the `map` tests, in the layout TrenchBroom writes.
//!
//! See: context/lib/testing_guide.md

use std::fs;
use std::path::{Path, PathBuf};

use glam::DVec3;

use super::document::Document;

pub(crate) const HEADER: &str = "// Game: Generic\n// Format: Valve\n";

/// Texture axes as TrenchBroom writes them for an axis-aligned face, in
/// [`cuboid`]'s face order.
const AXES: [&str; 6] = [
    "[ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1",
    "[ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
    "[ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
    "[ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1",
    "[ -1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1",
    "[ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1",
];

/// The three points of each face of a box, in TrenchBroom's order:
/// -x, -y, -z, +z, +y, +x.
fn cuboid_points(min: [f64; 3], max: [f64; 3]) -> [[DVec3; 3]; 6] {
    let (low, high) = (DVec3::from_array(min), DVec3::from_array(max));
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    [
        [low, low + y, low + z],
        [low, low + z, low + x],
        [low, low + x, low + y],
        [high, high + y, high + x],
        [high, high + x, high + z],
        [high, high + z, high + y],
    ]
}

fn point(value: DVec3) -> String {
    format!("( {} {} {} )", value.x, value.y, value.z)
}

/// The face lines of a box whose faces carry `textures`, in the order
/// -x, -y, -z, +z, +y, +x, each point passed through `place`.
pub(crate) fn placed_cuboid(
    min: [f64; 3],
    max: [f64; 3],
    textures: [&str; 6],
    place: impl Fn(DVec3) -> DVec3,
) -> String {
    cuboid_points(min, max)
        .iter()
        .zip(textures)
        .zip(AXES)
        .map(|((points, texture), axes)| {
            let [a, b, c] = points.map(|value| point(place(value)));
            format!("{a} {b} {c} {texture} {axes}\n")
        })
        .collect()
}

pub(crate) fn cuboid(min: [f64; 3], max: [f64; 3], textures: [&str; 6]) -> String {
    placed_cuboid(min, max, textures, |value| value)
}

/// A box with one texture on every face.
pub(crate) fn plain(min: [f64; 3], max: [f64; 3]) -> String {
    cuboid(min, max, ["wall"; 6])
}

/// The face lines of the solid bounded by `planes`: an outward normal and
/// a point on the plane each, all textured `texture`.
pub(crate) fn planes_brush(planes: &[([f64; 3], [f64; 3])], texture: &str) -> String {
    planes
        .iter()
        .map(|&(normal, on)| {
            let normal = DVec3::from_array(normal).normalize();
            let on = DVec3::from_array(on);
            let u = normal.any_orthonormal_vector();
            let v = normal.cross(u);
            // `(third - first) × (second - first)` is the outward normal.
            let [a, b, c] = [on, on + v * 16.0, on + u * 16.0].map(point);
            format!("{a} {b} {c} {texture} [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n")
        })
        .collect()
}

/// One entity as TrenchBroom writes it: its comment, keys, numbered brushes.
pub(crate) fn entity(number: usize, keys: &[(&str, &str)], brushes: &[String]) -> String {
    let mut text = format!("// entity {number}\n{{\n");
    for (key, value) in keys {
        text.push_str(&format!("\"{key}\" \"{value}\"\n"));
    }
    for (index, faces) in brushes.iter().enumerate() {
        text.push_str(&format!("// brush {index}\n{{\n{faces}}}\n"));
    }
    text.push_str("}\n");
    text
}

pub(crate) fn worldspawn(brushes: &[String]) -> String {
    entity(0, &[("classname", "worldspawn")], brushes)
}

pub(crate) fn map(entities: &[String]) -> String {
    format!("{HEADER}{}", entities.concat())
}

pub(crate) fn parse(text: &str) -> Document {
    Document::parse(text.to_string()).expect("the fixture is a valid map")
}

/// `relative`, its parts split by `/`, under `root` in the host's own
/// separators: the path a directory walk of `root` reports.
pub(crate) fn host_path(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Mark the file at `path` read-only.
pub(crate) fn set_read_only(path: &str) {
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions).expect("read-only");
}

/// A folder that refuses new files until this drops, which restores it so
/// the temporary directory can clean up whatever the test does.
#[cfg(unix)]
pub(crate) struct RefusesNewFiles(PathBuf);

#[cfg(unix)]
impl RefusesNewFiles {
    /// `None` when the permission does not bind, as for root: nothing to
    /// observe then.
    pub(crate) fn new(folder: &Path) -> Option<Self> {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).expect("chmod");
        let guard = Self(folder.to_path_buf());
        fs::File::create_new(folder.join("probe"))
            .is_err()
            .then_some(guard)
    }
}

#[cfg(unix)]
impl Drop for RefusesNewFiles {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}
