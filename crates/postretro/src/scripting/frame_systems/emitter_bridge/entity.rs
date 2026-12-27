// Entity emitters: the per-frame update over `BillboardEmitterComponent`, its
// spin tweens and state cleanup.
// See: context/lib/scripting.md

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::registry::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, Transform,
};
use postretro_render_cpu::smoke::MAX_SPRITES;
use postretro_sim::particle_pool::{ParticleParameters, ParticlePool};

use super::EmitterBridge;
use super::spawn::spawn_one;
use super::state::{EmitterBridgeState, emitter_seed, rate_limited_warn};
use crate::scripting_systems::eval_curve;
use crate::scripting_systems::particle_render::ParticleRenderCollector;
use crate::sprite_collection::derive_collection_id;

impl EmitterBridge {
    /// Cache an applied spin tween. A supplied age is sampled without adding
    /// this frame's delta again; following frames advance normally.
    pub(crate) fn seed_replicated_state(
        &mut self,
        registry: &EntityRegistry,
        id: EntityId,
        elapsed: Option<f64>,
    ) -> bool {
        if elapsed
            .is_some_and(|value| !value.is_finite() || value < 0.0 || !(value as f32).is_finite())
        {
            return false;
        }
        let Ok(component) = registry.get_component::<BillboardEmitterComponent>(id) else {
            return false;
        };
        let origin = registry
            .get_component::<Transform>(id)
            .map(|transform| transform.position)
            .unwrap_or(Vec3::ZERO);
        let state = self
            .states
            .entry(id)
            .or_insert_with(|| EmitterBridgeState::new(emitter_seed(id, origin)));
        state.last_spin_animation = component.spin_animation.clone();
        if component.spin_animation.is_none() {
            state.spin_elapsed = 0.0;
            state.skip_next_spin_advance = false;
        } else if let Some(elapsed) = elapsed {
            state.spin_elapsed = elapsed as f32;
            state.skip_next_spin_advance = component.spin_animation.is_some();
        }
        true
    }

    /// Install reactions run at clock zero, before any running-frame delta.
    /// Cache their tweens without emitting particles or consuming that first delta.
    pub(crate) fn start_installed_animations(&mut self, registry: &EntityRegistry) {
        for (id, value) in registry.iter_with_kind(ComponentKind::BillboardEmitter) {
            let ComponentValue::BillboardEmitter(component) = value else {
                continue;
            };
            if component.spin_animation.is_none() {
                continue;
            }
            let origin = registry
                .get_component::<Transform>(id)
                .map(|transform| transform.position)
                .unwrap_or(Vec3::ZERO);
            let mut state = EmitterBridgeState::new(emitter_seed(id, origin));
            state.last_spin_animation = component.spin_animation.clone();
            self.states.insert(id, state);
        }
    }

