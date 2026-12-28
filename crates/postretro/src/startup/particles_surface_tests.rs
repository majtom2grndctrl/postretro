// The particle effects example of docs/particles.md run as mod manifests through
// the production script runtime: the `content/dev/scripts/particles-example.
// {ts,luau}` twins must declare the same effects, surface, bodies and weapon,
// and every effect they name must throw every layer it has.
// See: context/lib/scripting.md §2 · context/lib/entity_model.md §8

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use postretro_foundation::{ENGINE_DUST, ENGINE_SPARKS, ParticleEffect, ParticleLayer};
use postretro_scripting_core::runtime::ModManifestResult;
use postretro_sim::particle_pool::{EffectRun, EffectSource, EffectThrow, ParticlePool, RunStep};

use super::fluids_swim_surface_tests::{dev_content, run_manifest};

const FRAME: f32 = 1.0 / 60.0;

fn example_ts() -> String {
    std::fs::read_to_string(dev_content().join("scripts/particles-example.ts"))
        .expect("particles-example.ts reads")
}

fn ts_twin() -> ModManifestResult {
    let bundle = postretro_script_compiler::bundle_entry(
        &dev_content().join("scripts/particles-example.ts"),
    )
    .expect("particles-example.ts bundles");
    run_manifest("start-script.js", &bundle).expect("TS twin initializes")
}

fn luau_twin() -> ModManifestResult {
    let source = std::fs::read_to_string(dev_content().join("scripts/particles-example.luau"))
        .expect("particles-example.luau reads");
    run_manifest("start-script.luau", &source).expect("Luau twin initializes")
}

fn source() -> EffectSource {
    EffectSource {
        point: Vec3::new(1.0, 2.0, 3.0),
        normal: Vec3::Y,
        struck: false,
        shot: Some(Vec3::new(1.0, -1.0, 0.0).normalize()),
        axes: Quat::IDENTITY,
        velocity: Vec3::ZERO,
    }
}

/// Only an emitter or a trail can run a rate that never ends.
fn is_endless(layer: &ParticleLayer) -> bool {
    layer.rate > 0.0 && layer.duration_ms.is_none()
}

/// The layers of `effect` that put a particle in the air within a second, each
/// numbered as its own collection. An effect with an endless layer runs as an
/// emitter's, and any other is thrown at a point as a hit's.
fn layers_seen(effect: &ParticleEffect) -> BTreeSet<usize> {
    let mut pool = ParticlePool::new();
    let mut asked = 0..;
    let number = |_: &str| asked.next();
    let mut run = None;
    if effect.layers.iter().any(is_endless) {
        run = Some(EffectRun::new(effect, 1, number));
    } else {
        let EffectSource {
            point,
            normal,
            struck,
            shot,
            velocity,
            ..
        } = source();
        let throw = EffectThrow {
            effect,
            point,
            normal,
            struck,
            shot,
            velocity,
            tick: 1,
            order: 0,
            age: 0.0,
        };
        pool.throw(&throw, number);
    }
    let mut seen = BTreeSet::new();
    for _ in 0..60 {
        if let Some(run) = &mut run {
            let step = RunStep {
                from: source(),
                to: source(),
                delta: FRAME,
                rate_scale: 1.0,
            };
            run.advance(&mut pool, &step);
        }
        pool.step(FRAME, |_| (-9.81, Vec3::ZERO));
        seen.extend(pool.iter().map(|view| view.collection));
    }
    seen
}

#[test]
fn both_particle_examples_declare_the_same_effects_surface_and_answers() {
    let (ts, luau) = (ts_twin(), luau_twin());
    assert_eq!(ts.particles, luau.particles);
    assert_eq!(ts.surfaces, luau.surfaces);
    assert_eq!(ts.impact_defaults, luau.impact_defaults);
    assert_eq!(ts.render, luau.render);
    assert_eq!(ts.entities, luau.entities);
    assert_eq!(ts.defense.damage_types, luau.defense.damage_types);
    assert_eq!(ts.events, luau.events);
}

#[test]
fn every_effect_the_particle_example_names_throws_every_layer_it_has() {
    for (twin, manifest) in [("TypeScript", ts_twin()), ("Luau", luau_twin())] {
        for name in [
            "robotHit",
            "ventSmoke",
            "rocketSmoke",
            "rocketBlast",
            "alienBlood",
            ENGINE_SPARKS,
            ENGINE_DUST,
        ] {
            let effect = manifest
                .particles
                .get(name)
                .unwrap_or_else(|| panic!("{twin}: `{name}` is registered"));
            let every: BTreeSet<usize> = (0..effect.layers.len()).collect();
            assert_eq!(layers_seen(effect), every, "{twin}: `{name}`");
        }
    }
}

/// The page shows the file this module runs, so neither moves alone.
#[test]
fn the_particle_docs_show_the_tested_example() {
    let docs = dev_content().join("../../docs/particles.md");
    let docs = std::fs::read_to_string(docs).expect("docs/particles.md reads");
    let example = example_ts();
    let from = example.find("import {").expect("the example imports");
    let shown = format!("```ts\n{}```", &example[from..]).replace('\r', "");
    assert!(
        docs.replace('\r', "").contains(&shown),
        "docs/particles.md must hold particles-example.ts from its first import on"
    );
}
