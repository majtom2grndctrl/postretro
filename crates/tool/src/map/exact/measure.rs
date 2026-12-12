//! How many brushes in `content/dev/maps` the exact reading refuses that the
//! `f64` reading accepts as closed convex solids, and how long the exact
//! reading takes. Reported, not gated: it decides whether "reshape takes
//! sound brushes only" holds on real maps.
//!
//! ```text
//! cargo test -p postretro-cli --release --bin postretro -- \
//!     map::exact::measure --ignored --nocapture
//! ```
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use super::Solid;
use crate::map::document::Document;
use crate::map::geometry;

#[derive(Default)]
struct Tally {
    brushes: usize,
    both: usize,
    /// The `f64` reading accepts, the exact one refuses.
    exact_refuses: usize,
    /// The exact reading accepts, the `f64` one refuses.
    f64_refuses: usize,
    neither: usize,
    exact_time: Duration,
}

#[test]
#[ignore = "measurement over content/dev/maps; run by hand"]
fn exact_reading_against_f64_over_dev_maps() {
    let folder =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
            .join("../../content/dev/maps");
    let mut paths: Vec<_> = std::fs::read_dir(&folder)
        .expect("content/dev/maps reads")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "map"))
        .collect();
    paths.sort();
    let mut total = Tally::default();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples: Vec<String> = Vec::new();
    let mut slowest = (Duration::ZERO, String::new());
    for path in &paths {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let text = std::fs::read_to_string(path).expect("the map reads");
        let Ok(document) = Document::parse(text) else {
            println!("{name}: not a map this tool edits; skipped");
            continue;
        };
        let mut tally = Tally::default();
        for (entity, held) in document.entities.iter().enumerate() {
            for (number, brush) in held.brushes.iter().enumerate() {
                tally.brushes += 1;
                let planes: Option<Vec<geometry::Plane>> = brush
                    .faces
                    .iter()
                    .map(|face| geometry::Plane::from_points(&face.points))
                    .collect();
                let f64_sound =
                    planes.is_some_and(|planes| geometry::Solid::from_planes(planes).is_some());
                let started = Instant::now();
                let exact = Solid::of_brush(brush);
                let spent = started.elapsed();
                tally.exact_time += spent;
                if spent > slowest.0 {
                    slowest = (
                        spent,
                        format!(
                            "{name} entity {entity} brush {number} ({} faces)",
                            brush.faces.len()
                        ),
                    );
                }
                match (f64_sound, &exact) {
                    (true, Ok(_)) => tally.both += 1,
                    (true, Err(why)) => {
                        tally.exact_refuses += 1;
                        let kind = format!("{why:?}");
                        let kind = kind
                            .split([' ', '{'])
                            .next()
                            .unwrap_or_default()
                            .to_string();
                        *reasons.entry(kind).or_default() += 1;
                        if examples.len() < 12 {
                            examples.push(format!("{name} entity {entity} brush {number}: {why}"));
                        }
                    }
                    (false, Ok(_)) => tally.f64_refuses += 1,
                    (false, Err(_)) => tally.neither += 1,
                }
            }
        }
        println!(
            "{name}: {} brushes, {} both sound, {} exact refuses, {} f64 refuses, {} neither, exact {:.1?}",
            tally.brushes,
            tally.both,
            tally.exact_refuses,
            tally.f64_refuses,
            tally.neither,
            tally.exact_time
        );
        total.brushes += tally.brushes;
        total.both += tally.both;
        total.exact_refuses += tally.exact_refuses;
        total.f64_refuses += tally.f64_refuses;
        total.neither += tally.neither;
        total.exact_time += tally.exact_time;
    }
    println!(
        "TOTAL over {} maps: {} brushes, {} both sound, {} exact refuses, {} f64 refuses, {} neither, exact {:.2?}",
        paths.len(),
        total.brushes,
        total.both,
        total.exact_refuses,
        total.f64_refuses,
        total.neither,
        total.exact_time
    );
    println!("exact-refuses reasons: {reasons:?}");
    for example in &examples {
        println!("  {example}");
    }
    println!("slowest brush: {:.2?} {}", slowest.0, slowest.1);
}
