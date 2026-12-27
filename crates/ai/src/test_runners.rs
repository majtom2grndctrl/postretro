// Test-only drivers of the AI tick: the bridge from sim's own test build, and
// one-call ticks over an open world.
// See: context/lib/testing_guide.md

use std::{borrow::Cow, cell::RefCell};

use postretro_entities::{
    EntityRegistry, FactionRegistry, FactionSentimentState, LiveFriendlyFire,
};

use crate::ai_host::{AiStep, AiTickInputs, AiTickResult, SimAiHost};
use crate::collision::{CollisionWorld, MovingBody, moving::CombinedCollisionWorld};
use crate::nav::NavGraph;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::strike_stage::StrikeWorld;
use crate::{AiRuntime, run_ai_step, run_ai_tick_with_host};

/// Adapt `postretro-sim`'s unit-test crate identity to AI's normal sim
/// dependency. Cargo compiles those as distinct crate instances in the
/// sim(dev) -> AI -> sim(normal) cycle, even though their lower-layer entity,
/// collision, and descriptor values are shared.
#[doc(hidden)]
#[macro_export]
macro_rules! test_tick_runner {
    ($runtime:expr) => {
        $crate::test_tick_runner!($runtime, None)
    };
    // `$clips` is an `Option<&HitZoneStore>` of AI's own sim build, loaded
    // from the same models as the caller's store, for clip-timed attacks.
    ($runtime:expr, $clips:expr) => {
        |registry, tick_dt, step, host| {
            let friendly_fire = host.friendly_fire();
            let mut on_impact = |registry: &mut $crate::__postretro_entities::EntityRegistry| {
                host.on_impact(registry)
            };
            let mut concrete_host =
                $crate::__postretro_sim::ai_host::SimAiHost::new(friendly_fire, &mut on_impact);
            // The clip store is a type of the other `postretro_sim` build, so
            // the caller's cannot cross this bridge: without one built in AI's
            // build, every clip runs unresolved and a sweep meets authored
            // hitboxes alone.
            let clips: Option<
                &$crate::__postretro_sim::scripting_systems::hit_zones::HitZoneStore,
            > = $clips;
            let result = match step.act() {
                Ok(inputs) => {
                    let rebuilt_nav = inputs.nav_graph.map(|graph| {
                        $crate::__postretro_sim::nav::NavGraph::from_section(
                            &graph.to_section_for_test(),
                        )
                    });
                    let external_inputs = $crate::__postretro_sim::ai_host::AiTickInputs {
                        nav_graph: rebuilt_nav.as_ref(),
                        // The runner bridges two builds of `postretro_sim`, whose dock
                        // tables are different types; a gate test drives `ai` directly.
                        mover_nav: $crate::__postretro_sim::nav::MoverNav::none(),
                        collision_world: inputs.collision_world,
                        descriptors: inputs.descriptors,
                        descriptor_generation: inputs.descriptor_generation,
                        factions: inputs.factions,
                        faction_sentiment: inputs.faction_sentiment,
                        clips,
                        // The stage frame is the other build's `SimStage` too: AI
                        // sub-stages report only through the same-build runner.
                        schedule: Default::default(),
                        cpu: None,
                    };
                    $crate::run_ai_tick_with_host(
                        registry,
                        $runtime,
                        tick_dt,
                        external_inputs,
                        &mut concrete_host,
                    )
                }
                Err(world) => {
                    let unzoned =
                        $crate::__postretro_sim::scripting_systems::hit_zones::HitZoneStore::new();
                    $crate::run_ai_step(
                        registry,
                        $runtime,
                        tick_dt,
                        $crate::__postretro_sim::ai_host::AiStep::Sweep(
                            $crate::__postretro_sim::sim::strike_stage::StrikeWorld {
                                collision: world.collision,
                                hit_zones: clips.unwrap_or(&unzoned),
                                friendly_fire: world.friendly_fire,
                                anim_time: world.anim_time,
                            },
                        ),
                        &mut concrete_host,
                    )
                }
            };
            let open = concrete_host.strikes_open();
            let impacts = concrete_host.into_strike_impacts();
            host.forward_strikes(open, impacts);
            (
                result.events,
                result
                    .projectile_spawns
                    .into_iter()
                    .map(|spawn| (spawn.projectile, spawn.descriptor_class))
                    .collect::<Vec<_>>(),
            )
        }
    };
}

/// Run one tick with no navmesh, world or descriptors, returning the event
/// addresses it raised: one [`crate::ENEMY_ATTACK_EVENT`] per enemy that
/// attacked, plus each entered state's authored `on_enter`.
pub fn run_ai_tick(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    tick_dt: f32,
) -> Vec<Cow<'static, str>> {
    run_ai_tick_with_navigation(registry, runtime, tick_dt, None, None)
}

pub(crate) fn run_ai_tick_with_navigation(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    tick_dt: f32,
    nav_graph: Option<&NavGraph>,
    collision_world: Option<&CollisionWorld>,
) -> Vec<Cow<'static, str>> {
    let factions = FactionRegistry::default();
    let faction_sentiment = RefCell::new(FactionSentimentState::default());
    run_ai_tick_with_navigation_and_impact(
        registry,
        runtime,
        tick_dt,
        AiTickInputs {
            nav_graph,
            mover_nav: crate::nav::MoverNav::none(),
            collision_world,
            descriptors: &[],
            descriptor_generation: 0,
            factions: &factions,
            faction_sentiment: &faction_sentiment,
            clips: None,
            schedule: Default::default(),
            cpu: None,
        },
        |_| {},
    )
    .events
    .into_iter()
    .filter_map(|emission| emission.address)
    .collect()
}

pub(crate) fn run_ai_tick_with_navigation_and_impact(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    tick_dt: f32,
    inputs: AiTickInputs<'_>,
    on_impact: impl FnMut(&mut EntityRegistry),
) -> AiTickResult {
    let friendly_fire = LiveFriendlyFire::with_empty_overlay(inputs.factions);
    run_ai_tick_with_friendly_fire_and_impact(
        registry,
        runtime,
        tick_dt,
        inputs,
        friendly_fire,
        on_impact,
    )
}

/// [`run_ai_tick_with_navigation_and_impact`] reading `friendly_fire`, live
/// rows included, for contact strikes and the swings it sweeps.
pub(crate) fn run_ai_tick_with_friendly_fire_and_impact(
    registry: &mut EntityRegistry,
    runtime: &mut AiRuntime,
    tick_dt: f32,
    inputs: AiTickInputs<'_>,
    friendly_fire: LiveFriendlyFire<'_>,
    mut on_impact: impl FnMut(&mut EntityRegistry),
) -> AiTickResult {
    let mut host = SimAiHost::new(friendly_fire, &mut on_impact);
    let (collision_world, mover_nav, clips) =
        (inputs.collision_world, inputs.mover_nav, inputs.clips);
    let result = run_ai_tick_with_host(registry, runtime, tick_dt, inputs, &mut host);
    if host.strikes_open() {
        // Nothing moves a body here between the two steps, as steering does in
        // a full tick.
        let (open_air, unzoned) = (CollisionWorld::new(), HitZoneStore::new());
        let world = StrikeWorld {
            collision: &CombinedCollisionWorld::new(
                collision_world.unwrap_or(&open_air),
                mover_nav.movers,
                mover_nav.poses,
                MovingBody::Nobody,
            ),
            hit_zones: clips.unwrap_or(&unzoned),
            friendly_fire,
            anim_time: 0.0,
        };
        run_ai_step(registry, runtime, tick_dt, AiStep::Sweep(world), &mut host);
    }
    result
}
