// Every model glow, once a frame: what each instance's declaration asks for on
// its own clock, through the photosensitivity limiter, for the draws and the
// lights that follow them.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter), §9

mod clocks;
mod followed_lights;
mod known_readings;
mod shots;
mod slot_samples;
mod stage;
mod visual_heat;
mod weapon_glows;
mod weapon_state;

pub(crate) use followed_lights::FollowedLights;
pub(crate) use shots::FrameShots;
#[cfg(test)]
pub(crate) use shots::shots_of;
pub(crate) use stage::GlowStage;
pub(crate) use weapon_state::WeaponStates;

use std::collections::HashMap;
use std::sync::Arc;

use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{ComponentKind, ComponentValue, DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{GlowDescriptor, GlowLevel, UnchargedGlow, WeaponGlowDescriptor};
use postretro_model::ModelHandle;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use postretro_render_cpu::flash_clamp::ModelGlowClamp;
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_render_cpu::model_glow::{
    AUTHORED_GLOW, PresentedGlow, WeaponGlowReading, WeaponHeatReading, evaluate_glow,
    evaluate_weapon_glow,
};

use crate::netcode::{ClientReplication, ReplicatedDescriptorClass};
use crate::seam_carry::Heirs;
use clocks::GlowClocks;
use known_readings::KnownReadings;
use slot_samples::SlotSamples;
use visual_heat::VisualHeats;
use weapon_glows::{NameId, WeaponGlows, plays_overheated};

/// One glowing instance. Its clamp and its clock belong to it alone: a weapon's
/// first- and third-person copies are two instances, and an entity id carries
/// its generation, so a reused slot inherits nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GlowInstance {
    Body(EntityId),
    Mount {
        holder: EntityId,
        socket: NameId,
        weapon: NameId,
    },
    FirstPerson {
        seed: EntityId,
        weapon: NameId,
    },
}

impl GlowInstance {
    /// The instance's offset into a looping curve, as a fraction of its period.
    /// `seed_of` says by which entity an entity's is found.
    fn phase(self, seed_of: impl Fn(EntityId) -> EntityId) -> f32 {
        let mix = |id: NameId, salt: u32| id.0.wrapping_add(1).wrapping_mul(salt);
        let seed = match self {
            Self::Body(id) => seed_of(id).to_raw(),
            Self::Mount {
                holder,
                socket,
                weapon,
            } => seed_of(holder).to_raw() ^ mix(socket, 0x9e37_79b1) ^ mix(weapon, 0x85eb_ca77),
            Self::FirstPerson { seed, weapon } => seed_of(seed).to_raw() ^ mix(weapon, 0xc2b2_ae3d),
        };
        postretro_model::sample_params::instance_phase(seed, 1.0)
    }

    /// The same glow on the entity that stands in for its own past a seam.
    fn passed_to(self, heirs: &Heirs) -> Option<Self> {
        Some(match self {
            Self::Body(id) => Self::Body(heirs.of(id)?),
            Self::Mount {
                holder,
                socket,
                weapon,
            } => Self::Mount {
                holder: heirs.of(holder)?,
                socket,
                weapon,
            },
            Self::FirstPerson { seed, weapon } => Self::FirstPerson {
                seed: heirs.of(seed)?,
                weapon,
            },
        })
    }
}

/// A weapon the local pawn shows in first person.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FirstPersonWeapon<'a> {
    pub(crate) pawn: EntityId,
    /// The entity the drawn model is seeded by (`DrawnViewmodel::seed`).
    pub(crate) seed: EntityId,
    pub(crate) weapon: &'a str,
    pub(crate) model: &'a str,
}

