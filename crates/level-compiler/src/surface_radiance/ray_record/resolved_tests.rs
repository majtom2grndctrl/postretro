// The resolved form against a rehit: same triangle, distance, point and side, back sides
// included; and source-scanning gates that the resolved form stores only a triangle and a
// distance per ray: no hit list, no per-sample array, and no serialisation or cache path.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::path::{Path, PathBuf};

use super::super::patches::{PatchSet, Side};
use super::super::ray_record_test_fixtures::{ray_ctx, room};
use super::record::{PatchRays, RayRecord};
use super::resolve::{TriangleResolver, reevaluate};
use super::resolved::ResolvedRay;
use crate::reach_geometry::triangle_boxes;
use crate::sh_bake::bounce_hit;

fn bits(v: glam::Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

// A later bounce reads, from the resolved form, the triangle and distance it
// would have rehit from the ray's record, and rebuilds the hit's point bit
// for bit, so the gather finds the same patches on the same side. Over every
// later-bounce ray of the lit room, whose crate top is one-sided: rays from
// the floor beneath it meet its back, which a later bounce reads as black
// (`BounceSource::Later`), and they still do.
#[test]
fn a_resolved_answer_reads_the_triangle_distance_and_side_a_rehit_finds() {
    let scene = room(1.0, &[], &[]);
    let ctx = ray_ctx(&scene);
    let patches = PatchSet::build(&scene.geometry);
    let rays = PatchRays::new();
    let resolver = TriangleResolver::new(&triangle_boxes(&scene.geometry));
    let (mut front, mut back, mut misses) = (0, 0, 0);
    for patch in patches.patches() {
        for (origin, dir) in rays.of(patch) {
            let traced = bounce_hit(&ctx, origin, dir);
            let answer = ResolvedRay::of(traced.as_ref());
            let record = RayRecord::of_hit(&scene.geometry, traced.as_ref());
            let rehit = reevaluate(&ctx, &resolver, record, origin, dir).expect("current");
            let again = ResolvedRay::of(rehit.as_ref());
            assert_eq!(answer.triangle(), again.triangle(), "triangle");
            let surface = answer.surface(origin, dir);
            let expected = rehit.as_ref().map(|hit| (hit.triangle, bits(hit.point)));
            assert_eq!(surface.map(|(t, p)| (t, bits(p))), expected, "point");
            assert_eq!(
                surface.map(|(t, p)| (t, bits(p))),
                traced.as_ref().map(|hit| (hit.triangle, bits(hit.point))),
                "a fresh trace's point"
            );
            let Some((triangle, point)) = surface else {
                misses += 1;
                continue;
            };
            let hit = rehit.expect("a hit");
            let resolved = patches.lookup_bilinear(triangle, point, dir);
            let reread = patches.lookup_bilinear(hit.triangle, hit.point, dir);
            assert_eq!(
                resolved.map(|(blend, side)| (blend.entries().to_vec(), side)),
                reread.map(|(blend, side)| (blend.entries().to_vec(), side)),
                "patches and side"
            );
            match resolved.map(|(_, side)| side) {
                Some(Side::Front) => front += 1,
                Some(Side::Back) => back += 1,
                None => {}
            }
        }
    }
    assert!(front > 0, "front-side hits");
    assert!(back > 0, "back-side hits under the crate top");
    assert!(misses > 0, "rays out of the open room miss");
}

// A miss has an infinite distance and names no triangle; a hit's distance is
// finite, and its answer is eight bytes.
#[test]
fn a_resolved_ray_is_eight_bytes_and_a_miss_names_no_triangle() {
    assert_eq!(size_of::<ResolvedRay>(), 8);
    assert_eq!(ResolvedRay::of(None), ResolvedRay::MISS);
    assert_eq!(ResolvedRay::MISS.triangle(), None);
    assert_eq!(
        ResolvedRay::MISS.surface(glam::Vec3::ZERO, glam::Vec3::Y),
        None
    );
}

// ---------------------------------------------------------------------
// Source gates (S8): the resolved form holds a triangle and a distance per
// ray and nothing else, has no way to be serialised, and neither the cache
// nor any PRL writer names it.

fn compiler_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// `source` with `//` comments removed.
fn code(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Each `struct Name { … }` in `source` with its fields, one per entry,
/// whitespace collapsed, leaving out fields under `#[cfg(test)]`.
fn structs(source: &str) -> Vec<(String, Vec<String>)> {
    let source = code(source);
    let mut out = Vec::new();
    let mut rest = source.as_str();
    while let Some(at) = rest.find("struct ") {
        let after = &rest[at + "struct ".len()..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let Some(open) = after.find('{') else { break };
        let semi = after.find(';').unwrap_or(usize::MAX);
        if semi < open {
            rest = &after[semi..];
            continue;
        }
        let close = after[open..].find('}').expect("struct closes") + open;
        let mut fields = Vec::new();
        let mut test_only = false;
        for line in after[open + 1..close].lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if line == "#[cfg(test)]" {
                test_only = true;
                continue;
            }
            if !std::mem::take(&mut test_only) {
                fields.push(
                    line.trim_end_matches(',')
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
        out.push((name, fields));
        rest = &after[close..];
    }
    out
}

// The resolved form's ray type holds exactly a triangle and a distance, and
// every other type in its module holds only those rays: no patch or sample
// index, no light. Nothing in the module can serialise one.
#[test]
fn the_resolved_form_holds_only_a_triangle_and_a_distance_per_ray() {
    let source =
        std::fs::read_to_string(compiler_src().join("surface_radiance/ray_record/resolved.rs"))
            .expect("resolved.rs");
    let structs = structs(&source);
    let fields = |name: &str| {
        structs
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no struct {name} in {structs:?}"))
            .1
            .clone()
    };
    assert_eq!(fields("ResolvedRay"), ["triangle: u32", "distance: f32"]);
    assert_eq!(fields("ItemAnswers"), ["rays: Vec<ResolvedRay>"]);
    assert_eq!(fields("ItemRays"), ["rays: Box<[ResolvedRay]>"]);
    assert_eq!(
        fields("ResolvedPatchRays"),
        ["items: Vec<OnceLock<ItemRays>>"]
    );
    assert_eq!(
        structs.len(),
        4,
        "every type of the module is checked: {structs:?}"
    );
    let code = code(&source);
    for forbidden in [
        "Serialize",
        "Deserialize",
        "serde",
        "postcard",
        "to_bytes",
        "to_le_bytes",
        "to_bits",
        "encode",
        "write",
        "Write",
        "cache",
        "Cache",
        "pub(crate) distance",
        "pub(super) distance",
        "fn distance",
    ] {
        assert!(!code.contains(forbidden), "resolved.rs names `{forbidden}`");
    }
}

/// Every `.rs` file under `dir`, with its path relative to `root` joined by
/// `/` (testing_guide.md §Source-scanning tests).
fn sources(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("source dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(root, &path, prefix, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative: Vec<String> = path
                .strip_prefix(root)
                .expect("under root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push((
                format!("{prefix}/{}", relative.join("/")),
                std::fs::read_to_string(&path).expect("readable"),
            ));
        }
    }
}

// No cache put writes the resolved form and no PRL writer reads it: the
// cache and the PRL writers never name it, it is named only where the later
// bounces build and read it (and the gate prices it), and no line that
// writes to the cache names it.
#[test]
fn no_cache_put_or_prl_writer_reads_the_resolved_form() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let compiler = crates.join("level-compiler").join("src");
    let format = crates.join("level-format").join("src");
    let mut files = Vec::new();
    sources(&compiler, &compiler, "level-compiler", &mut files);
    sources(&format, &format, "level-format", &mut files);
    let symbols = [
        "ResolvedRay",
        "ResolvedPatchRays",
        "ItemAnswers",
        "resolved_patch_bytes",
    ];
    let is_test = |name: &str| {
        name.ends_with("tests.rs") || name.ends_with("test_fixtures.rs") || name.contains("/tests/")
    };
    let holders = [
        "level-compiler/surface_radiance/ray_record/resolved.rs",
        "level-compiler/surface_radiance/ray_record.rs",
        "level-compiler/surface_radiance/ray_record/items.rs",
        "level-compiler/surface_radiance/bounce.rs",
        "level-compiler/surface_radiance/bounce/recorded.rs",
        "level-compiler/surface_radiance/working_set.rs",
    ];
    let writes_prl = |name: &str| {
        name.starts_with("level-format/")
            || name.starts_with("level-compiler/pack")
            || name == "level-compiler/pipeline/finalized_publication.rs"
    };
    // `.put` and its parenthesis in two pieces: the compiler's persistence
    // source gate, `tests/coloured_bounce_source_gates.rs`, scans this
    // file's text for cache-write calls and would parse the whole needle as
    // one.
    let cache_writes = [
        concat!(".put", "("),
        ".put_",
        "write_chunk(",
        "put_manifest(",
        "put_streamed(",
    ];
    let mut writers = 0;
    let mut named_in = Vec::new();
    for (name, source) in &files {
        let code = code(source);
        let names = symbols.iter().any(|symbol| code.contains(symbol));
        if writes_prl(name) {
            writers += 1;
            assert!(!names, "{name}, a PRL writer, names the resolved form");
        }
        assert!(
            !(names && name.starts_with("level-compiler/cache")),
            "{name}, in the cache, names the resolved form"
        );
        if names && !is_test(name) {
            named_in.push(name.as_str());
            assert!(
                holders.contains(&name.as_str()),
                "{name} names the resolved form outside the later bounces and the gate"
            );
        }
        for line in code.lines() {
            if cache_writes.iter().any(|call| line.contains(call)) {
                for held in symbols.iter().copied().chain(["resolved", "answers"]) {
                    assert!(
                        !line.contains(held),
                        "{name} writes `{held}` to the cache: {}",
                        line.trim()
                    );
                }
            }
        }
    }
    assert!(writers > 10, "the PRL writers were found: {writers}");
    assert!(
        named_in.len() == holders.len(),
        "every holder still names the resolved form: {named_in:?}"
    );
}
