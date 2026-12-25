// What a connected client predicts of its own weapon: the switches and shots its view
// shows at the press, and its own body with them.
// See: context/lib/networking.md §Combat authority

use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{ActivationToken, ReloadStyle};

use super::local::{LocalTracks, TickOutcome};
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
        let left = self.local.held().map(|(weapon, _)| weapon);
        let same_pawn = self.local.pawn() == pawn;
        // The host hides a shot it shows nothing of, and so does the view.
        let shots = predicted
            .pulls
            .iter()
            .filter(|pull| pull.presentation == ClientPullPresentation::Fire);
        for shot in shots.clone() {
            if let Some(weapon) = archetype(registry, shot.weapon) {
                let weapon = self.links.view(content, models, weapon);
                self.peers.own_shots.push(weapon);
            }
        }
        let links = &mut self.links;
        self.local.observe_tick(
            registry,
            pawn,
            tick_dt,
            TickOutcome {
                accepted_switch: predicted.switch,
                predicted_shots: shots.clone().count(),
                ends_shell: shots.clone().any(cancels_a_shell),
                ..TickOutcome::default()
            },
            |weapon| Some(links.view(content, models, archetype(registry, weapon)?)),
            LocalTracks {
                body: None,
                view: &mut self.view.track,
                view_changes: &mut self.view.changes,
            },
        );
        let at = self.local.latest_tick();
        let reload = &mut self.view.host_reload;
        reload.watch(pawn);
        if let Some(weapon) = left.filter(|_| same_pawn && predicted.switch.is_some()) {
            reload.cut_by_switch(weapon, predicted.declaration, at);
        }
        for shot in shots.filter(|shot| cancels_a_shell(shot)) {
            let id = shot.shot.activation.shot_id;
            let start = ActivationToken {
                start_tick: id.start_tick,
                lane: id.lane,
            };
            reload.cut_by_shot(shot.weapon, start, at);
        }
    }

    /// Whether the clip marks of this client's view sound a reload of `weapon` in place
    /// of the weapon's own keys. Good at any point of the frame.
    pub(crate) fn view_voices_reload_of(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        weapon: EntityId,
    ) -> bool {
        archetype(registry, weapon).is_some_and(|weapon| {
            self.links.sync(content, models);
            self.links.view(content, models, weapon);
            self.links.views.voices_reload(weapon)
        })
    }
}

/// Whether the host ends a shell its weapon may be loading for `shot`. A magazine reload
/// refuses the shot instead. The host may run a reload this client has yet to hear of.
fn cancels_a_shell(shot: &QueuedShot) -> bool {
    let ammo = shot.component.effective().ammo;
    ammo.is_some_and(|ammo| ammo.reload_style == ReloadStyle::PerShell)
}
