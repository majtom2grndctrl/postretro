use postretro_entities::components::fog_volume::FogAnimation;
use postretro_entities::components::light::{
    FalloffKind, LightAnimation, LightComponent, LightKind,
};
use postretro_entities::{
    Component, EmissiveAnimation, EmissiveVolumeComponent, FogVolumeComponent, Transform,
};
use postretro_foundation::SkyControlSet;
use postretro_level_format::emissive::EmissiveVolumeRecord;
use postretro_level_format::fog_volumes::FogVolumeRecord;
use postretro_level_format::sky::{SkyControl, SkySection};
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::emissive_volume::EMISSIVE_TABLE_ENTRY_BYTES;
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_render_cpu::fog_volume::FogVolume;

use super::*;
use crate::sky::{SkyControlCall, SkyControls};

const DT: f32 = 1.0 / 60.0;
/// How long each of the four below takes to rise.
const RISE_MS: f32 = 1000.0;

/// What one step packs for the renderer.
#[derive(Debug)]
struct Packed {
    light_radius: f32,
    fog_density: f32,
    glow: f32,
    sky: f32,
}

/// Steps `state`'s clocked bridges by `dt` as `advance` does.
fn step(state: &mut PresentationState, script_ctx: &ScriptCtx, dt: f32) -> Packed {
    let mut registry = script_ctx.registry.borrow_mut();
    let lights = state
        .light_bridge
        .update(&mut registry, state.script_time as f32, 1.0);
    let influence: &[f32] = bytemuck::cast_slice(lights.expect("a light").influence_bytes);
    let light_radius = influence[3];

    state
        .fog_volume_bridge
        .tick(&mut registry, state.script_time);
    let (volumes, _, _) = state
        .fog_volume_bridge
        .update_volumes(&registry)
        .expect("a fog volume");
    let fog_density = bytemuck::pod_read_unaligned::<FogVolume>(volumes).density;

    let elapsed = LimiterFrameInput {
        elapsed_seconds: dt,
    };
    let limiter = pack_limiter_frame(elapsed, true, false);
    state
        .emissive_volume_bridge
        .update(&mut registry, state.script_time, Some(&limiter));
    let table = state.emissive_volume_bridge.pending_upload().table;
    // Entry 0 is for faces of no volume.
    let glow = bytemuck::pod_read_unaligned(&table[EMISSIVE_TABLE_ENTRY_BYTES..][..4]);
    state.emissive_volume_bridge.finish_presentation(true);

    let drawn = state.sky_controls.present(state.script_time, &limiter);
    let sky = drawn.expect("a sky control").values[0];
    state.sky_controls.finish_presentation(true);
    Packed {
        light_radius,
        fog_density,
        glow,
        sky,
    }
}

/// A flash as a rocket's hit spawns it, its range widening from 1 to 4 m.
fn widening_flash() -> LightComponent {
    LightComponent {
        origin: [0.0; 3],
        light_type: LightKind::Point,
        intensity: 1.0,
        color: [1.0; 3],
        falloff_model: FalloffKind::Linear,
        falloff_range: 1.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        is_dynamic: true,
        animated_slot: None,
        follow_transform: false,
        carrier: None,
        animation: Some(LightAnimation {
            period_ms: RISE_MS,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: Some(vec![1.0, 0.0]),
            color: None,
            direction: None,
            radius: Some(vec![1.0, 4.0]),
        }),
        follow_glow: false,
    }
}

fn animate<T: Component + Clone>(
    registry: &mut EntityRegistry,
    id: Option<EntityId>,
    edit: impl FnOnce(&mut T),
) {
    let id = id.expect("the volume spawned");
    let mut volume = registry.get_component::<T>(id).unwrap().clone();
    edit(&mut volume);
    registry.set_component(id, volume).unwrap();
}