/// What one frame's glows resolve from.
pub(crate) struct GlowFrame<'a> {
    pub(crate) registry: &'a EntityRegistry,
    pub(crate) content: &'a DataRegistry,
    pub(crate) weapons: &'a WeaponStates<'a>,
    pub(crate) shots: FrameShots<'a>,
    /// On a connected client, what names its display copies.
    pub(crate) replication: Option<&'a ClientReplication>,
    /// The weapon in hand, and the quick-melee weapon while that is drawn beside it.
    pub(crate) first_person: [Option<FirstPersonWeapon<'a>>; 2],
    /// The clock poses sample, with this frame's pending stamps resolved.
    pub(crate) anim_time: f64,
    /// The ghosts' limiter input; `None` for a capture.
    pub(crate) limiter: Option<&'a LimiterFrameUniform>,
    /// `Renderer::skinned_model_glow_source`.
    pub(crate) source_of: &'a dyn Fn(&ModelHandle) -> Option<EmissiveFlashSource>,
}

/// A model some instance declares a glow on, by path.
#[derive(Clone)]
struct GlowingModel {
    handle: ModelHandle,
    /// Reported as declaring a glow its materials cannot show.
    warned: bool,
}

/// The frame's glows, limited. An instance absent here declares none and draws
/// as authored.
#[derive(Clone, Default)]
pub(crate) struct ModelGlow {
    weapons: WeaponGlows,
    clocks: GlowClocks,
    readings: KnownReadings,
    slots: SlotSamples,
    heats: VisualHeats,
    clamp: ModelGlowClamp<GlowInstance>,
    models: HashMap<String, GlowingModel>,
    bodies: HashMap<EntityId, PresentedGlow>,
    /// By holder and index into its attachments.
    mounts: HashMap<(EntityId, usize), PresentedGlow>,
    /// By the entity each weapon's model is seeded by.
    first_person: HashMap<EntityId, PresentedGlow>,
    /// The strength each following light multiplies its intensity by.
    followed: HashMap<EntityId, f32>,
}

impl ModelGlow {
    /// Forget the level: its instances, their history, and which models were
    /// reported.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Forget the level but for what `heirs` stand in for, whose glows go on:
    /// their heat, their clocks and what the limiter has shown of them. The next
    /// [`Self::resolve`] presents them.
    pub(crate) fn pass_to(&mut self, heirs: &Heirs) {
        self.models.clear();
        self.clocks.pass_to(heirs);
        self.readings.pass_to(heirs);
        self.heats.pass_to(heirs);
        self.clamp.rename(|instance| instance.passed_to(heirs));
    }

    /// Leave `holder` a weapon warm from a shot at `now`, as if it had fired one.
    #[cfg(test)]
    pub(crate) fn warm_by_hand(&mut self, holder: EntityId, now: f64) {
        let tuning = postretro_foundation::VisualHeat {
            heat_per_shot: 1.0,
            hot_at: 4.0,
            cool_delay_ms: 0.0,
            cool_per_second: 0.1,
            easing: postretro_foundation::PresentationEasing::Linear,
        };
        let weapon = self.weapons.names.id("by hand");
        self.heats.fire((holder, weapon), tuning, now);
    }

    /// Who holds a weapon that has fired.
    #[cfg(test)]
    pub(crate) fn warm_holders(&self) -> Vec<EntityId> {
        self.heats.holders().collect()
    }

    /// The glow `entity`'s own model draws this frame.
    pub(crate) fn body(&self, entity: EntityId) -> Option<PresentedGlow> {
        self.bodies.get(&entity).copied()
    }

    /// The glow the model at `index` of `holder`'s attachments draws.
    pub(crate) fn mount(&self, holder: EntityId, index: usize) -> Option<PresentedGlow> {
        self.mounts.get(&(holder, index)).copied()
    }

    /// The glow the first-person weapon seeded by `seed` draws.
    pub(crate) fn first_person(&self, seed: EntityId) -> Option<PresentedGlow> {
        self.first_person.get(&seed).copied()
    }

    /// The strengths following lights take, by entity.
    pub(crate) fn followed(&self) -> &HashMap<EntityId, f32> {
        &self.followed
    }

