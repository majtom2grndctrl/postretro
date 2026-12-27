// The first-person weapon's clip for this frame, and what that clip's events ask for.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::{DataRegistry, Emitter, EntityId, EntityRegistry, WeaponEmission};

use super::client::{PredictedTick, view_key};
use super::clip_links::ClipLinks;
use super::host_reload::{HostReload, HostView, ViewChanges};
use super::local::{LocalTracks, LocalWeapon};
use super::track::{ActionTrack, FadePolicy, WeaponKey};
use super::view_links::ViewMark;
use super::{TickOutcome, WeaponActions};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sound_events::is_reload_cue;
use crate::viewmodel::motion::signals::ReloadCycle;
use crate::viewmodel::motion::{FrameClock, ResolvedClips};

/// What the local pawn sees of its own weapon. Everything from `pawn` on is for one
/// frame.
#[derive(Clone, Debug)]
pub(super) struct WeaponView {
    pub(super) track: ActionTrack,
    /// What the local weapon told the track since the last frame.
    pub(super) changes: ViewChanges,
    /// On a connected client, the reload its host runs.
    pub(super) host_reload: HostReload,
    pawn: Option<EntityId>,
    held: Option<(EntityId, WeaponKey)>,
    layer: ActionLayer,
    resolved: ResolvedClips,
    /// The clip events passed, in order.
    passed: Vec<ViewMark>,
}

impl Default for WeaponView {
    fn default() -> Self {
        Self {
            // Another weapon comes up from out of view, on its own pose.
            track: ActionTrack::new(FadePolicy::WithinOneWeapon),
            changes: ViewChanges::default(),
            host_reload: HostReload::default(),
            pawn: None,
            held: None,
            layer: ActionLayer::default(),
            resolved: ResolvedClips::default(),
            passed: Vec::new(),
        }
    }
}

impl WeaponView {
    /// Show and ask for nothing. The next weapon seen starts afresh.
    pub(super) fn reset(&mut self) {
        self.track.reset();
        self.changes = ViewChanges::default();
        self.host_reload = HostReload::default();
        self.pawn = None;
        self.held = None;
        self.layer = ActionLayer::default();
        self.resolved = ResolvedClips::default();
        self.passed.clear();
    }

    /// What shows the local pawn's weapon: this view, and `body` where the pawn's own
    /// weapon machine moves it.
    pub(super) fn local_tracks<'a>(
        &'a mut self,
        body: Option<&'a mut ActionTrack>,
    ) -> LocalTracks<'a> {
        LocalTracks {
            body,
            view: &mut self.track,
            view_changes: &mut self.changes,
        }
    }

    fn evaluate(&mut self, links: &ClipLinks, local: &LocalWeapon, clock: FrameClock) {
        let views = &links.views;
        self.pawn = local.pawn();
        self.held = local.held();
        self.resolved = match self.held {
            Some((_, weapon)) => views.resolved(weapon),
            None => ResolvedClips::default(),
        };
        self.passed.clear();
        self.layer = self.track.evaluate(
            local.presented(clock),
            clock.tick_dt,
            |weapon, action| views.entry(weapon, action),
            |fired| self.passed.extend(views.mark(fired)),
        );
    }

    /// What `does` finds for each event passed, beside the pawn it passed for.
    fn asked<'a>(
        &'a self,
        does: impl Fn(ViewMark) -> Option<&'a str> + 'a,
    ) -> impl Iterator<Item = (EntityId, &'a str)> {
        let passed = self.passed.iter();
        passed.filter_map(move |&mark| Some((self.pawn?, does(mark)?)))
    }
}

impl WeaponActions {
    /// Move the first-person weapon to the frame `clock` presents. Runs once a frame,
    /// drawn or not, after its ticks: ahead of the sounds, and of the motion layer,
    /// which stands in only for what no clip shows.
    ///
    /// `pawn` is the local one, and `host` is given on a connected client, whose reloads
    /// its host runs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn present_view(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        models: &HitZoneStore,
        pawn: Option<EntityId>,
        host: Option<HostView<'_>>,
        clock: FrameClock,
    ) {
        self.links.sync(content, models);
        self.hold_clock.advance(clock);
        if self.local.pawn() != pawn {
            // Drawn before its first tick: what it holds shows at once all the same.
            let dt = clock.tick_dt;
            if host.is_some() {
                let nothing = PredictedTick::default();
                self.observe_predicted_tick(registry, content, models, pawn, dt, nothing);
            } else {
                let nothing = TickOutcome::default();
                self.observe_tick(registry, content, models, pawn, dt, nothing);
            }
        }
        if let Some(host) = host {
            let links = &mut self.links;
            self.local.observe_between_ticks(
                registry,
                clock,
                |weapon| view_key(links, registry, content, models, weapon),
                self.view.local_tracks(None),
            );
            let changes = std::mem::take(&mut self.view.changes);
            let (track, local) = (&mut self.view.track, &self.local);
            self.view
                .host_reload
                .follow(track, local, changes, registry, &host, clock);
        }
        self.view.evaluate(&self.links, &self.local, clock);
    }

    /// The host's reload of this client's weapon as the view shows it this frame, with a
    /// clip or without. `None` on any other peer.
    pub(crate) fn host_reload(&self) -> Option<ReloadCycle> {
        self.view.host_reload.cycle()
    }

    /// What `weapon`'s viewmodel draws over its rest pose this frame. Nothing for any
    /// but the local pawn's weapon in hand.
    pub(crate) fn view_layer(&self, weapon: EntityId) -> ActionLayer {
        match self.view.held {
            Some((held, _)) if held == weapon => self.view.layer,
            _ => ActionLayer::default(),
        }
    }

    /// Which actions of the weapon in hand its own clips show in the view.
    pub(crate) fn view_clips(&self) -> ResolvedClips {
        self.view.resolved
    }

    /// The sound keys this frame's view events play, each at the pawn beside it.
    pub(crate) fn view_sounds(&self) -> impl Iterator<Item = (EntityId, &str)> {
        self.view.asked(move |mark| self.links.views.sound(mark))
    }

    /// The reactions this frame's view events name, in order, each beside its pawn.
    pub(crate) fn view_emits(&self) -> impl Iterator<Item = (EntityId, &str)> {
        self.view.asked(move |mark| self.links.views.emits(mark))
    }

    /// Whether the clip marks of the local view sound the reload `emission` tells of,
    /// in place of the weapon's own key. A mark whose key `is_loaded` does not know
    /// sounds nothing.
    pub(crate) fn view_voices(
        &self,
        emission: &WeaponEmission,
        is_loaded: impl Fn(&str) -> bool,
    ) -> bool {
        let ours =
            matches!(emission.emitter, Emitter::Entity { id, .. } if Some(id) == self.view.pawn);
        ours && is_reload_cue(emission.address)
            && (emission.weapon.as_deref())
                .is_some_and(|weapon| self.links.views.voices_reload(weapon, is_loaded))
    }
}
