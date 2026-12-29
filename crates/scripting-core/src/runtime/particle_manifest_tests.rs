// Tests: `particles`, `surfaces`, `impact` and `render.particles` through mod
// init in both runtimes.
// See: context/lib/scripting.md §2 · context/lib/entity_model.md §8

use std::path::Path;

use postretro_foundation::data_descriptors::{
    DrawRange, ENGINE_NAME_PREFIX, ImpactBlock, ParticleBlend, ParticleCollide, ParticleDirection,
    ParticleEffectRegistry, ParticleFrames, ParticleLayer, SpawnArea, WeaponImpactBlock,
    WeaponImpactThrow, engine_particles,
};
use postretro_test_log_capture::LogCapture;

use super::{run_mod_init_luau, run_mod_init_quickjs};
use crate::primitives_registry::PrimitiveRegistry;
use crate::quickjs::{QuickJsConfig, QuickJsSubsystem};
use crate::runtime::{ModGhostTransparency, ModManifestResult};

/// Both runtimes' manifests from one set of fields in JS object syntax. The
/// Luau spelling swaps `: ` for ` = ` and `[...]` for `{...}`.
fn manifests(fields: &str) -> [(&'static str, ModManifestResult); 2] {
    let fields = format!("name: \"Hits\", id: \"hits\", version: \"1\", {fields}");
    let luau_fields = fields
        .replace(": ", " = ")
        .replace('[', "{")
        .replace(']', "}");
    let quickjs = QuickJsSubsystem::new(&PrimitiveRegistry::new(), &QuickJsConfig::default())
        .expect("QuickJS subsystem should initialize");
    let js = run_mod_init_quickjs(
        &quickjs,
        &format!("globalThis.__postretroModManifest = {{ {fields} }};"),
        "hits.js",
    )
    .expect("the JS manifest loads");
    let luau = run_mod_init_luau(
        &[],
        &format!("return {{ {luau_fields} }}"),
        "hits.luau",
        Path::new("."),
    )
    .expect("the Luau manifest loads");
    [("JS", js), ("Luau", luau)]
}

fn warnings(capture: &LogCapture, needle: &str) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == log::Level::Warn && record.message.contains(needle))
        .map(|record| record.message)
        .collect()
}

/// The names the mod itself registered.
fn declared(particles: &ParticleEffectRegistry) -> Vec<&str> {
    particles
        .iter()
        .map(|effect| effect.name.as_str())
        .filter(|name| !name.starts_with(ENGINE_NAME_PREFIX))
        .collect()
}

const EXAMPLE: &str = r#"
damageTypes: [{ kind: "damageType", name: "plasma", matrix: { health: 1.5 } }],
particles: [
  { kind: "particles", name: "robotHit", layers: [
    {
      blend: "cutout", sprite: "bolt_scrap",
      burst: [4, 7], lifetimeMs: [900, 1600],
      speed: [3, 7], direction: "reflect", spreadDegrees: 35,
      gravityScale: 1, drag: 0.2,
      collide: { bounce: 0.4 },
      rotationDegrees: [0, 360], spinDegreesPerSecond: [-540, 540], frames: "random",
    },
    {
      blend: "additive", sprite: "spark",
      burst: 12, lifetimeMs: [120, 260],
      speed: [6, 12], spreadDegrees: 60, gravityScale: 1,
      stretchMs: 30,
      colorOverLifetime: [[1, 0.9, 0.5], [1, 0.3, 0.05]], emissive: 3,
    },
  ] },
  { kind: "particles", name: "ventSmoke", layers: [
    {
      blend: "additive", sprite: "smoke_puff",
      rate: 6, lifetimeMs: 3000,
      spawnArea: { box: [1.2, 0, 0.4] },
      speed: 0.5, spreadDegrees: 12, gravityScale: -0.2, drag: 0.5,
      rotationDegrees: [0, 360],
      size: 1, sizeOverLifetime: [0.3, 1.5],
      opacityOverLifetime: [0, 0.8, 0.6, 0],
      scatterBias: 70,
    },
  ] },
  { kind: "particles", name: "rocketBlast", layers: [
    {
      blend: "additive", sprite: "fire_puff", burst: 14, lifetimeMs: [180, 320],
      spawnArea: { radius: 0.6 }, speed: [2, 6], spreadDegrees: 180, size: [0.8, 1.6],
      emissive: 4, emissiveOverLifetime: [1, 0.4, 0],
      frames: "overLifetime",
    },
    {
      blend: "additive", sprite: "smoke_puff", delayMs: 120, rate: 40, durationMs: 500,
      lifetimeMs: [1200, 2200], spawnArea: { radius: 1 }, speed: [0.5, 1.5],
      direction: "up", spreadDegrees: 50, size: [1, 2], color: [[0.5, 0.5, 0.5], [0.9, 0.85, 0.8]],
    },
    {
      blend: "cutout", sprite: "molten_drop", burst: [10, 16], lifetimeMs: [900, 1800],
      speed: [5, 11], spreadDegrees: 70, gravityScale: 1, collide: "stick",
      emissive: 2, emissiveOverLifetime: [1, 0],
    },
  ] },
],
surfaces: [
  { kind: "surface", name: "metal", textures: ["metal", "Metal-Panel"], impact: {
    particles: { kind: "particles", name: "@postretro.sparks", layers: [] },
    byDamageType: { plasma: { particles: { kind: "particles", name: "robotHit" } } },
  } },
],
entities: [
  { canonicalName: "robot", components: { health: {
    max: 60, impact: { particles: { kind: "particles", name: "robotHit" } },
  } } },
  { canonicalName: "plasma_gun", components: { weapon: {
    resolution: "hitscan", damage: 36, range: 128,
    primary: { trigger: "press", recoveryMs: 750, steps: [{ kind: "shot" }] },
    impact: { particles: { add: { kind: "particles", name: "rocketBlast" } } },
  } } },
],
impact: {
  surface: { particles: { kind: "particles", name: "@postretro.dust" } },
  body: { particles: { kind: "particles", name: "@postretro.blood" } },
},
render: { particles: { pixelsPerMeter: 48 } },
"#;