    /// Resolve and limit every declared glow, drawn or not. Runs once a frame,
    /// after animation stamps resolve and before the light bridge packs. Settle
    /// the frame with [`Self::finish_presentation`].
    pub(crate) fn resolve(&mut self, frame: &GlowFrame<'_>) {
        self.weapons.sync(frame.content);
        self.bodies.clear();
        self.mounts.clear();
        self.first_person.clear();
        self.followed.clear();
        self.clocks.begin_frame(frame.anim_time);
        self.clamp.begin_frame(frame.limiter);

        self.warm_fired_weapons(frame);
        self.observe_carried_latches(frame);
        for (id, value) in frame.registry.iter_with_kind(ComponentKind::Mesh) {
            let ComponentValue::Mesh(mesh) = value else {
                continue;
            };
            if let Some(asked) = self.body_level(frame, id, mesh) {
                let source = self.source_of(frame, &mesh.model);
                let instance = GlowInstance::Body(id);
                let follows = frame
                    .registry
                    .get_component::<LightComponent>(id)
                    .is_ok_and(|light| light.follow_glow);
                let presented = if follows {
                    let brightest = brightest_declared(mesh);
                    let presented = self
                        .clamp
                        .present_followed(instance, source, asked, brightest);
                    self.followed.insert(id, presented.strength());
                    presented
                } else {
                    self.clamp.present(instance, source, asked)
                };
                self.bodies.insert(id, presented);
            }
            for (index, attachment) in mesh.attachments.iter().enumerate() {
                let Some(name) = attachment.weapon.as_deref() else {
                    continue;
                };
                let Some((weapon, glow)) = self.weapons.get(name) else {
                    continue;
                };
                let instance = GlowInstance::Mount {
                    holder: id,
                    socket: self.weapons.names.id(&attachment.socket),
                    weapon,
                };
                let reading = self.reading(frame, id, weapon, name, &glow);
                let presented = self.held_weapon(
                    frame,
                    instance,
                    id,
                    weapon,
                    &glow,
                    reading,
                    &attachment.model,
                );
                self.mounts.insert((id, index), presented);
            }
        }
        for held in frame.first_person.into_iter().flatten() {
            let Some((weapon, glow)) = self.weapons.get(held.weapon) else {
                continue;
            };
            let instance = GlowInstance::FirstPerson {
                seed: held.seed,
                weapon,
            };
            let reading = self.reading(frame, held.pawn, weapon, held.weapon, &glow);
            let presented = self.held_weapon(
                frame, instance, held.pawn, weapon, &glow, reading, held.model,
            );
            self.first_person.insert(held.seed, presented);
        }

        self.clamp.end_frame();
        self.clocks.end_frame();
        self.readings.end_frame(frame.registry);
        self.heats.end_frame(frame.registry);
    }

    /// Settle this frame's limiter once the renderer knows whether the frame
    /// presented: one that did not leaves every clamp where the frame began and
    /// carries its time into the next.
    pub(crate) fn finish_presentation(&mut self, presented: bool) {
        self.clamp.finish_presentation(presented);
    }

    /// What `id`'s own model asks for; `None` where it never declares a glow.
    fn body_level(
        &mut self,
        frame: &GlowFrame<'_>,
        id: EntityId,
        mesh: &MeshComponent,
    ) -> Option<GlowLevel> {
        let animation = mesh
            .animation
            .as_ref()
            .filter(|animation| animation.declares_glow);
        // A finite `mesh.glow` runs from the spawn, whatever state is current.
        let clock = |clocks: &mut GlowClocks| {
            let instance = GlowInstance::Body(id);
            clocks.since_seen(instance)
        };
        let mesh_glow = mesh
            .glow
            .as_ref()
            .map(|glow| evaluate_glow(glow, clock(&mut self.clocks)));
        let state_glow = animation.and_then(|animation| {
            let glow = animation
                .states
                .get(&animation.current_state)?
                .glow
                .as_ref()?;
            Some(evaluate_glow(
                glow,
                self.clocks.since_entered(id, animation),
            ))
        });
        state_glow
            .or(mesh_glow)
            .or_else(|| {
                let glow = self.world_weapon_glow(frame, id)?;
                Some(evaluate_weapon_glow(
                    &glow,
                    WeaponGlowReading::default(),
                    clock(&mut self.clocks),
                ))
            })
            // A glow declared by another state: present this one too, so the
            // limiter sees the change between them.
            .or_else(|| animation.map(|_| AUTHORED_GLOW))
    }

