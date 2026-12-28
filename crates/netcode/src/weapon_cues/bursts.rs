// Observer impact bursts: the particles a cue's contacts throw on a peer that
// did not simulate the shot.
// See: context/lib/networking.md §Presentation events vs. replicated state

use postretro_entities::reactions::emitter::Emitter;
use postretro_entities::{EntityRegistry, EntityTypeDescriptor};

use super::{ObserverWeaponCueDelivery, WeaponCueKind};
use crate::ClientReplication;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider, MoverPoseSource};
use crate::collision::{CollisionWorld, MovingBody};
use crate::weapon;

/// This frame of an observing client, for finding what each contact struck.
pub struct ObserverScene<'a> {
    pub level: &'a CollisionWorld,
    pub movers: &'a [MoverCollider],
    /// Live mover poses, for one no snapshot has posed, and for all before the
    /// clock names a tick.
    pub poses: &'a dyn MoverPoseSource,
    /// The host tick this frame draws remotes at; `None` before the clock
    /// names one.
    pub render_server_tick: Option<f64>,
    /// Seconds one host tick runs.
    pub tick_dt: f32,
}

impl ObserverScene<'_> {
    fn late_secs(&self, cue_tick: u32) -> f32 {
        cue_late_secs(self.render_server_tick, cue_tick, self.tick_dt)
    }
}

/// How many seconds before the host tick remotes are drawn at `cue_tick` ran.
/// A cue shown ahead of its tick is not late, nor is one before the clock names
/// a tick.
pub fn cue_late_secs(render_server_tick: Option<f64>, cue_tick: u32, tick_dt: f32) -> f32 {
    render_server_tick.map_or(0.0, |drawn| {
        (drawn - f64::from(cue_tick)).max(0.0) as f32 * tick_dt
    })
}

/// The radius of the projectiles `weapon` fires, the widest of its modes': a
/// cue names no mode. Zero for a weapon this client does not know.
pub(super) fn projectile_radius(descriptors: &[EntityTypeDescriptor], weapon: Option<&str>) -> f32 {
    descriptors
        .iter()
        .find(|descriptor| weapon.is_some() && descriptor.canonical_name.as_deref() == weapon)
        .and_then(|descriptor| descriptor.weapon.as_ref())
        .map_or(0.0, |weapon| {
            weapon
                .projectile
                .iter()
                .chain(
                    weapon
                        .modes
                        .iter()
                        .filter_map(|mode| mode.projectile.as_ref()),
                )
                .map(|projectile| projectile.radius)
                .fold(0.0, f32::max)
        })
}

/// Spawn the impact burst for each observed impact cue's contacts.
/// This is the only route by which a peer that did not simulate the shot sees
/// its burst: the firing peer's own simulation spawns it, and the firing owner
/// is excluded from cue delivery, so nothing spawns twice. Only an impact cue
/// anchored at contacts has a surface to burst from; activation cues spawn none.
/// Movers are read where the cue's own tick had them.
///
/// Invariant: every `impact` producer emits contact anchors. A delivery cannot
/// tell a contact anchor from an unresolved entity anchor, which
/// `materialize_observer_weapon_cue` turns into one zero-normal contact at the
/// producer's origin. An entity-anchored impact cue would burst there. Producers
/// guarantee it never occurs; this function does not enforce it.
pub fn spawn_observer_impact_bursts(
    registry: &mut EntityRegistry,
    cues: &[ObserverWeaponCueDelivery],
    replication: &mut ClientReplication,
    scene: &ObserverScene<'_>,
) {
    for cue in cues {
        if cue.kind != WeaponCueKind::Impact {
            continue;
        }
        let Emitter::Contacts(contacts) = &cue.emitter else {
            continue;
        };
        let then;
        let poses: &dyn MoverPoseSource = match scene.render_server_tick {
            Some(drawn) => {
                // Never past the drawn tick, so one stray cue cannot step a
                // mover far ahead of its snapshots.
                let tick = cue.tick.min(drawn.max(0.0) as u32);
                then = replication.mover_poses_at(tick, scene.tick_dt, scene.poses);
                &then
            }
            None => scene.poses,
        };
        let world =
            CombinedCollisionWorld::new(scene.level, scene.movers, poses, MovingBody::Nobody);
        weapon::spawn_impact_effects_for_contacts(
            registry,
            contacts,
            &weapon::BurstSource {
                weapon: cue.weapon.as_deref(),
                damage_type: cue.damage_type.as_ref(),
                world: Some(&world),
                late_secs: scene.late_secs(cue.tick),
            },
        );
    }
}