#[test]
fn a_mod_that_declares_its_hits_loads_them_alike_in_both_runtimes() {
    let capture = LogCapture::start();
    let loaded = manifests(EXAMPLE);
    let [(_, js), (_, luau)] = &loaded;
    assert_eq!(js.particles, luau.particles);
    assert_eq!(js.surfaces, luau.surfaces);
    assert_eq!(js.impact_defaults, luau.impact_defaults);
    assert_eq!(js.entities, luau.entities);
    assert_eq!(js.render, luau.render);
    assert!(warnings(&capture, "").is_empty());

    assert_eq!(
        declared(&js.particles),
        ["robotHit", "ventSmoke", "rocketBlast"]
    );
    let robot_hit = &js.particles.get("robotHit").unwrap().layers;
    assert_eq!(
        **robot_hit,
        [
            ParticleLayer {
                burst: [4, 7],
                speed: DrawRange::new(3.0, 7.0),
                direction: ParticleDirection::Reflect,
                spread_degrees: 35.0,
                gravity_scale: DrawRange::fixed(1.0),
                drag: DrawRange::fixed(0.2),
                collide: Some(ParticleCollide::Bounce(0.4)),
                rotation_degrees: DrawRange::new(0.0, 360.0),
                spin_degrees_per_second: DrawRange::new(-540.0, 540.0),
                frames: ParticleFrames::Random,
                ..ParticleLayer::new(
                    ParticleBlend::Cutout,
                    "bolt_scrap",
                    DrawRange::new(900.0, 1600.0)
                )
            },
            ParticleLayer {
                burst: [12, 12],
                speed: DrawRange::new(6.0, 12.0),
                spread_degrees: 60.0,
                gravity_scale: DrawRange::fixed(1.0),
                stretch_ms: 30.0,
                color_over_lifetime: [[1.0, 0.9, 0.5], [1.0, 0.3, 0.05]].into(),
                emissive: DrawRange::fixed(3.0),
                ..ParticleLayer::new(
                    ParticleBlend::Additive,
                    "spark",
                    DrawRange::new(120.0, 260.0)
                )
            },
        ]
    );
    let vent = &js.particles.get("ventSmoke").unwrap().layers[0];
    assert_eq!(vent.spawn_area, Some(SpawnArea::Box([1.2, 0.0, 0.4])));
    assert_eq!(vent.rate, 6.0);
    assert_eq!(vent.duration_ms, None);
    assert_eq!(*vent.opacity_over_lifetime, [0.0, 0.8, 0.6, 0.0]);
    assert_eq!(vent.scatter_bias, 70.0);
    let blast = &js.particles.get("rocketBlast").unwrap().layers;
    assert_eq!(blast[0].spawn_area, Some(SpawnArea::Sphere(0.6)));
    assert_eq!(blast[1].delay_ms, DrawRange::fixed(120.0));
    assert_eq!(blast[1].duration_ms, Some(500.0));
    assert_eq!(blast[1].direction, ParticleDirection::Up);
    assert_eq!(blast[1].color, [[0.5, 0.5, 0.5], [0.9, 0.85, 0.8]]);
    assert_eq!(blast[2].collide, Some(ParticleCollide::Stick));

    let metal = js.surfaces.claiming("metal-panel-004").unwrap();
    assert_eq!(metal.name, "metal");
    for (damage_type, effect) in [(None, "@postretro.sparks"), (Some("plasma"), "robotHit")] {
        assert_eq!(
            metal.impact.response(damage_type).particles.as_deref(),
            Some(effect)
        );
    }
    let health = js.entities[0].health.as_ref().unwrap();
    assert_eq!(health.impact, Some(ImpactBlock::throwing("robotHit")));
    let weapon = js.entities[1].weapon.as_ref().unwrap();
    assert_eq!(
        weapon.impact,
        Some(WeaponImpactBlock {
            particles: WeaponImpactThrow::Add("rocketBlast".to_string()),
        })
    );
    assert_eq!(
        js.impact_defaults.surface,
        Some(ImpactBlock::throwing("@postretro.dust"))
    );
    assert_eq!(js.render.particles.pixels_per_meter, 48.0);
}