/// A level with the flash, a fog volume, a glowing volume and a sky's control,
/// each rising from the first step on.
fn rising() -> (PresentationState, ScriptCtx) {
    let mut state = PresentationState::new();
    let script_ctx = ScriptCtx::new();
    {
        let registry = &mut script_ctx.registry.borrow_mut();
        let flash = registry.spawn(Transform::default());
        registry.set_component(flash, widening_flash()).unwrap();

        let fog = FogVolumeRecord {
            min: [-1.0; 3],
            density: 0.0,
            max: [1.0; 3],
            edge_softness: 0.0,
            glow: 0.0,
            radial_falloff: 1.0,
            tint: [1.0; 3],
            saturation: 1.0,
            min_brightness: 0.0,
            light_range: 1.0,
            anisotropy: 0.0,
            ambient_scatter: 0.0,
            center: [0.0; 3],
            inv_half_ext: [1.0; 3],
            half_diag: 1.8,
            shape_mode: 0.0,
            plane_count: 0,
            planes: Vec::new(),
            tags: Vec::new(),
        };
        let fogs = &mut state.fog_volume_bridge;
        fogs.populate_from_level(registry, &[fog]);
        animate(registry, fogs.entity_for_map_index(0), |fog| {
            let fog: &mut FogVolumeComponent = fog;
            fog.animation = Some(FogAnimation {
                period_ms: RISE_MS,
                phase: None,
                play_count: Some(1),
                density: Some(vec![0.0, 1.0]),
                saturation: None,
                min_brightness: None,
                light_range: None,
            });
        });

        let glow = EmissiveVolumeRecord {
            min: 0.0,
            max: 1.0,
            color: [1.0; 3],
            origin: [0.0; 3],
            faces: vec![0],
            tags: Vec::new(),
        };
        let glows = &mut state.emissive_volume_bridge;
        let white = EmissiveFlashSource::new(1.0, [1.0; 3]);
        glows.populate_from_level(registry, &[glow], &[white]);
        animate(registry, glows.entity_for_map_index(0), |glow| {
            let glow: &mut EmissiveVolumeComponent = glow;
            glow.install_animation(EmissiveAnimation {
                period_ms: RISE_MS,
                play_count: Some(1),
                brightness: vec![0.0, 1.0],
            });
        });
    }
    let name = "power".to_owned();
    state.sky_controls = SkyControls::for_level(&SkySection {
        controls: vec![SkyControl {
            name: name.clone(),
            start: 0.0,
        }],
        skies: Vec::new(),
        images: Vec::new(),
        textures: Vec::new(),
    });
    state.sky_controls.queue(SkyControlCall::Set(SkyControlSet {
        control: name,
        value: 1.0,
        period_ms: RISE_MS,
    }));
    (state, script_ctx)
}

#[test]
fn cpu_animated_values_move_within_their_ticks() {
    /// The tick that is slow, well inside the rise.
    const TICK: u32 = 20;
    const FACTOR: u32 = 4;
    let (mut state, script_ctx) = rising();
    let mut shown = Vec::new();
    for tick in 0..TICK {
        state.script_time = f64::from(tick) / 60.0;
        shown = vec![step(&mut state, &script_ctx, DT)];
    }
    let kept = KeptTick::keep(&state, &script_ctx, &AiWeaponControllers::default());

    let end = f64::from(TICK) / 60.0;
    let next = NextTick {
        script_ctx: &script_ctx,
        dt: DT,
        script_time: end,
        anim_time: end,
        contacts: &[],
    };
    for frame in 1..FACTOR {
        let mut moment = kept.moment(next, f64::from(frame) / f64::from(FACTOR));
        let elapsed = DT * frame as f32 / FACTOR as f32;
        let packed = step(&mut moment.state, &moment.script_ctx, elapsed);
        shown.push(packed);
    }
    state.script_time = end;
    shown.push(step(&mut state, &script_ctx, DT));

    // Each climbs evenly, so a quarter of a tick is a quarter of its climb.
    for pair in shown.windows(2) {
        let climbed = [
            pair[1].light_radius - pair[0].light_radius,
            pair[1].fog_density - pair[0].fog_density,
            pair[1].glow - pair[0].glow,
            pair[1].sky - pair[0].sky,
        ];
        assert!(climbed.iter().all(|step| *step > 0.0), "{shown:#?}");
    }
}
