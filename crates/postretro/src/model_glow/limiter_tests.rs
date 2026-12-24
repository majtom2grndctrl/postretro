// Tests: no declared glow, and no light that follows one, passes a strobe, and
// a projectile's packed light is its authored one times the body's strength.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use glam::Vec3;
use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::{MeshComponent, switch_animation_state};
use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_foundation::{
    FalloffKind, GLOW_WHITE, GlowCurve, GlowDescriptor, ProjectileBodyVisual, ProjectileDescriptor,
    ProjectileLight, ProjectileVisual,
};

use super::glow_test_fixtures::*;

/// Full on for half a period, off for the other.
fn strobe(hz: f32) -> GlowDescriptor {
    let samples: Vec<f32> = (0..=100)
        .map(|n| if n % 100 < 50 { 1.0 } else { 0.0 })
        .collect();
    GlowDescriptor::Curve(GlowCurve {
        period_ms: 1000.0 / hz,
        strength: samples.into(),
        play_count: None,
        color: GLOW_WHITE,
    })
}

fn projectile_light(follow_glow: bool) -> ProjectileLight {
    ProjectileLight {
        color: [1.0, 0.5, 0.25],
        intensity: 4.0,
        falloff_range: 6.0,
        falloff_model: FalloffKind::Linear,
        follow_glow,
    }
}

fn projectile(
    model: &str,
    glow: Option<GlowDescriptor>,
    follow_glow: bool,
) -> ProjectileDescriptor {
    ProjectileDescriptor {
        speed: 30.0,
        radius: 0.1,
        lifetime_ms: 60_000.0,
        visual: ProjectileVisual {
            body: ProjectileBodyVisual::Model {
                model: model.to_owned(),
                glow,
            },
            trail: None,
            light: Some(projectile_light(follow_glow)),
            impact_light: None,
        },
        ghost: false,
    }
}

/// Fire `descriptor` through the simulation's own spawn.
pub(super) fn host_projectile(stage: &mut Stage, descriptor: ProjectileDescriptor) -> EntityId {
    let owner = stage.registry.spawn(Transform::default());
    postretro_sim::sim::spawn_projectile(
        &mut stage.registry,
        owner,
        owner,
        postretro_sim::weapon::ProjectileLaunch::for_test(
            Vec3::ONE,
            Vec3::X,
            30.0,
            0.1,
            64.0,
            60.0,
            1.0,
            Vec3::ZERO,
            "launcher".to_owned(),
            descriptor,
            None,
        ),
        None,
        Default::default(),
    )
    .expect("the registry has room")
}

/// Fire a `model` body with `glow` and a light that follows it.
pub(super) fn fire_rocket(stage: &mut Stage, model: &str, glow: GlowDescriptor) -> EntityId {
    host_projectile(stage, projectile(model, Some(glow), true))
}

/// Present `descriptor` through the visual spawn that a client's copy and a
/// host's copy of a remote shot share.
fn observed_projectile(stage: &mut Stage, projectile: ProjectileDescriptor) -> EntityId {
    let before: Vec<EntityId> = lit(stage);
    crate::netcode::HostProjectilePresentations::default().spawn_remote(
        &mut stage.registry,
        &mut crate::netcode::NetworkIdAllocator::for_test(),
        &mut crate::netcode::ReplicableSet::default(),
        &mut postretro_net::replication::ServerReplication::new(),
        &postretro_sim::sim::RemoteProjectilePresentationLaunch {
            action: None,
            model_scale: 1.0,
            owner_client_id: 1,
            shot_id: postretro_foundation::ShotId::from_parts(
                1,
                1,
                postretro_foundation::ActivationLane::Primary,
                0,
            ),
            origin: Vec3::ONE,
            direction: Vec3::X,
            range: 64.0,
            descriptor_class: "launcher".to_owned(),
            projectile,
        },
        1,
    );
    lit(stage)
        .into_iter()
        .find(|id| !before.contains(id))
        .expect("the presentation carries its light")
}