/// One layer with `fields` beside the ones every layer needs.
fn layer(fields: &str) -> String {
    format!("{{ blend: \"additive\", sprite: \"spark\", lifetimeMs: 100, {fields} }}")
}

fn effect(name: &str, layers: &[String]) -> String {
    format!(
        "{{ kind: \"particles\", name: \"{name}\", layers: [{}] }}",
        layers.join(", ")
    )
}

#[test]
fn a_malformed_layer_drops_its_effect_alone_and_names_the_key_path() {
    let sound = layer("burst: 1");
    for (fields, reason) in [
        ("burst: 1, foo: 2", ".foo`"),
        ("burst: 1, speed: [3]", ".speed` must be"),
        ("burst: 1, speed: [7, 3]", ".speed must put"),
        ("burst: 1.5", ".burst` must be a whole number"),
        ("rate: [1, 2]", ".rate` must be a number"),
        ("rate: 1, durationMs: 0", ".durationMs must be above 0"),
        ("speed: 1", " must have a `burst` or a `rate`"),
        ("burst: 1, direction: [0, 0, 0]", ".direction must be"),
        ("burst: 1, direction: \"down\"", ".direction` must be"),
        (
            "burst: 1, spawnArea: { radius: 1, box: [1, 1, 1] }",
            ".spawnArea` must be",
        ),
        ("burst: 1, collide: { bounce: 2 }", ".collide.bounce must"),
        ("burst: 1, frames: { fps: 0 }", ".frames.fps must be"),
        ("burst: 1, color: [1, 1]", ".color` must be"),
        (
            "burst: 1, colorOverLifetime: [1, 1, 1]",
            ".colorOverLifetime`",
        ),
        ("burst: 1, sizeOverLifetime: []", ".sizeOverLifetime must"),
        ("burst: 1, pixelLook: 1", ".pixelLook` must be a boolean"),
    ] {
        let capture = LogCapture::start();
        let list = [
            effect("bad", &[sound.clone(), layer(fields)]),
            effect("good", std::slice::from_ref(&sound)),
        ];
        for (runtime, manifest) in manifests(&format!("particles: [{}]", list.join(", "))) {
            assert_eq!(
                declared(&manifest.particles),
                ["good"],
                "{runtime}: {fields}"
            );
        }
        let warned = warnings(&capture, "");
        assert_eq!(warned.len(), 2, "{fields}: one per runtime: {warned:?}");
        let wanted = format!("particles[0].layers[1]{reason}");
        for warning in &warned {
            assert!(warning.contains(&wanted), "{fields}: {warning}");
        }
    }
}