    /// The `weapon.glow` of a weapon lying in the world. Provenance names an
    /// entity this machine owns, the replicated class a client's display copy,
    /// which carries no provenance. A pawn is not a weapon, and a projectile's
    /// name is that of the weapon that fired it.
    fn world_weapon_glow(
        &self,
        frame: &GlowFrame<'_>,
        id: EntityId,
    ) -> Option<Arc<WeaponGlowDescriptor>> {
        if self.weapons.is_empty() {
            return None;
        }
        let name = match frame.registry.get_component::<DescriptorProvenance>(id) {
            Ok(provenance) => match provenance.spawn_path {
                DescriptorSpawnPath::MapPlacement
                | DescriptorSpawnPath::RuntimeSpawn
                | DescriptorSpawnPath::DefaultWeapon => provenance.canonical_name.as_str(),
                DescriptorSpawnPath::PlayerSpawn
                | DescriptorSpawnPath::NetworkSlot
                | DescriptorSpawnPath::ProjectilePresentation => return None,
            },
            Err(_) => match frame.replication?.remote_class_of(id)? {
                ReplicatedDescriptorClass::Descriptor(name) => name,
                ReplicatedDescriptorClass::Pawn(_) | ReplicatedDescriptorClass::Projectile(_) => {
                    return None;
                }
            },
        };
        self.weapons.get(name).map(|(_, glow)| glow)
    }

    /// What `holder`'s weapon is doing, as far as this machine knows.
    fn reading(
        &mut self,
        frame: &GlowFrame<'_>,
        holder: EntityId,
        weapon: NameId,
        name: &str,
        glow: &WeaponGlowDescriptor,
    ) -> WeaponGlowReading {
        let answer = frame.weapons.answer(holder, name);
        // Visual heat is this machine's own, whatever resource a host tunes the
        // weapon to run.
        if let UnchargedGlow::ByVisualHeat { visual_heat, .. } = &glow.uncharged {
            let fraction = self
                .heats
                .share_of_hot((holder, weapon), *visual_heat, frame.anim_time);
            return WeaponGlowReading {
                heat: Some(WeaponHeatReading {
                    fraction,
                    overheated: false,
                }),
                charge: answer.charge,
                ammo: None,
            };
        }
        self.readings.settle((holder, weapon), answer)
    }

    /// Limit one copy of the weapon `holder` carries.
    #[allow(clippy::too_many_arguments)]
    fn held_weapon(
        &mut self,
        frame: &GlowFrame<'_>,
        instance: GlowInstance,
        holder: EntityId,
        weapon: NameId,
        glow: &WeaponGlowDescriptor,
        reading: WeaponGlowReading,
        model: &str,
    ) -> PresentedGlow {
        let spawned = self.clocks.since_seen(instance);
        let latched = self
            .clocks
            .since_latched((holder, weapon), latch_shown(glow, reading));
        let asked = evaluate_weapon_glow(glow, reading, latched.unwrap_or(spawned));
        let source = self.source_of(frame, model);
        self.clamp.present(instance, source, asked)
    }

