// The first-person weapon's clip for this frame, and what that clip's events ask for.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_entities::components::mesh::ActionLayer;
use postretro_entities::{DataRegistry, Emitter, EntityId, WeaponEmission};

use super::WeaponActions;
use super::clip_links::ClipLinks;
use super::local::LocalWeapon;
use super::track::{ActionTrack, FadePolicy, WeaponKey};
use super::view_links::ViewMark;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sound_events::is_reload_cue;
use crate::viewmodel::motion::{FrameClock, ResolvedClips};

/// Whether this peer's first-person weapon plays its clips.
///
/// A connected client runs no reload of its own, and its view does not follow the one
/// its host runs. So it rests its viewmodel, and keeps the motion layer's stand-ins
/// and the weapon's reload keys.
fn plays_view_clips(connected_client: bool) -> bool {
    !connected_client
}

/// What the local pawn sees of its own weapon. Everything here is for one frame but
/// the track.
#[derive(Debug)]
pub(super) struct WeaponView {
    pub(super) track: ActionTrack,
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
        self.pawn = None;
        self.held = None;
        self.layer = ActionLayer::default();
        self.resolved = ResolvedClips::default();
        self.passed.clear();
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
    pub(crate) fn present_view(
        &mut self,
        content: &DataRegistry,
        models: &HitZoneStore,
        connected_client: bool,
        clock: FrameClock,
    ) {
        self.links.sync(content, models);
        self.hold_clock.advance(clock);
        if plays_view_clips(connected_client) {
            self.view.evaluate(&self.links, &self.local, clock);
        } else {
            self.view.reset();
        }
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
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn view_emits(&self) -> impl Iterator<Item = (EntityId, &str)> {
        self.view.asked(move |mark| self.links.views.emits(mark))
    }

    /// Whether the clip marks of the local view sound the reload `emission` tells of,
    /// in place of the weapon's own key.
    pub(crate) fn view_voices(&self, emission: &WeaponEmission) -> bool {
        let ours =
            matches!(emission.emitter, Emitter::Entity { id, .. } if Some(id) == self.view.pawn);
        ours && is_reload_cue(emission.address)
            && (emission.weapon.as_deref())
                .is_some_and(|weapon| self.links.views.voices_reload(weapon))
    }
}
