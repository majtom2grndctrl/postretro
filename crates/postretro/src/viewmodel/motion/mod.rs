// Procedural first-person weapon motion: render-rate, local pawn only, never
// tick state.
// See: context/lib/movement.md §1

use postretro_entities::{EntityId, MovementEmission, WeaponEmission};

use crate::life_state_eye::LookTurn;

mod idle_drift;
mod kick;
pub(crate) mod layer;
mod look_lag;
pub(crate) mod offset;
mod quick_dip;
mod reload_dip;
pub(crate) mod signals;
mod switch_weight;
mod vault_lower;

#[cfg(test)]
mod clip_handover_tests;
#[cfg(test)]
pub(crate) mod motion_test_fixtures;

/// Where one render frame falls between ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameClock {
    /// Fixed tick length, seconds.
    pub(crate) tick_dt: f32,
    /// Ticks run since the layer last advanced.
    pub(crate) ticks: u32,
    /// Interpolation share toward the latest tick, 0..=1. A frame past that tick,
    /// drawn before the next has run, goes on to 2.
    pub(crate) alpha: f32,
    /// Time since the previous frame, seconds.
    pub(crate) frame_dt: f32,
}

/// Which actions of the weapon in hand its own clips show. The layer stands in for
/// the others alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ResolvedClips {
    pub(crate) draw: bool,
    pub(crate) put_away: bool,
    pub(crate) reload: bool,
    /// Its idle, or a strike's swing in place of it.
    pub(crate) idle: bool,
}

/// What the pawn's strikes and charges ask of the view beside their clips.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct SwingInView {
    pub(crate) quick: Option<QuickInView>,
    /// The quick-melee weapon while it charges or swings and nothing shows it: it draws no
    /// model of its own, and the weapon in hand has no clip for it.
    pub(crate) unseen: Option<QuickInView>,
    /// Strikes this frame began that no clip shows. The weapon in hand kicks for each.
    pub(crate) bare_strikes: u32,
}

/// How far the quick-melee weapon is through its swing, or through a charge ahead of one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct QuickInView {
    pub(crate) weapon: EntityId,
    /// How far along the swing is, or how full the charge, 0..=1.
    pub(crate) progress: f32,
    /// What the whole of it takes, seconds.
    pub(crate) length_s: f32,
    pub(crate) charges: bool,
    /// [`SwingInView::bare_strikes`] of its own.
    pub(crate) bare_strikes: u32,
}

/// What one frame gives the layer beside the registry and the content.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameInputs<'a> {
    /// The local pawn, if there is one.
    pub(crate) pawn: Option<EntityId>,
    /// The reload a connected client's host runs of the weapon in hand, as its view
    /// shows it. `None` on a peer that simulates its own.
    pub(crate) host_reload: Option<signals::ReloadCycle>,
    /// What the player's look alone turned the camera by.
    pub(crate) look: LookTurn,
    /// The frame's emissions, every pawn's: the ones its fire and landing
    /// sounds read.
    pub(crate) weapon_events: &'a [WeaponEmission],
    pub(crate) movement_events: &'a [MovementEmission],
    pub(crate) resolved_clips: ResolvedClips,
    pub(crate) swing: SwingInView,
    /// The presented view-feel scale, 0 under reduced motion.
    pub(crate) view_feel_scale: f32,
    pub(crate) clock: FrameClock,
}

impl FrameClock {
    /// How far behind the latest tick this frame presents, in ticks. Below 0 once
    /// it is past that tick.
    pub(crate) fn behind_ticks(&self) -> f64 {
        1.0 - f64::from(self.alpha.clamp(0.0, 2.0))
    }

    /// [`Self::behind_ticks`] in seconds.
    fn behind_s(&self) -> f32 {
        self.behind_ticks() as f32 * self.tick_dt
    }
}

#[cfg(test)]
impl FrameInputs<'_> {
    /// A frame on which nothing happens, with view feel in full.
    pub(crate) fn quiet(pawn: Option<EntityId>, clock: FrameClock) -> Self {
        Self {
            pawn,
            host_reload: None,
            look: LookTurn::default(),
            weapon_events: &[],
            movement_events: &[],
            resolved_clips: ResolvedClips::default(),
            swing: SwingInView::default(),
            view_feel_scale: 1.0,
            clock,
        }
    }
}
