//! The local player's body past a swap: its movement's timers and counts go on, and
//! what it is drawn doing. One that was dead or down keeps none of them.

use postretro_collision::EnvironmentView;
use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::is_quiescent;
use postretro_entities::data_registry::DataRegistry;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{PlayerMovementComponent, SeamlessMapping, UNDECLARED_LIFE_STATE};
use postretro_physics::movement::swap_carry::{carry_through_swap, immersion_at};

use super::animation::CarriedAnimation;
use super::{SwapCarry, give};
use crate::App;
use crate::scripting_systems::mesh_anim::MeshClipTables;

/// A pawn's body as it was in the level left.
#[derive(Debug, Clone)]
pub(super) struct CarriedBody {
    movement: PlayerMovementComponent,
    /// When its defense layers were last hit, which their recharge waits from.
    last_hit_tick: Option<u64>,
    /// `None` for a class with no animated model.
    animation: Option<CarriedAnimation>,
    /// How the level entered lies from the one left.
    mapping: Option<SeamlessMapping>,
}

impl CarriedBody {
    fn of(registry: &EntityRegistry, mapping: Option<SeamlessMapping>) -> Option<Self> {
        let pawn = registry.local_player_pawn()?;
        let layers = registry.get_component::<DefenseLayersComponent>(pawn).ok();
        Some(Self {
            movement: registry
                .get_component::<PlayerMovementComponent>(pawn)
                .ok()?
                .clone(),
            last_hit_tick: layers.and_then(|layers| layers.last_hit_tick),
            animation: CarriedAnimation::of(registry, pawn),
            mapping,
        })
    }

    /// `heir` goes on with it, `at_seam` or at a player start.
    fn hand_to(
        &self,
        heir: EntityId,
        at_seam: bool,
        registry: &mut EntityRegistry,
        environment: EnvironmentView<'_>,
        tables: &MeshClipTables,
    ) {
        if let Some(animation) = &self.animation {
            animation.hand_to(heir, registry, tables);
        }
        if let Ok(mut layers) = registry
            .get_component::<DefenseLayersComponent>(heir)
            .cloned()
        {
            layers.last_hit_tick = self.last_hit_tick;
            give(registry, heir, layers);
        }
        let Ok(mut movement) = registry
            .get_component::<PlayerMovementComponent>(heir)
            .cloned()
        else {
            return;
        };
        let through = self.mapping.as_ref().filter(|_| at_seam);
        carry_through_swap(&self.movement, &mut movement, through);
        if through.is_some()
            && let Ok(transform) = registry.get_component::<Transform>(heir)
        {
            let immersion = immersion_at(&movement, environment, transform.position);
            give(registry, heir, immersion);
        }
        give(registry, heir, movement);
    }
}

/// Whether the local player is not on their feet: with no health, or in another
/// life state than the one the next level starts them in.
fn is_down(registry: &EntityRegistry, data: &DataRegistry) -> bool {
    let Some(pawn) = registry.local_player_pawn() else {
        return false;
    };
    if is_quiescent(registry, pawn) {
        return true;
    }
    let Ok(movement) = registry.get_component::<PlayerMovementComponent>(pawn) else {
        return false;
    };
    let class = registry.get_component::<DescriptorProvenance>(pawn).ok();
    let class = class.and_then(|class| {
        let name = Some(class.canonical_name.as_str());
        let mut classes = data.entities.iter();
        classes.find(|entity| entity.canonical_name.as_deref() == name)
    });
    let states = class.and_then(|class| class.life_states.as_ref());
    movement.life_state != UNDECLARED_LIFE_STATE
        && states.is_some_and(|states| states.initial_state().0 != movement.life_state)
}

impl App {
    /// Before anything of the level goes: whether its local player is on their feet.
    pub(crate) fn note_player_down(&mut self) {
        let down = self.session.as_ref().is_some_and(|session| {
            let ctx = &session.scripting.script_ctx;
            is_down(&ctx.registry.borrow(), &ctx.data_registry.borrow())
        });
        if let Some(carry) = self.swap_carry() {
            carry.player_down = down;
        }
    }

    /// Whether the crossing under way takes the local player from a level they were
    /// dead or down in.
    pub(crate) fn swaps_with_player_down(&self) -> bool {
        let crossing = self.seam_crossing.as_ref();
        crossing.is_some_and(|crossing| crossing.swap.player_down)
    }

    /// Before the local pawn goes: what its movement counts, and when it was hit.
    pub(crate) fn put_body_by(&mut self, seam: &str) {
        let mapping = self.mapping_through(seam);
        if let (Some(crossing), Some(session)) =
            (self.seam_crossing.as_mut(), self.session.as_ref())
        {
            let registry = session.scripting.script_ctx.registry.borrow();
            crossing.swap.body = CarriedBody::of(&registry, mapping);
        }
    }

    /// The local pawn stands where it enters the level, `at_seam` or at a player
    /// start: its movement goes on from there.
    pub(crate) fn hand_over_body(&mut self, carry: &SwapCarry, at_seam: bool) {
        let (Some(body), Some(session)) = (carry.body.as_ref(), self.session.as_ref()) else {
            return;
        };
        let ctx = &session.scripting.script_ctx;
        let environment = EnvironmentView::new(
            ctx.gravity.get(),
            &self.environment_volumes,
            self.environment_fluids.viscosities(),
        );
        let mut registry = ctx.registry.borrow_mut();
        if let Some(heir) = registry.local_player_pawn() {
            let tables = &session.mesh_clip_tables;
            body.hand_to(heir, at_seam, &mut registry, environment, tables);
        }
    }
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
