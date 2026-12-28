// Where and when a gameplay event happened: emitter identity, contact data and
// the event's moment, for presentation. Sound anchors and a reaction's `at`
// resolve from this; the simulation never names an audio type.
// See: context/lib/audio.md §4 · context/lib/scripting.md §12

use std::borrow::Cow;
use std::sync::Arc;

use glam::Vec3;

use crate::data_descriptors::BehaviorGraphDescriptor;
use crate::registry::{EntityId, EntityRegistry};

/// Wire spelling of `on.emitter` as the `at` of `playSound` and
/// `spawnParticles`. The only anchor token a reaction may name; it resolves
/// against the firing source's emitter.
pub const EMITTER_AT_TOKEN: &str = "@emitter";

/// The emitter of one named gameplay event.
#[derive(Debug, Clone, PartialEq)]
pub enum Emitter {
    /// An entity. `origin` is its transform position when the event fired, so
    /// an emitter removed before presentation resolves still has a position.
    Entity { id: EntityId, origin: Vec3 },
    /// Every contact of one activation on one tick.
    Contacts(Vec<ImpactContact>),
}

/// When a named gameplay event happened. Its reactions run once a frame's ticks
/// are done, and this is what keeps a throw of theirs alike at any frame rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventMoment {
    /// The registry's fixed tick at the event.
    pub tick: u64,
    /// Seconds from the event to the start of the frame step that draws it:
    /// negative inside that frame, positive for one shown late.
    pub age_secs: f32,
}

/// Where a particle throw named by a script goes.
#[derive(Debug, Clone, PartialEq)]
pub enum ThrowSite {
    /// Where the event a reaction answers happened: at an entity's origin, or
    /// once at each contact. No `moment` reads as now.
    Event {
        emitter: Emitter,
        moment: Option<EventMoment>,
    },
    /// One point, now. `normal` leads away from the surface there and
    /// `direction` the way the shot flew; each is zero where there is none.
    Point {
        point: Vec3,
        normal: Vec3,
        direction: Vec3,
    },
}

/// One weapon contact: where it landed, the surface normal there, what it hit
/// and which way the shot was flying.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpactContact {
    pub point: Vec3,
    pub normal: Vec3,
    pub hit: ContactHit,
    /// The struck body's canonical name, frozen while the producer could read
    /// it, so a body removed before the contact presents keeps its name. `None`
    /// on the world, and on a body the producer cannot name.
    pub body: Option<Arc<str>>,
    /// The unit way the shot was flying; zero where the producer does not know.
    pub direction: Vec3,
    /// Metres `point` may stand off the surface struck: a projectile's contact
    /// is its centre. Zero for a ray, and where the producer does not know.
    pub radius: f32,
}

/// What an impact contact struck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactHit {
    Entity(EntityId),
    /// A body with no entity on this machine, by its network id: one already
    /// removed here, or one this machine never knew.
    AbsentBody(u32),
    World,
}

impl ImpactContact {
    /// A contact on `target`, or on world geometry when `target` is `None`.
    /// A ray's, naming no body and no direction yet: see [`freeze_contacts`].
    pub fn new(point: Vec3, normal: Vec3, target: Option<EntityId>) -> Self {
        Self {
            point,
            normal,
            hit: target.map_or(ContactHit::World, ContactHit::Entity),
            body: None,
            direction: Vec3::ZERO,
            radius: 0.0,
        }
    }
}

/// The unit way a shot that left `origin` was flying at `point`; zero where
/// the two say none.
pub fn shot_direction(origin: Vec3, point: Vec3) -> Vec3 {
    (point - origin).normalize_or_zero()
}

/// Freeze, on contacts just found, the name of each struck body and the way the
/// shot from `origin` reached each. Runs before the contacts' damage or policy,
/// either of which may change or remove what was struck.
pub fn freeze_contacts(
    registry: &mut EntityRegistry,
    contacts: &mut [ImpactContact],
    origin: Option<Vec3>,
) {
    for contact in contacts {
        if let ContactHit::Entity(id) = contact.hit {
            contact.body = registry.body_name(id);
        }
        if let Some(origin) = origin {
            contact.direction = shot_direction(origin, contact.point);
        }
    }
}