#[test]
fn an_effect_may_not_take_the_engines_names() {
    let capture = LogCapture::start();
    let list = effect("@postretro.sparks", &[layer("burst: 1")]);
    let engine = engine_particles()
        .iter()
        .find(|effect| effect.name == "@postretro.sparks");
    for (runtime, manifest) in manifests(&format!("particles: [{list}]")) {
        assert!(manifest.particles.is_empty(), "{runtime}");
        assert_eq!(
            manifest.particles.get("@postretro.sparks"),
            engine,
            "{runtime}"
        );
    }
    assert_eq!(warnings(&capture, "particles[0].name").len(), 2);
}

#[test]
fn a_malformed_surface_drops_alone_and_its_textures_go_unclaimed() {
    let capture = LogCapture::start();
    for (runtime, manifest) in manifests(
        r#"surfaces: [
            { kind: "surface", name: "tile", textures: ["tile"], impact: { byDamageType: {} } },
            { kind: "surface", name: "carpet", textures: ["carpet"], impact: { particles: false } },
        ]"#,
    ) {
        assert_eq!(manifest.surfaces.claiming("tile_01"), None, "{runtime}");
        let carpet = manifest.surfaces.claiming("carpet_01").unwrap();
        assert_eq!(carpet.impact.response(None).particles, None, "{runtime}");
    }
    let warned = warnings(&capture, "`surfaces[0].impact.particles` is required");
    assert_eq!(warned.len(), 2, "{warned:?}");
}

#[test]
fn a_malformed_impact_default_keeps_the_engines_and_the_other_key_stands() {
    let capture = LogCapture::start();
    for (runtime, manifest) in manifests(
        r#"impact: {
            surface: { particles: "dust" },
            body: { particles: { kind: "particles", name: "oil" } },
            floor: 1,
        }"#,
    ) {
        assert_eq!(manifest.impact_defaults.surface, None, "{runtime}");
        assert_eq!(
            manifest.impact_defaults.body,
            Some(ImpactBlock::throwing("oil")),
            "{runtime}"
        );
    }
    assert_eq!(warnings(&capture, "`impact.surface.particles`").len(), 2);
    assert_eq!(warnings(&capture, "`impact.floor`").len(), 2);
}

#[test]
fn a_row_for_an_unregistered_damage_type_drops_wherever_it_is_authored() {
    let capture = LogCapture::start();
    let block = r#"{
        particles: { kind: "particles", name: "any" },
        byDamageType: { plasma: { particles: false }, typo: { particles: false } },
    }"#;
    let fields = format!(
        r#"damageTypes: [{{ kind: "damageType", name: "plasma" }}],
        surfaces: [{{ kind: "surface", name: "metal", textures: ["metal"], impact: {block} }}],
        impact: {{ surface: {block}, body: {block} }},
        entities: [{{ canonicalName: "robot", components: {{ health: {{ max: 1, impact: {block} }} }} }}]"#
    );
    for (runtime, manifest) in manifests(&fields) {
        let health = manifest.entities[0].health.as_ref().unwrap();
        for block in [
            &manifest.surfaces.claiming("metal").unwrap().impact,
            manifest.impact_defaults.surface(),
            manifest.impact_defaults.body(),
            health.impact.as_ref().unwrap(),
        ] {
            assert_eq!(
                block.by_damage_type.keys().collect::<Vec<_>>(),
                ["plasma"],
                "{runtime}"
            );
            assert_eq!(block.any.particles.as_deref(), Some("any"), "{runtime}");
        }
    }
    let warned = warnings(
        &capture,
        "byDamageType.typo names no registered damage type",
    );
    assert_eq!(warned.len(), 8, "one a place a runtime: {warned:?}");
}

#[test]
fn a_malformed_particle_grid_keeps_the_default_and_the_other_render_fields() {
    for authored in ["0", "-8", "4097", "\"32\"", "[32]"] {
        let capture = LogCapture::start();
        let fields = format!(
            "render: {{ ghosts: \"dither\", particles: {{ pixelsPerMeter: {authored} }} }}"
        );
        for (runtime, manifest) in manifests(&fields) {
            assert_eq!(
                manifest.render.particles.pixels_per_meter, 32.0,
                "{runtime}: {authored}"
            );
            assert_eq!(manifest.render.ghosts, ModGhostTransparency::Dither);
        }
        let warned = warnings(
            &capture,
            "`render.particles.pixelsPerMeter` must be above 0",
        );
        assert_eq!(warned.len(), 2, "{authored}: one per runtime: {warned:?}");
    }
}
