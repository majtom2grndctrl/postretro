// `prl-build --leaks`: parse, class the brush textures, partition and flood,
// then print the leak records as one JSON object on stdout for `postretro map
// leaks`. No bake, no output, no cache, no telemetry, no stdin.
// See: context/lib/build_pipeline.md §Read surface

use std::io::Write;

use glam::DVec3;
use serde_json::{Value, json};

use crate::args::Args;
use crate::format::quake_map::{engine_to_map_units, map_units_to_engine};
use crate::leaks::{self, LeakCheck, SeedOutcome};
use crate::map_data::{LeakSeed, MapData};
use crate::map_format::MapFormat;
use crate::materials_toml::MaterialsToml;
use crate::pipeline::runtime_cells;
use crate::surface_classes::SurfaceClasses;
use crate::texture_mips::TextureIndex;
use crate::{content_root_for_map, logger, parse, partition, resolve_texture_root};

/// Run the leak-only mode. A map the compiler rejects returns its error;
/// otherwise the report goes to stdout whatever it found, and the log's
/// warnings to stderr.
pub(crate) fn run(args: &Args) -> anyhow::Result<()> {
    // Records own stdout; the build's warning summary would corrupt them.
    let log_sink = logger::install(args.verbose, false)?;
    let result = report(args);
    for warning in log_sink.warnings() {
        eprintln!("{warning}");
    }
    let report = result?;
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{report}")?;
    stdout.flush()?;
    Ok(())
}

fn report(args: &Args) -> anyhow::Result<Value> {
    if !args.format.is_supported() {
        anyhow::bail!("map format '{:?}' is not yet supported", args.format);
    }
    let map_data = parse::parse_map_file(&args.input, args.format)?;
    let pitch_m = partition::resolve_cell_pitch(map_data.cell_grid_pitch_m)?;
    // The build's own class pass, so a brush that seals nothing there seals
    // nothing here. No cache: this mode writes nothing.
    let surface_classes = SurfaceClasses::of_map(
        &map_data,
        &TextureIndex::of_root(&resolve_texture_root(&args.input)),
        &MaterialsToml::load(&content_root_for_map(&args.input)),
        None,
    );
    let partition = runtime_cells::partition_with_occluders(
        &map_data.brush_volumes,
        &surface_classes.see_through_brushes(&map_data.brush_volumes),
        &map_data.kinematic_movers,
        pitch_m,
    )?;
    let from: Vec<DVec3> = args
        .leak_from
        .iter()
        .map(|&point| map_units_to_engine(point, args.format))
        .collect();
    let check = leaks::check(
        &partition.result.tree,
        &partition.void_reach,
        &map_data.brush_volumes,
        map_data
            .leak_seeds
            .iter()
            .map(|seed| seed.point)
            .chain(from.iter().copied()),
    );
    Ok(records(&check, &map_data, &args.leak_from, args.format))
}

/// The report: the probe's outcome, then one record per seed, entity seeds
/// in file order, then `--leak-from` points in argument order; every point
/// in map units.
fn records(check: &LeakCheck, map_data: &MapData, from: &[DVec3], format: MapFormat) -> Value {
    let units = |point: DVec3| -> Value {
        let at = engine_to_map_units(point, format);
        json!([at.x, at.y, at.z])
    };
    let mut seeds = Vec::new();
    for (index, outcome) in check.outcomes.iter().enumerate() {
        let mut record = match map_data.leak_seeds.get(index) {
            Some(LeakSeed {
                entity,
                classname,
                authored,
                ..
            }) => json!({"entity": entity, "classname": classname, "origin": units(*authored)}),
            None => {
                let argument = index - map_data.leak_seeds.len();
                json!({"from": argument, "origin": from[argument].to_array()})
            }
        };
        let (name, path) = match outcome {
            SeedOutcome::Sealed => ("sealed", Vec::new()),
            SeedOutcome::Leaks { path } => ("leaks", path.iter().map(|&p| units(p)).collect()),
            SeedOutcome::Outside => ("outside", Vec::new()),
            SeedOutcome::Solid => ("solid", Vec::new()),
        };
        record["outcome"] = json!(name);
        record["path"] = Value::Array(path);
        seeds.push(record);
    }
    json!({
        "probe": if check.probe_in_solid { "solid" } else { "empty" },
        "seeds": seeds,
    })
}

#[cfg(test)]
mod tests;