    /// Heat each weapon that fired this frame and shows visual heat, drawn or
    /// not.
    fn warm_fired_weapons(&mut self, frame: &GlowFrame<'_>) {
        let Self { weapons, heats, .. } = self;
        frame.shots.each(|holder, name| {
            if let Some((weapon, glow)) = weapons.get(name)
                && let UnchargedGlow::ByVisualHeat { visual_heat, .. } = &glow.uncharged
            {
                heats.fire((holder, weapon), *visual_heat, frame.anim_time);
            }
        });
    }

    /// Follow the overheat latch of every weapon a pawn or NPC carries, so one
    /// that overheats and is put away, mounted or not, resumes its glow where
    /// the latch has it.
    fn observe_carried_latches(&mut self, frame: &GlowFrame<'_>) {
        if !self.weapons.any_overheated() {
            return;
        }
        for (pawn, value) in frame.registry.iter_with_kind(ComponentKind::Inventory) {
            let ComponentValue::Inventory(inventory) = value else {
                continue;
            };
            let wieldables = &inventory.wieldables;
            for &id in wieldables.iter().flatten() {
                let Ok(component) = frame.registry.get_component::<WeaponComponent>(id) else {
                    continue;
                };
                self.observe_latch(frame, pawn, &component.descriptor_identity);
            }
        }
        for (npc, _) in frame.registry.iter_with_kind(ComponentKind::Mesh) {
            let Some(equipment) = frame.registry.npc_equipment(npc) else {
                continue;
            };
            for name in &equipment.items().carried_weapons {
                self.observe_latch(frame, npc, name);
            }
        }
    }

    fn observe_latch(&mut self, frame: &GlowFrame<'_>, holder: EntityId, name: &str) {
        if let Some((weapon, glow)) = self.weapons.get(name)
            && plays_overheated(&glow)
        {
            let shown = latch_shown(&glow, self.reading(frame, holder, weapon, name, &glow));
            self.clocks.since_latched((holder, weapon), shown);
        }
    }

    /// What the limiter judges `model` by. Reports a loaded model with no
    /// glowing material, once a level.
    fn source_of(&mut self, frame: &GlowFrame<'_>, model: &str) -> EmissiveFlashSource {
        if !self.models.contains_key(model) {
            self.models.insert(
                model.to_owned(),
                GlowingModel {
                    handle: ModelHandle::from(model),
                    warned: false,
                },
            );
        }
        let entry = self.models.get_mut(model).expect("inserted above");
        // Not loaded yet: it draws nothing, and may still glow once it does.
        let Some(source) = (frame.source_of)(&entry.handle) else {
            return EmissiveFlashSource::DARK;
        };
        if source.is_dark() && !entry.warned {
            entry.warned = true;
            log::warn!(
                "[ModelGlow] `{model}` declares a glow but none of its materials glow, so it \
                 shows nothing; give a material an `_e` map and `extras.emissive`, or, if one \
                 has both, check that its baked textures loaded"
            );
        }
        source
    }
}

/// The greatest strength `mesh` declares, over its own glow and its states'.
fn brightest_declared(mesh: &MeshComponent) -> f32 {
    let states = mesh
        .animation
        .iter()
        .flat_map(|animation| animation.states.values())
        .filter_map(|state| state.glow.as_ref());
    mesh.glow
        .iter()
        .chain(states)
        .map(GlowDescriptor::brightest)
        .fold(0.0, f32::max)
}

/// Whether `glow` plays its `overheated` glow.
fn latch_shown(glow: &WeaponGlowDescriptor, reading: WeaponGlowReading) -> bool {
    plays_overheated(glow) && reading.heat.is_some_and(|heat| heat.overheated)
}

#[cfg(test)]
mod dev_content_tests;
#[cfg(test)]
mod glow_test_fixtures;
#[cfg(test)]
mod limiter_tests;
#[cfg(test)]
mod model_glow_by_ammo_tests;
#[cfg(test)]
mod nested_charge_tests;
#[cfg(test)]
mod plasma_tests;
#[cfg(test)]
#[path = "model_glow_tests.rs"]
mod tests;
#[cfg(test)]
mod visual_heat_tests;
