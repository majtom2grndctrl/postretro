// The per-cell fit's keep decisions over hand-built cells, id 51 and probes: per-class drops, tie order, refusals, mixed probes, the reflection distance and pins.
// See: context/lib/resource_management.md §5.3

use glam::Vec3;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;

use super::super::face_bounds::FaceBounds;
use super::super::relation::bake_relation;
use super::super::test_fixtures::{CELL_EDGE, fluid, open_strip, placed, residency};
use super::*;

/// World faces per strip cell: cell `c` holds faces `3c..3c + 3`.
const WORLD_FACES: u32 = 3;
/// Fluid faces per strip cell: cell `c` holds faces `2c` and `2c + 1`.
const FLUID_FACES: u32 = 2;

/// A probe for the fit: what it binds, whether authored, its area.
struct Probe {
    fluid: Vec<u32>,
    world: Vec<u32>,
    authored: bool,
    area: f64,
}

fn water(face: u32, area: f64) -> Probe {
    Probe {
        fluid: vec![face],
        world: Vec::new(),
        authored: false,
        area,
    }
}

fn world(face: u32, area: f64) -> Probe {
    Probe {
        fluid: Vec::new(),
        world: vec![face],
        authored: false,
        area,
    }
}

fn authored(mut probe: Probe) -> Probe {
    probe.authored = true;
    probe
}

fn mixed(fluid: u32, world: u32, area: f64) -> Probe {
    Probe {
        fluid: vec![fluid],
        world: vec![world],
        authored: true,
        area,
    }
}

/// The authored box every authored probe here comes from.
fn box_7() -> MapReflectionVolume {
    MapReflectionVolume {
        source_entity: 7,
        source_label: "entity 7 'reflection_volume'".to_owned(),
        min: [0.0; 3],
        max: [1.0; 3],
        capture_offset: None,
    }
}

/// A world face's bounds: its cell's floor.
fn world_face_bounds(face: u32) -> FaceBounds {
    let x = (face / WORLD_FACES) as f32 * CELL_EDGE;
    FaceBounds {
        min: Vec3::new(x, 0.0, 0.0),
        max: Vec3::new(x + CELL_EDGE, 0.0, CELL_EDGE),
    }
}

/// The fit over `cells` strip cells.
struct Fit {
    cells: CellsSection,
    id51: CellResidencySetSection,
    pinned: Vec<u32>,
    distance: f32,
    ceilings: ClassCeilings,
}

impl Fit {
    fn new(camera_entries: &[&[(u32, u32)]], ceilings: ClassCeilings) -> Self {
        Self {
            cells: open_strip(camera_entries.len(), WORLD_FACES),
            id51: residency(camera_entries),
            pinned: Vec::new(),
            distance: 24.0,
            ceilings,
        }
    }

    /// The kept flags, or the refusal, and the warnings logged.
    fn keep(&self, probes: &[Probe]) -> (anyhow::Result<Vec<bool>>, Vec<String>) {
        let spans: Vec<(f32, f32)> = (0..self.cells.cells.len() as u32 * FLUID_FACES)
            .map(|face| {
                let x = (face / FLUID_FACES) as f32 * CELL_EDGE + (face % FLUID_FACES) as f32 * 2.0;
                (x + 0.5, x + 1.5)
            })
            .collect();
        let volumes = fluid(&spans);
        let placed: Vec<PlacedProbe> = probes
            .iter()
            .map(|probe| {
                let mut out = placed(&probe.fluid, &probe.world);
                out.authored = probe.authored;
                out.source_entity = if probe.authored { 7 } else { 10 };
                out.bound_area = probe.area;
                out
            })
            .collect();
        let fits: Vec<FitProbe> = probes
            .iter()
            .map(|probe| FitProbe {
                binds_water: !probe.fluid.is_empty(),
                world_faces: probe.world.iter().map(|&f| world_face_bounds(f)).collect(),
            })
            .collect();
        let relation = bake_relation(&placed, &self.cells, &volumes).unwrap();
        let log = PlacementLog::default();
        let keep = fit_keep(
            &placed,
            &fits,
            &relation,
            FitGraph {
                residency: &self.id51,
                cells: &self.cells,
                pinned: &self.pinned,
            },
            FitReach {
                lead: FitReach::EVERY_LEAD,
                reflection_distance: Some(self.distance),
            },
            self.ceilings,
            &[box_7()],
            &log,
        );
        let warnings = log
            .into_warnings()
            .into_iter()
            .map(|warning| warning.message)
            .collect();
        (keep, warnings)
    }
}

