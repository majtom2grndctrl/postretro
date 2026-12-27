// What a connected client predicts of its own weapon: the switches and shots its view
// shows at the press. Its own body shows the shots too, and follows the host's record
// for the rest.
// See: context/lib/networking.md §Combat authority

use postretro_entities::components::inventory::{Inventory, QUICK_MELEE_SLOT};
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{ActivationToken, ReloadStyle, ResolutionMode};

use super::clip_links::ClipLinks;
use super::local::TickOutcome;
use super::track::KnownWeapon;
use super::{WeaponActions, archetype};
use crate::client_weapon::QueuedShot;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::AcceptedSwitch;
use crate::weapon::ClientPullPresentation;

/// What one predicted tick did with the local pawn's weapon.
#[derive(Clone, Copy, Default)]
pub(crate) struct PredictedTick<'a> {
    pub(crate) switch: Option<AcceptedSwitch>,
    /// The declaration that told the host of `switch`, if one did.
    pub(crate) declaration: Option<u32>,
    /// The pulls the tick queued.
    pub(crate) pulls: &'a [QueuedShot],
    /// The weapon in hand as quick melee started this tick, and that start.
    pub(crate) quick_start: Option<(EntityId, ActivationToken)>,
}

impl WeaponActions {
    /// Note what this connected client predicted on one tick. Runs on every one, since a
    /// frame may cover several, and never for a tick a reconcile replays.
    pub(crate) fn observe_predicted_tick(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        pawn: Option<EntityId>,
        tick_dt: f32,
        predicted: PredictedTick<'_>,
    ) {
        // The host hides a shot it shows nothing of, and so does the view.
        let shots = predicted
            .pulls
            .iter()
            .filter(|pull| pull.presentation == ClientPullPresentation::Fire)
            // A quick swing is another weapon's, not the hand's.
            .filter(|pull| pull.slot != QUICK_MELEE_SLOT);
        let cancels = shots.clone().filter(|shot| cancels_a_shell(shot));
        // A strike shows by its swing, which the weapon itself tells of.
        let shots =
            shots.filter(|pull| pull.component.effective().resolution != ResolutionMode::Melee);
        for shot in shots.clone() {
            let weapon = view_weapon(&mut self.links, registry, content, models, shot.weapon);
            self.peers.own_shots.extend(weapon.map(|weapon| weapon.key));
        }
        let links = &mut self.links;
        self.local.observe_tick(
            registry,
            pawn,
            tick_dt,
            TickOutcome {
                accepted_switch: predicted.switch,
                predicted_shots: shots.clone().count(),
                shot_weapon: shots.clone().next().map(|shot| shot.weapon),
                ends_reload: predicted.quick_start.is_some() || cancels.clone().next().is_some(),
                ..TickOutcome::default()
            },
            |weapon| view_weapon(links, registry, content, models, weapon),
            self.view.local_tracks(None),
        );
        let at = self.local.latest_tick();
        let reload = &mut self.view.host_reload;
        reload.watch(pawn);
        // The weapon the press put away, not the one last watched in hand: a refusal just
        // before the tick may have given another back.
        let left = predicted.switch.and_then(|switch| {
            let inventory = registry.get_component::<Inventory>(pawn?).ok()?;
            *inventory.wieldables.get(switch.origin)?
        });
        if let Some(weapon) = left {
            reload.cut_by_switch(weapon, predicted.declaration, at);
        }
        for shot in cancels {
            let id = shot.shot.activation.shot_id;
            let start = ActivationToken {
                start_tick: id.start_tick,
                lane: id.lane,
            };
            reload.cut_by_shot(shot.weapon, start, at);
        }
        // Quick melee ends whichever reload the host may be running, or is refused.
        if let Some((weapon, start)) = predicted.quick_start {
            reload.cut_by_shot(weapon, start, at);
        }
    }

    /// Whether the clip marks of this client's view sound a reload of `weapon` in place
    /// of the weapon's own keys, `is_loaded` knowing a key they play. Good at any point of
    /// the frame.
    pub(crate) fn view_voices_reload_of(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        weapon: EntityId,
        is_loaded: impl Fn(&str) -> bool,
    ) -> bool {
        archetype(registry, weapon).is_some_and(|weapon| {
            self.links.sync(content, models);
            self.links.view(content, models, weapon);
            self.links.views.voices_reload(weapon, is_loaded)
        })
    }
}

/// `weapon` as the view knows it, its clips there resolved. A client's own body tells a
/// predicted shot's weapon by the same key.
pub(super) fn view_weapon(
    links: &mut ClipLinks,
    registry: &EntityRegistry,
    content: &DataRegistry,
    models: &HitZoneStore,
    weapon: EntityId,
) -> Option<KnownWeapon> {
    let key = links.view(content, models, archetype(registry, weapon)?);
    Some(KnownWeapon {
        key,
        has_viewmodel: links.views.has_viewmodel(key),
    })
}

/// Whether the host ends a shell its weapon may be loading for `shot`. A magazine reload
/// refuses the shot instead. The host may run a reload this client has yet to hear of.
fn cancels_a_shell(shot: &QueuedShot) -> bool {
    let ammo = shot.component.effective().ammo;
    ammo.is_some_and(|ammo| ammo.reload_style == ReloadStyle::PerShell)
}
