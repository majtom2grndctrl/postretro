// The fades between what a track shows from one frame to the next.
// See: context/lib/entity_model.md §7b

use postretro_entities::components::mesh::{ActionBlend, ActionClip, ActionLayer};
use postretro_model::elapsed_over_ticks_ms;

use super::WeaponKey;

/// Which changes fade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FadePolicy {
    /// Every one: a body keeps its model through a weapon change.
    EveryChange,
    /// Those within one weapon. The view draws the weapon itself, so another weapon
    /// is another model and starts on its pose.
    WithinOneWeapon,
}

/// What the first-person view draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawnModel {
    /// The weapon in hand, by the count of those before it.
    Hand(u64),
    /// The quick-melee weapon, through its swings.
    Quick(WeaponKey),
}

/// What shows this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shown {
    /// The playback it is of.
    pub(super) id: u64,
    pub(super) clip: ActionClip,
    /// How long it fades in, and out where nothing follows it.
    pub(super) fade_ms: f32,
}

/// The last frame drawn.
#[derive(Debug, Clone, Copy)]
struct Drawn {
    id: Option<u64>,
    /// The pose `id` was last drawn in, or ended in since.
    clip: Option<ActionClip>,
    fade_ms: f32,
    blend: Option<ActionBlend>,
    model: DrawnModel,
    at: f64,
}

#[derive(Debug, Clone, Copy)]
struct Fade {
    from: FadeFrom,
    began: f64,
    length_ms: f32,
}

#[derive(Debug, Clone, Copy)]
enum FadeFrom {
    Pose(Option<ActionClip>),
    /// Another fade, as it was last drawn.
    Interrupted {
        tag: u64,
        previous: ActionBlend,
    },
}

impl Fade {
    fn weight(&self, at: f64, tick_dt: f32) -> f32 {
        (elapsed_over_ticks_ms(at - self.began, tick_dt) / f64::from(self.length_ms)) as f32
    }
}

#[derive(Debug, Clone)]
pub(super) struct FadingLayer {
    policy: FadePolicy,
    /// `None` until the first frame, which so fades from nothing.
    drawn: Option<Drawn>,
    fade: Option<Fade>,
}

impl FadingLayer {
    pub(super) fn new(policy: FadePolicy) -> Self {
        Self {
            policy,
            drawn: None,
            fade: None,
        }
    }

    pub(super) fn policy(&self) -> FadePolicy {
        self.policy
    }

    /// Playback `id` ended at `at`, in `pose`. The next fade leaves from there if that
    /// is what was drawn, though no frame fell on its last tick. One that ended before
    /// the last frame, which showed it going on, leaves from what that frame drew.
    pub(super) fn left_at(&mut self, id: u64, at: f64, pose: Option<ActionClip>) {
        let last = self.drawn.as_mut();
        if let Some(drawn) = last.filter(|last| last.id == Some(id) && last.at < at) {
            drawn.clip = pose.or(drawn.clip);
        }
    }

    /// Draw `shown` at `now`, which has shown since `since`. `model` names what
    /// draws it, and `fresh_tag` an interrupted fade.
    pub(super) fn draw(
        &mut self,
        shown: Option<Shown>,
        since: f64,
        model: DrawnModel,
        now: f64,
        tick_dt: f32,
        fresh_tag: impl FnOnce() -> u64,
    ) -> ActionLayer {
        let id = shown.map(|shown| shown.id);
        let last = self.drawn;
        let appeared = self.policy == FadePolicy::WithinOneWeapon
            && last.is_some_and(|last| last.model != model);
        if appeared {
            self.fade = None;
        } else if let Some(last) = last.filter(|last| last.id != id) {
            // A change learned late fades from the frame that last drew.
            let began = since.max(last.at);
            let interrupted = self
                .fade
                .filter(|fade| fade.weight(began, tick_dt) < 1.0)
                .and(last.blend);
            let length_ms = shown.map_or(last.fade_ms, |shown| shown.fade_ms);
            self.fade = (length_ms > 0.0).then(|| Fade {
                from: match interrupted {
                    Some(previous) => FadeFrom::Interrupted {
                        tag: fresh_tag(),
                        previous,
                    },
                    None => FadeFrom::Pose(last.clip),
                },
                began,
                length_ms,
            });
        }

        let clip = shown.map(|shown| shown.clip);
        self.fade.take_if(|fade| fade.weight(now, tick_dt) >= 1.0);
        let layer = match self.fade {
            None => clip.map_or_else(ActionLayer::default, ActionLayer::playing),
            Some(fade) => {
                let weight = fade.weight(now, tick_dt);
                match fade.from {
                    FadeFrom::Pose(from) => ActionLayer::fading(from, clip, weight),
                    FadeFrom::Interrupted { tag, previous } => {
                        ActionLayer::interrupting(tag, previous, clip, weight)
                    }
                }
            }
        };
        self.drawn = Some(Drawn {
            id,
            clip,
            fade_ms: shown.map_or(0.0, |shown| shown.fade_ms),
            blend: layer.blend(),
            model,
            at: now,
        });
        layer
    }
}
