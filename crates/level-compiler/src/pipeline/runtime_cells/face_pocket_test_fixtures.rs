// Harness for the faces-per-pocket rows: a face's identity across two
// builds, the re-cut count between them, the occluder tier's splits, and an
// in-process warm build through the stage cache against a `--no-cache` one.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use glam::DVec3;

use super::OccluderPartition;
use super::test_fixtures::MapText;
use crate::map_data::{BrushVolume, Face};
use crate::partition::{Aabb, BspChild, PartitionResult};

/// A face as two builds compare it: its source side and its corners' bits,
/// rotated to start at the least corner, so equal polygons compare equal
/// whatever pocket lists them and wherever they arrive in the face list.
pub(super) type FaceShape = (u128, Vec<[u64; 3]>);

fn face_shape(face: &Face) -> FaceShape {
    let corners: Vec<[u64; 3]> = face
        .vertices
        .iter()
        .map(|v| [v.x, v.y, v.z].map(|c| (c + 0.0).to_bits()))
        .collect();
    let start = (0..corners.len())
        .min_by_key(|&i| corners[i])
        .unwrap_or_default();
    let mut rotated = corners[start..].to_vec();
    rotated.extend_from_slice(&corners[..start]);
    (face.source_side.0, rotated)
}

/// Each brush's faces, by brush index.
pub(super) fn faces_by_brush(result: &PartitionResult) -> BTreeMap<usize, BTreeSet<FaceShape>> {
    let mut by_brush: BTreeMap<usize, BTreeSet<FaceShape>> = BTreeMap::new();
    for face in &result.faces {
        by_brush
            .entry(face.brush_index)
            .or_default()
            .insert(face_shape(face));
    }
    by_brush
}

/// Faces of the brushes `counted` accepts that one build holds and the other
/// does not: a face of a (brush, side, pocket) whose polygon differs between
/// the builds counts on each side it appears. Brush indices must name the
/// same brushes in both builds.
pub(super) fn recut_faces(
    before: &PartitionResult,
    after: &PartitionResult,
    counted: impl Fn(usize) -> bool,
) -> usize {
    let (before, after) = (faces_by_brush(before), faces_by_brush(after));
    let brushes: BTreeSet<usize> = before.keys().chain(after.keys()).copied().collect();
    let empty = BTreeSet::new();
    brushes
        .into_iter()
        .filter(|&brush| counted(brush))
        .map(|brush| {
            let (a, b) = (
                before.get(&brush).unwrap_or(&empty),
                after.get(&brush).unwrap_or(&empty),
            );
            a.symmetric_difference(b).count()
        })
        .sum()
}

/// Brushes whose bounds meet any of `edited`'s, before or after the edit,
/// within the BSP's tolerance: every brush an edit can touch or bury.
pub(super) fn touched_by(
    before: &[BrushVolume],
    after: &[BrushVolume],
    edited: &[usize],
) -> BTreeSet<usize> {
    let grown = |b: &Aabb| Aabb {
        min: b.min - DVec3::splat(2e-3),
        max: b.max + DVec3::splat(2e-3),
    };
    let mut touched: BTreeSet<usize> = edited.iter().copied().collect();
    for brushes in [before, after] {
        for &edit in edited {
            let reach = grown(&brushes[edit].aabb);
            for (index, brush) in brushes.iter().enumerate() {
                if brush.aabb.intersects(&reach) {
                    touched.insert(index);
                }
            }
        }
    }
    touched
}

/// The occluder tier's splits as a preorder list of planes, by bits: two
/// builds whose tiers split alike list the same planes in the same order,
/// whatever splits beneath the tier renumber.
pub(super) fn tier_splits(partition: &OccluderPartition) -> Vec<[u64; 4]> {
    let tree = &partition.result.tree;
    let mut splits = Vec::new();
    let mut stack = vec![BspChild::Node(0)];
    if tree.nodes.is_empty() {
        return splits;
    }
    while let Some(child) = stack.pop() {
        let BspChild::Node(idx) = child else {
            continue;
        };
        if !partition.tier.node_is_tier[idx] {
            continue;
        }
        let node = &tree.nodes[idx];
        let n = node.plane_normal;
        splits.push([n.x, n.y, n.z, node.plane_distance].map(|c| (c + 0.0).to_bits()));
        stack.push(node.back.clone());
        stack.push(node.front.clone());
    }
    splits
}

/// Compile `map` in process as `prl-build` does with `extra`, from
/// `<dir>/maps/fixture.map` to `<dir>/<name>.prl`, and return the PRL bytes.
/// `cache` names a cache directory for a keyed build; `None` builds with
/// `--no-cache`.
pub(super) fn compile_bytes(
    map: &MapText,
    dir: &Path,
    name: &str,
    cache: Option<&Path>,
    extra: &[&str],
) -> Vec<u8> {
    let maps = dir.join("maps");
    std::fs::create_dir_all(&maps).expect("maps directory");
    let input = maps.join("fixture.map");
    std::fs::write(&input, map.text()).expect("write fixture map");
    let prl = dir.join(format!("{name}.prl"));
    let mut args = vec![
        input.to_str().expect("UTF-8 path").to_owned(),
        "--sh-probe-spacing".to_owned(),
        "4".to_owned(),
        "--lightmap-density".to_owned(),
        "0.25".to_owned(),
        "-o".to_owned(),
        prl.to_str().expect("UTF-8 path").to_owned(),
    ];
    match cache {
        Some(cache) => {
            args.push("--cache-dir".to_owned());
            args.push(cache.to_str().expect("UTF-8 path").to_owned());
        }
        None => args.push("--no-cache".to_owned()),
    }
    args.extend(extra.iter().map(|arg| (*arg).to_owned()));
    let args = crate::parse_args_from(args.into_iter()).expect("fixture arguments parse");
    let started = Instant::now();
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(started, crate::logger::LogSink::default()),
    );
    crate::pipeline::run(
        &args,
        None,
        started,
        reporter,
        Arc::new(crate::governor::Governor::new(1, false)),
    )
    .expect("fixture compiles");
    std::fs::read(&prl).expect("read compiled PRL")
}

/// Build each of `steps` warm through one stage cache, in order, and each
/// cold with `--no-cache`, and assert every warm PRL equals its cold one
/// byte for byte.
pub(super) fn assert_warm_chain_equals_cold(case: &str, steps: &[(&str, MapText)]) {
    let dir = tempfile::tempdir().expect("build directory");
    let cache = dir.path().join("cache");
    for (step, map) in steps {
        let warm = compile_bytes(map, dir.path(), "warm", Some(&cache), &[]);
        let cold = compile_bytes(map, dir.path(), "cold", None, &[]);
        assert!(
            warm == cold,
            "{case}, {step}: the warm build equals the --no-cache build"
        );
    }
}