fn lit(stage: &Stage) -> Vec<EntityId> {
    stage
        .registry
        .iter_with_kind(ComponentKind::Light)
        .map(|(id, _)| id)
        .collect()
}

/// The light buffer as the renderer holds it, for the only light: a frame that
/// changes nothing uploads nothing.
#[derive(Default)]
pub(super) struct PackedLight(f32);

impl PackedLight {
    /// Its packed red, which is colour times intensity.
    pub(super) fn red(&mut self, stage: &mut Stage) -> f32 {
        let time = stage.time as f32;
        let update = stage.lights.update(&mut stage.registry, time, 1.0);
        if let Some(update) = update.filter(|update| update.has_dirty_data) {
            self.0 = f32::from_ne_bytes(update.lights_bytes[16..20].try_into().unwrap());
        }
        self.0
    }
}

#[test]
fn a_projectile_light_packs_its_bodys_strength_on_the_same_frame() {
    for spawn in [host_projectile, observed_projectile] {
        for follow in [true, false] {
            let mut stage = Stage::new(vec![]);
            let id = spawn(&mut stage, projectile(MODEL, Some(ramp(2.0, None)), follow));
            let mut packed = PackedLight::default();
            let mut seen = Vec::new();
            for _ in 0..90 {
                stage.frame();
                let strength = stage.body(id);
                let expected = if follow { 4.0 * strength } else { 4.0 };
                let red = packed.red(&mut stage);
                assert!((red - expected).abs() < 1e-5, "{red} != {expected}");
                let fog = stage
                    .lights
                    .collect_all_as_map_lights(&stage.registry, stage.time as f32);
                assert!((fog[0].0.intensity - expected).abs() < 1e-5);
                seen.push(strength);
            }
            assert!(seen.windows(2).any(|pair| pair[0] != pair[1]), "it moves");
            let light = stage.registry.get_component::<LightComponent>(id).unwrap();
            assert_eq!(light.intensity, 4.0, "the component is untouched");
        }
    }
}

// The light shows what the body hides: a bright body clips to white, a dark or
// unloaded one shows nothing.
#[test]
fn a_following_light_never_strobes_whatever_its_body_shows() {
    for (model, body_scale) in [
        (BRIGHT_MODEL, 17.0f32),
        (MODEL, 1.0),
        (DARK_MODEL, 0.0),
        (UNLOADED_MODEL, 0.0),
    ] {
        for hz in [4.0, 6.0, 10.0] {
            let run = |enabled| {
                let mut stage = Stage::new(vec![]);
                stage.enabled = enabled;
                let id = fire_rocket(&mut stage, model, strobe(hz));
                let mut packed = PackedLight::default();
                let (mut body, mut light) = (vec![], vec![]);
                for _ in 0..300 {
                    stage.frame();
                    body.push((stage.body(id) * body_scale).min(1.0));
                    light.push(packed.red(&mut stage) / 4.0);
                }
                (body, light)
            };
            let (_, unlimited) = run(false);
            let control = worst_transitions(&unlimited);
            assert!(control > 6, "{model} at {hz} Hz: {control} unlimited");
            let (body, light) = run(true);
            let still_moves = light[240..].windows(2).any(|pair| pair[0] != pair[1]);
            assert!(still_moves, "{model} at {hz} Hz: frozen, not limited");
            let (body, light) = (worst_transitions(&body), worst_transitions(&light));
            assert!(body <= 6, "{model} at {hz} Hz: body {body}");
            assert!(light <= 6, "{model} at {hz} Hz: light {light}");
        }
    }
}

// A brightening glow never caps its light, so the two can multiply past f32.
#[test]
fn a_following_light_stays_finite_at_any_strength() {
    let mut stage = Stage::unlimited(vec![]);
    let mut rocket = projectile(MODEL, Some(steady(4.0)), true);
    rocket.visual.light.as_mut().unwrap().intensity = f32::MAX;
    let id = host_projectile(&mut stage, rocket);
    stage.frame();
    let light = stage.registry.get_component::<LightComponent>(id).unwrap();
    assert_eq!(
        light.intensity * stage.body(id),
        f32::INFINITY,
        "it would overflow"
    );
    assert_eq!(PackedLight::default().red(&mut stage), f32::MAX);
}