    /// Walk every drawn entity with a `BillboardEmitterComponent`, fire bursts +
    /// rate-based emission + spin animation, and spawn anonymous pool particles.
    ///
    /// `delta` advances emission; `spin_delta` is this frame's script-clock
    /// advance. Developer animation freeze holds tweens while particles keep running.
    ///
    /// `current_time` is seconds since level load (matches the engine frame
    /// clock). Used for rate-limited cap warnings.
    ///
    /// Pool survivor counts include every parameter block for this emitter.
    pub(crate) fn update(
        &mut self,
        registry: &mut EntityRegistry,
        delta: f32,
        spin_delta: f32,
        current_time: f32,
        pool: &mut ParticlePool,
        collector: &mut ParticleRenderCollector,
    ) {
        if delta <= 0.0 {
            // Defensive: a zero / negative delta should not advance accumulators
            // or animations. Still purge stale entries below.
            self.purge_stale(registry);
            return;
        }

        pool.set_current_time(f64::from(current_time));

        // --- Pass 1: snapshot emitter state before component tween writes.
        struct Plan {
            id: EntityId,
            component: BillboardEmitterComponent,
            origin: Vec3,
            live_count: usize,
        }

        // Emitters read through the presentation surface: an undrawn entity
        // emits nothing and advances no accumulator, burst or tween, while its
        // state entry stays (pass 3) so emission resumes cleanly once shown.
        // Particles spawn from `surface.transform`: the unblended pose plus the
        // emergence offset, so a trail starts beside its drawn shooter.
        let mut plans: Vec<Plan> = Vec::new();
        let surface = registry.presentation();
        for (id, value) in surface.iter_with_kind(ComponentKind::BillboardEmitter) {
            if let ComponentValue::BillboardEmitter(component) = value {
                let origin = surface
                    .transform(id)
                    .map(|t| t.position)
                    .unwrap_or(Vec3::ZERO);
                plans.push(Plan {
                    id,
                    component: component.clone(),
                    origin,
                    live_count: pool.live_count(id),
                });
            }
        }

        // --- Pass 2: per-emitter logic. Mutate state, write component back,
        // spawn particles. Each iteration is a single emitter; borrows do not
        // overlap with the `iter_with_kind` borrow above (it dropped at end of
        // pass 1).
        for plan in plans {
            let Plan {
                id,
                mut component,
                origin,
                mut live_count,
            } = plan;

            // First-seen: seed the LCG from emitter position. XOR with
            // entity raw id so two emitters at the same authored origin do
            // not collide.
            let state = self
                .states
                .entry(id)
                .or_insert_with(|| EmitterBridgeState::new(emitter_seed(id, origin)));
            // XOR step counter into the rand state so a re-tick from the same
            // origin does not reproduce a previous frame's spawn stream.
            state.step = state.step.wrapping_add(1);
            state.rand_state ^= state.step;

            let mut component_changed = false;
            // Resolve once per emitter frame, never per particle. The immutable
            // block is minted lazily by the pool only if a spawn succeeds.
            let collection = collector
                .resolve_collection(&derive_collection_id(
                    &component.sprite,
                    Some(component.lifetime),
                    None,
                    0.0,
                    None,
                    None,
                ))
                .unwrap_or(usize::MAX);
            let parameters = ParticleParameters {
                lifetime: component.lifetime,
                buoyancy: component.buoyancy,
                drag: component.drag,
                size_curve: component.size_over_lifetime.clone(),
                opacity_curve: component.opacity_over_lifetime.clone(),
                collection,
                tint: component.color,
            };

            // --- 1. Burst handling. Bursts fire even when rate == 0; clamp
            // to per-emitter headroom.
            if let Some(requested) = component.burst {
                let headroom = MAX_SPRITES.saturating_sub(live_count);
                let to_spawn = (requested as usize).min(headroom);
                let dropped = (requested as usize) - to_spawn;
                if dropped > 0 {
                    rate_limited_warn(
                        state,
                        current_time,
                        format_args!(
                            "[EmitterBridge] emitter {id} burst dropped {dropped} particles (cap {MAX_SPRITES}, live {live_count})"
                        ),
                    );
                }
                for _ in 0..to_spawn {
                    if spawn_one(pool, &parameters, &component, origin, id, state) {
                        live_count += 1;
                    } else {
                        break;
                    }
                }
                component.burst = None;
                component_changed = true;
            }

            // --- 2. Rate-based emission.
            if component.rate > 0.0 {
                state.accumulator += delta * component.rate;
                while state.accumulator >= 1.0 {
                    if live_count >= MAX_SPRITES {
                        rate_limited_warn(
                            state,
                            current_time,
                            format_args!(
                                "[EmitterBridge] emitter {id} at cap {MAX_SPRITES}, dropping rate-based spawn"
                            ),
                        );
                        // Preserve fractional progress so resumption is smooth
                        // — don't carry the integer portion that would grant a
                        // free spawn the moment a slot frees up. Drops the
                        // backlog without erasing in-flight sub-tick progress.
                        state.accumulator = state.accumulator.fract();
                        break;
                    }
                    if !spawn_one(pool, &parameters, &component, origin, id, state) {
                        state.accumulator = state.accumulator.fract();
                        break;
                    }
                    live_count += 1;
                    state.accumulator -= 1.0;
                }
            } else {
                // rate == 0: clear pending fractional accumulation so a future
                // re-activation does not surface an immediate spurious spawn.
                state.accumulator = 0.0;
            }

            // --- 3. Spin animation tween. Runs after emission per spec
            // ("After emission: if spin_animation.is_some() …"). When the
            // component's `spin_animation` differs from what the bridge saw
            // last frame (external mutation via billboard-emitter `setSpinRate`), reset
            // `spin_elapsed` so a new tween starts at t = 0 and a cleared
            // tween does not leak elapsed time into a later install.
            if state.last_spin_animation != component.spin_animation {
                state.spin_elapsed = 0.0;
                state.skip_next_spin_advance = component.spin_animation.is_some();
                state.last_spin_animation = component.spin_animation.clone();
            }
            if let Some(anim) = component.spin_animation.clone() {
                if !std::mem::take(&mut state.skip_next_spin_advance) {
                    state.spin_elapsed += spin_delta;
                }
                let duration = anim.duration.max(f32::EPSILON);
                let t = (state.spin_elapsed / duration).clamp(0.0, 1.0);
                let new_rate = eval_curve(&anim.rate_curve, t);
                if (component.spin_rate - new_rate).abs() > f32::EPSILON {
                    component.spin_rate = new_rate;
                    component_changed = true;
                }
                if t >= 1.0 {
                    // Tween complete: settle to last keyframe and clear.
                    if let Some(&final_rate) = anim.rate_curve.last() {
                        component.spin_rate = final_rate;
                    }
                    component.spin_animation = None;
                    state.spin_elapsed = 0.0;
                    state.last_spin_animation = None;
                    component_changed = true;
                }
            }

            if component_changed {
                // Stale-id error path is unreachable here — we just iterated
                // the live entity. Document with `expect` per project policy.
                registry
                    .set_component(id, component)
                    .expect("emitter id is live: just iterated from registry");
            }
        }

        // --- Pass 3: cleanup. Drop tracking entries for emitters that no
        // longer exist or have lost their component since last frame; an
        // undrawn emitter keeps its entry.
        self.purge_stale(registry);
    }

    /// The cleanup pass: run at the end of every update and on no-op early
    /// returns.
    fn purge_stale(&mut self, registry: &mut EntityRegistry) {
        self.states.retain(|id, _| {
            registry
                .get_component::<BillboardEmitterComponent>(*id)
                .is_ok()
        });
    }
}
