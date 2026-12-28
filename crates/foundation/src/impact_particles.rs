//! Local, plain-data intake for frame-time particle bursts: a hit's, and one a
//! script names.

use std::sync::Arc;

use glam::Vec3;

/// The most bursts queued between two frame drains: a safety bound against a
/// producer gone wrong, never reached by play. The longest stalled frame runs
/// 15 fixed ticks, so nine players each landing a 32-pellet shot on every one
/// of them raise 4,320. Past it the newest are dropped, with a warning.
pub const MAX_PENDING_IMPACT_PARTICLE_REQUESTS: usize = 16_384;

/// What a hit struck, frozen where the hit was found, so a body removed before
/// the frame draws keeps its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImpactTarget {
    /// Level geometry or a mover.
    World,
    /// A body, by its descriptor's canonical name.
    Body(Arc<str>),
    /// A body this peer cannot name: one it never knew, or one that came from
    /// no descriptor.
    UnknownBody,
}

/// The mover face a hit struck, in the mover's own space, so it still names
/// that face once the mover has moved on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoverContact {
    pub mover_id: u32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// What the shot behind a hit says about it, frozen at the shot. Names are
/// interned by the entity registry, so a steady stream of hits allocates none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImpactShot {
    /// The weapon's canonical name.
    pub weapon: Option<Arc<str>>,
    /// The type the shot deals, the mod's default included.
    pub damage_type: Option<Arc<str>>,
}

/// One hit to throw particles from. Local to this peer: it has no wire form.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpactParticleRequest {
    pub point: Vec3,
    /// Away from the surface; zero or not finite where the contact has none.
    pub normal: Vec3,
    /// The unit way the shot was flying; zero where the peer does not know.
    pub direction: Vec3,
    /// Metres `point` may stand off the surface struck: a projectile's contact
    /// is its centre. Zero for a ray, and where the peer does not know.
    pub radius: f32,
    pub target: ImpactTarget,
    /// The mover struck, when `target` is the world and a mover it is.
    pub mover: Option<MoverContact>,
    pub shot: ImpactShot,
    /// The registry's fixed tick at the hit.
    pub tick: u64,
    /// This throw's place among its tick's, so two at one point differ.
    pub order: u32,
    /// Seconds from the hit to the start of the frame step that draws it:
    /// negative for a hit inside that frame, positive for one shown late.
    pub age_secs: f32,
}

/// One throw of an effect a policy or a reaction names. Local to this peer: the
/// command that asks for it is what crosses the wire.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedThrowRequest {
    /// The effect's declared name, not yet looked up.
    pub effect: Arc<str>,
    pub point: Vec3,
    /// Away from the surface; zero or not finite where there is none.
    pub normal: Vec3,
    /// The unit way a shot was flying; zero where there was none.
    pub direction: Vec3,
    /// As [`ImpactParticleRequest`]'s.
    pub tick: u64,
    pub order: u32,
    pub age_secs: f32,
}