#[test]
fn a_hidden_following_light_costs_no_repack_and_returns_at_its_strength() {
    let mut stage = Stage::unlimited(vec![]);
    let id = fire_rocket(&mut stage, MODEL, ramp(2.0, None));
    let repacks = |stage: &mut Stage| {
        stage.frame();
        let time = stage.time as f32;
        stage
            .lights
            .update(&mut stage.registry, time, 1.0)
            .is_some_and(|update| update.has_dirty_data)
    };
    assert!(repacks(&mut stage));
    assert!(repacks(&mut stage), "a drawn light follows its body");
    stage.registry.set_drawn(id, false).unwrap();
    assert!(repacks(&mut stage), "it goes dark");
    let hidden_at = stage.body(id);
    for _ in 0..30 {
        assert!(!repacks(&mut stage));
    }
    assert_ne!(stage.body(id), hidden_at, "its clock keeps running");
    stage.registry.set_drawn(id, true).unwrap();
    stage.frame();
    let red = PackedLight::default().red(&mut stage);
    assert!((red - 4.0 * stage.body(id)).abs() < 1e-5, "{red}");
}

#[test]
fn alternating_a_glowing_state_with_a_plain_one_never_strobes() {
    let strobed = |enabled| {
        let mut stage = Stage::new(vec![]);
        stage.enabled = enabled;
        let npc = stage.spawn_mesh(animated(&[("idle", None), ("dark", Some(steady(0.0)))]));
        (0..300)
            .map(|n| {
                let state = if (n / 5) % 2 == 0 { "idle" } else { "dark" };
                switch_animation_state(&mut stage.registry, npc, state);
                stage.frame();
                stage.body(npc)
            })
            .collect::<Vec<f32>>()
    };
    assert!(worst_transitions(&strobed(false)) > 6, "6 Hz flashes");
    let worst = worst_transitions(&strobed(true));
    assert!(worst <= 6, "{worst} transitions");
}

// Every declared glow is limited each frame, so one that draws again is judged
// on what it did meanwhile. The stage never learns what is drawn; an entity its
// presentation surface hides is the case it could wrongly skip.
#[test]
fn an_undrawn_instance_keeps_its_history() {
    let run = |hidden: std::ops::Range<usize>| {
        let mut stage = Stage::new(vec![]);
        let mut mesh = MeshComponent::stateless(MODEL.to_owned());
        mesh.glow = Some(strobe(6.0));
        let id = stage.spawn_mesh(mesh);
        (0..120)
            .map(|n| {
                stage.registry.set_drawn(id, !hidden.contains(&n)).unwrap();
                stage.frame();
                stage.body(id)
            })
            .collect::<Vec<f32>>()
    };
    assert_eq!(run(0..0), run(30..60));
}

#[test]
fn a_frame_that_never_presents_leaves_the_glow_where_it_was() {
    let mut stage = Stage::new(vec![]);
    let id = stage.spawn_mesh(animated(&[
        ("lit", Some(steady(1.0))),
        ("dark", Some(steady(0.0))),
    ]));
    stage.frames(30);
    assert_eq!(stage.body(id), 1.0);
    switch_animation_state(&mut stage.registry, id, "dark");
    stage.resolve();
    let first = stage.body(id);
    assert!(first > 0.0 && first < 1.0, "rate capped: {first}");
    stage.glow.finish_presentation(false);
    stage.resolve();
    let merged = stage.body(id);
    let expected = 1.0 - 2.0 * (1.0 - first);
    assert!(
        (merged - expected).abs() < 1e-5,
        "from the start, over both frames' time: {merged} != {expected}"
    );
}
