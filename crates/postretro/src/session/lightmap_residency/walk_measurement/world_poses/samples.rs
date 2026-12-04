//! Fixed surface samples for drawn surface: the study harness's sample file,
//! imported and bucketed by this build's cells.
//! See: context/plans/done/occluder-first-partition/measurement/world-poses/README.md

use glam::Vec3;
use postretro_level_loader::LevelWorld;

use super::is_interior;

/// Fixed world points on drawn faces, nudged into open space, written once
/// per map by the study harness (`PR_EXP_SAMPLES`) on the pre-change build.
///
/// The harness draws them over the compiler's `GeometryResult` triangles in
/// order with one sequential generator, so each triangle's draws depend on
/// every earlier triangle. It reads that geometry straight after extraction;
/// the atlas stage then cuts faces into charts and rebuilds the geometry a
/// PRL stores, so no PRL holds the harness's triangles. The sweep imports the
/// file instead of regenerating it, and every build of a map reads the same
/// one.
#[derive(Debug, Clone)]
pub(super) struct SurfaceSamples {
    pub(super) file: String,
    /// Points in the file.
    pub(super) count: usize,
    /// Per cell of this build, the points it locates as interior.
    pub(super) per_cell: Vec<Vec<Vec3>>,
}

impl SurfaceSamples {
    /// Points this build locates in an interior cell; the rest never count.
    pub(super) fn interior(&self) -> usize {
        self.per_cell.iter().map(Vec::len).sum()
    }

    /// The record's `samples` header: the count pairs two records.
    pub(super) fn label(&self) -> String {
        format!(
            "count={} interior={} file={}",
            self.count,
            self.interior(),
            self.file
        )
    }

    pub(super) fn in_cell(&self, cell: usize) -> &[Vec3] {
        self.per_cell.get(cell).map_or(&[], Vec::as_slice)
    }
}

/// Reads the harness's sample file and buckets its points by this build's
/// interior cells, as the harness does.
pub(super) fn read_samples(path: &str, world: &LevelWorld) -> Result<SurfaceSamples, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let points = parse_points(&text).map_err(|why| format!("{path}: {why}"))?;
    Ok(bucket(path, &points, world))
}

pub(super) fn bucket(file: &str, points: &[Vec3], world: &LevelWorld) -> SurfaceSamples {
    let mut per_cell = vec![Vec::new(); world.cells.len()];
    for &point in points {
        let cell = world.locate_cell(point);
        if is_interior(world, cell) {
            per_cell[cell].push(point);
        }
    }
    SurfaceSamples {
        file: file.to_string(),
        count: points.len(),
        per_cell,
    }
}

/// One point per line, `x y z` as the hex bits of each f32.
pub(super) fn parse_points(text: &str) -> Result<Vec<Vec3>, String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let bad = || format!("expected three hex f32 bit patterns, got {line:?}");
            let mut bits = line
                .split_ascii_whitespace()
                .map(|word| u32::from_str_radix(word, 16).map(f32::from_bits));
            let mut next = || bits.next().and_then(Result::ok).ok_or_else(bad);
            let point = Vec3::new(next()?, next()?, next()?);
            match bits.next() {
                None => Ok(point),
                Some(_) => Err(bad()),
            }
        })
        .collect()
}