// Named gameplay events paired with their emitters. The simulation hands these
// to the app drain, which fires each address. Weapon fire/impact cues use captured
// effective sound keys; other cues resolve through the carried descriptor identity.

/// A player-movement event (`landed`, `jumped`, state edges) on its pawn.
#[derive(Debug, Clone, PartialEq)]
pub struct MovementEmission {
    pub address: &'static str,
    pub emitter: Emitter,
    /// The fluid a swim edge (`swim_started` / `swim_ended`) entered or left,
    /// as an index into the active fluid table; `None` on every other address.
    /// Stamped at the tick, so the drain resolves the fluid's sounds after the
    /// pawn is dry.
    pub fluid: Option<u16>,
}

/// A weapon event: fire, dry fire, spawn, impact, or a reload outcome. `weapon`
/// is the canonical name of the weapon descriptor the event came from, whoever
/// wielded it.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponEmission {
    pub sounds: Option<std::sync::Arc<postretro_foundation::ActivationSounds>>,
    pub action: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
    pub shot_id: Option<postretro_foundation::ShotId>,
    pub address: &'static str,
    pub emitter: Emitter,
    pub weapon: Option<String>,
    /// On an impact whose `shot_id` still names its pawn as this machine does,
    /// the entity that swung or fired. `None` on an impact whose id already
    /// names a network pawn, and where the emitter is the shooter.
    pub shooter: Option<EntityId>,
    /// The type the shot deals, the mod's default included, frozen at the
    /// shot. `None` on an event that is no shot.
    pub damage_type: Option<Arc<str>>,
    /// Where the shot's contacts were reached from, on an `impact` whose
    /// producer knows it.
    pub origin: Option<Vec3>,
}

impl WeaponEmission {
    /// Whether this is a shot leaving the weapon: one for each, however many
    /// pellets it throws. A dry pull, a reload and an impact are not.
    pub fn is_shot(&self) -> bool {
        self.address == "activate"
    }

    /// Whether this is a shot of the weapon in its pawn's hand, whose `fire` clip
    /// and kick show it. A strike shows by a clip of its own, and a quick-melee
    /// swing leaves another weapon.
    pub fn is_shot_in_hand(&self) -> bool {
        self.is_shot()
            && !self.action.as_ref().is_some_and(|action| action.is_melee())
            && self.shot_id.is_none_or(|shot| {
                shot.lane.weapon() == postretro_foundation::ActivatedWeapon::InHand
            })
    }
}

/// An enemy event on the enemy. `address` is absent for an entered activity
/// that authors no `on_enter`: it still has an emission, because its sound
/// plays on entry regardless.
#[derive(Debug, Clone, PartialEq)]
pub struct AiEmission {
    pub sounds: Option<std::sync::Arc<postretro_foundation::ActivationSounds>>,
    pub action: Option<std::sync::Arc<postretro_foundation::WeaponActivationDescriptor>>,
    pub shot_id: Option<postretro_foundation::ShotId>,
    pub address: Option<Cow<'static, str>>,
    pub emitter: Emitter,
    pub cue: AiCue,
    /// Canonical name of the weapon a shot left, and the type that shot deals.
    /// Both `None` on an event that is no weapon shot.
    pub weapon: Option<String>,
    pub damage_type: Option<Arc<str>>,
}

/// Which descriptor an enemy event came from. The graph is the one the brain
/// held when the event fired, so a later reseat never re-points it.
#[derive(Debug, Clone, PartialEq)]
pub enum AiCue {
    /// The named attack fired.
    Attack {
        graph: Arc<BehaviorGraphDescriptor>,
        attack: String,
    },
    /// The brain entered the activity at root-to-leaf `path` in `graph`.
    Entered {
        graph: Arc<BehaviorGraphDescriptor>,
        path: Vec<usize>,
    },
}