fn ceilings(water: usize, world: usize) -> ClassCeilings {
    ClassCeilings { water, world }
}

fn refusal(result: anyhow::Result<Vec<bool>>) -> String {
    format!("{:#}", result.expect_err("the fit refuses"))
}

// AC 1: camera cell 0 reaches both cells and holds three world-only probes
// over a ceiling of two: the smallest drops, and one warning names the
// count, the ceiling and the worst cell.
#[test]
fn a_cell_over_its_world_ceiling_drops_its_smallest_world_probe_and_warns_once() {
    let fit = Fit::new(&[&[(0, 0), (1, 4)], &[(1, 0)]], ceilings(4, 2));
    let (keep, warnings) = fit.keep(&[world(0, 3.0), world(3, 1.0), world(1, 2.0)]);
    assert_eq!(keep.unwrap(), vec![true, false, true]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = &warnings[0];
    for part in [
        "1 glossy world probe(s) dropped",
        "fits the 2-probe world-face ceiling",
        "worst camera cell 0 held 3",
        "derived probe (",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
}

// AC 1: two derived water probes of equal area over a water ceiling of one:
// the earlier keeps its slot, as the level cap's tie rule keeps it.
#[test]
fn tied_derived_water_probes_keep_the_earlier() {
    let fit = Fit::new(&[&[(0, 0)]], ceilings(1, 4));
    let (keep, warnings) = fit.keep(&[water(0, 1.0), water(1, 1.0)]);
    assert_eq!(keep.unwrap(), vec![true, false]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    for part in [
        "1 derived water probe(s) dropped",
        "fits the 1-probe water ceiling",
        "worst camera cell 0 held 2",
        "fluid entity 10's probe",
    ] {
        assert!(warnings[0].contains(part), "{part}: {}", warnings[0]);
    }
}

// AC 2: six probes, past both ceilings of one, but each camera cell reaches
// only its own cell's water probe and world probe: every probe keeps.
#[test]
fn more_probes_than_the_ceilings_keep_when_every_cell_fits() {
    let fit = Fit::new(&[&[(0, 0)], &[(1, 0)], &[(2, 0)]], ceilings(1, 1));
    let probes: Vec<Probe> = (0..3)
        .flat_map(|c| [water(c * FLUID_FACES, 1.0), world(c * WORLD_FACES, 1.0)])
        .collect();
    let (keep, warnings) = fit.keep(&probes);
    assert_eq!(keep.unwrap(), vec![true; 6]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

// AC 2: authored water probes past one camera cell's water ceiling refuse
// the build, naming the cell, the ceiling and the box.
#[test]
fn authored_water_past_a_cells_ceiling_refuses_naming_the_cell_and_ceiling() {
    let fit = Fit::new(&[&[(0, 0)], &[(1, 0)]], ceilings(1, 4));
    let (keep, _) = fit.keep(&[
        water(0, 9.0),
        authored(water(2, 1.0)),
        authored(water(3, 1.0)),
    ]);
    let refused = refusal(keep);
    for part in [
        "camera cell 1's water fit set holds 2 reflection volume probe(s) binding water",
        "past the 1-probe water ceiling",
        "entity 7 'reflection_volume'",
    ] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
}

// A refusal held by pinned probes says so: they count from every camera
// cell, so the pin, not the camera cell's id-51 list, holds them there.
#[test]
fn a_refusal_held_by_pinned_probes_names_the_pin() {
    let mut fit = Fit::new(&[&[(0, 0)], &[(1, 0)]], ceilings(1, 4));
    fit.pinned = vec![1];
    let (keep, _) = fit.keep(&[authored(water(0, 1.0)), authored(water(2, 1.0))]);
    let refused = refusal(keep);
    for part in [
        "camera cell 0's water fit set holds 2 reflection volume probe(s) binding water (1 of \
         them bound in cells a stream_resident_volume pins, so counted from every camera cell)",
        "past the 1-probe water ceiling",
    ] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    // Without a pin nothing names one.
    let fit = Fit::new(&[&[(0, 0), (1, 0)], &[(1, 0)]], ceilings(1, 4));
    let (keep, _) = fit.keep(&[authored(water(0, 1.0)), authored(water(2, 1.0))]);
    let refused = refusal(keep);
    assert!(
        refused.contains("camera cell 0's water fit set holds 2"),
        "{refused}"
    );
    assert!(!refused.contains("stream_resident_volume"), "{refused}");
}

// AC 3: a world-only probe never takes a water slot: one water probe fills
// a water ceiling of one beside three world-only probes, and nothing drops.
#[test]
fn a_world_only_probe_takes_no_water_slot() {
    let fit = Fit::new(&[&[(0, 0)]], ceilings(1, 3));
    let (keep, warnings) = fit.keep(&[water(0, 1.0), world(0, 1.0), world(1, 1.0), world(2, 1.0)]);
    assert_eq!(keep.unwrap(), vec![true; 4]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

// AC 3: a mixed probe counts in both classes and never drops: over a water
// ceiling of one the derived water probe drops; over a world ceiling of one
// the world-only probe drops, though the mixed probe's area is smaller.
#[test]
fn a_mixed_probe_counts_in_both_classes_and_only_others_drop() {
    let fit = Fit::new(&[&[(0, 0)]], ceilings(1, 1));
    let (keep, warnings) = fit.keep(&[mixed(0, 0, 0.1), water(1, 10.0), world(1, 10.0)]);
    assert_eq!(keep.unwrap(), vec![true, false, false]);
    assert_eq!(warnings.len(), 2, "one warning per class: {warnings:?}");
}

// AC 3: mixed probes alone past either ceiling refuse, naming that class's
// ceiling (a test-set ceiling).
#[test]
fn mixed_probes_alone_past_a_ceiling_refuse() {
    let probes = [mixed(0, 0, 1.0), mixed(1, 1, 1.0)];
    let world_over = Fit::new(&[&[(0, 0)]], ceilings(2, 1)).keep(&probes).0;
    let refused = refusal(world_over);
    for part in [
        "camera cell 0's world-face fit set holds 2 reflection volume probe(s) binding water and \
         glossy faces",
        "past the 1-probe world-face ceiling",
        "entity 7 'reflection_volume'",
    ] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    let water_over = Fit::new(&[&[(0, 0)]], ceilings(1, 2)).keep(&probes).0;
    assert!(
        refusal(water_over).contains("past the 1-probe water ceiling"),
        "mixed probes count as authored water"
    );
}

// AC 3: a world-face fit set counts only probes with a bound face within the
// reflection distance of the camera cell's bounds. Cell 2's floor lies 4 m
// past cell 0's bounds: out at 2 m, in at 5 m.
#[test]
fn the_world_fit_counts_only_probes_within_the_reflection_distance() {
    let mut fit = Fit::new(
        &[&[(0, 0), (1, 4), (2, 8)], &[(1, 0)], &[(2, 0)]],
        ceilings(4, 1),
    );
    let probes = [world(WORLD_FACES, 1.0), world(2 * WORLD_FACES, 1.0)];
    fit.distance = 2.0;
    let (keep, warnings) = fit.keep(&probes);
    assert_eq!(keep.unwrap(), vec![true, true]);
    assert!(warnings.is_empty(), "{warnings:?}");
    fit.distance = 5.0;
    assert_eq!(fit.keep(&probes).0.unwrap(), vec![true, false]);
}

// AC 8: a pinned cell's water probes count in every camera cell's water
// set; its world probes only within the reflection distance of that
// camera cell's bounds.
#[test]
fn pinned_cells_count_in_every_fit_and_pinned_world_probes_only_within_the_distance() {
    let mut fit = Fit::new(&[&[(0, 0)], &[(1, 0)], &[(2, 0)]], ceilings(1, 1));
    fit.pinned = vec![2];
    fit.distance = 2.0;
    // Camera 0 reaches cell 0 alone, plus pinned cell 2, 4 m away.
    let probes = [
        water(0, 2.0),
        water(2 * FLUID_FACES, 1.0),
        world(0, 1.0),
        world(2 * WORLD_FACES, 0.5),
    ];
    let (keep, _) = fit.keep(&probes);
    assert_eq!(
        keep.unwrap(),
        vec![true, false, true, true],
        "the pinned water probe drops; the pinned world probe past 2 m counts nowhere"
    );
    fit.distance = 5.0;
    assert_eq!(
        fit.keep(&probes).0.unwrap(),
        vec![true, false, true, false],
        "within 5 m the pinned world probe counts, and is the smaller"
    );
}
