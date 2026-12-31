//! What a level script's VM costs the frame thread: whole, a unit at a time, and
//! the run in one that stands ready. Release, `--ignored --nocapture`.

use std::path::Path;
use std::time::{Duration, Instant};

use postretro_entities::ScriptCtx;
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{LevelScriptVm, ScriptRuntime, ScriptRuntimeConfig};

const ROUNDS: usize = 100;

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// The middle and the longest.
fn summary(times: &mut [f64]) -> String {
    times.sort_by(f64::total_cmp);
    let (middle, longest) = (times[times.len() / 2], times[times.len() - 1]);
    format!("median {middle:.3} ms, longest {longest:.3} ms")
}

#[test]
#[ignore = "a measurement"]
fn level_vm_costs() {
    let empty = [
        ("a.js", "function setupLevel() { return {}; }"),
        ("a.luau", "function setupLevel() return {} end"),
    ];
    let root = Path::new("");
    for (name, source) in empty {
        let runtime = ScriptRuntime::new(
            &PrimitiveRegistry::new(),
            &ScriptRuntimeConfig::default(),
            &ScriptCtx::new(),
        )
        .unwrap();
        let section = DataScriptSection {
            compiled_bytes: source.as_bytes().to_vec(),
            source_path: name.to_owned(),
        };
        let mut wholes = Vec::new();
        let mut runs = Vec::new();
        let mut units: Vec<Vec<f64>> = Vec::new();
        for round in 0..=ROUNDS {
            let start = Instant::now();
            runtime.run_data_script(&section, root);
            let whole = ms(start.elapsed());
            if round == 0 {
                println!("{name}: the first whole build of the process {whole:.3} ms");
                continue;
            }
            wholes.push(whole);

            let mut vm = LevelScriptVm::for_script(&section, root);
            let mut at = 0;
            while !vm.is_built() {
                let start = Instant::now();
                runtime.build_level_vm_unit(&mut vm);
                let took = ms(start.elapsed());
                units.resize_with(units.len().max(at + 1), Vec::new);
                units[at].push(took);
                at += 1;
            }
            let start = Instant::now();
            runtime.run_data_script_in(Some(vm), &section, root);
            runs.push(ms(start.elapsed()));
        }
        println!("{name}: built and run whole, {}", summary(&mut wholes));
        println!("{name}: run in a VM that stands, {}", summary(&mut runs));
        for (at, unit) in units.iter_mut().enumerate() {
            println!("{name}: unit {at}, {}", summary(unit));
        }
    }
}
