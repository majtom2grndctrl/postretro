// The watched pawn's content: a body with a marked clip for every weapon action, and
// four weapons, each a model of its own, that play and sound them.
// See: context/lib/testing_guide.md

use std::sync::Arc;

use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{WeaponClipSet, WeaponClips, WeaponSounds};
use postretro_model::ModelHandle;
use postretro_model::gltf_loader::SocketBinding;
use postretro_sim::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};

use super::*;
use crate::weapon_actions::machine_test_fixtures::{
    BODY, VIEW, body_clips, body_model, player_descriptor, view_entry, view_model,
};

pub(super) const HAND: &str = "hand_r";
/// Long enough that no shot's clip ends inside a test that asks after it.
const FIRE_S: f32 = 0.5;
pub(super) const VIEW_FADE_MS: f32 = 100.0;

pub(super) struct Cast {
    pub(super) client_ctx: ScriptCtx,
    pub(super) descriptors: Vec<EntityTypeDescriptor>,
    /// The shooter's own content, where it differs.
    pub(super) client: Option<Vec<EntityTypeDescriptor>>,
    pub(super) models: HitZoneStore,
}

impl Cast {
    /// The dev player with four of the dev rifle in hand, timed by `timings`. Each has
    /// every body clip, whose marks sound `weapon/action_mark`, every view clip, whose
    /// marks sound `weapon/view/action.mark` and fade in over [`VIEW_FADE_MS`], the
    /// reload's `late` one raising `weapon/seated` too, a fire sound
    /// `weapon/fire`, and reload sounds `weapon/keys/reload_start` and so on.
    pub(super) fn new(timings: SlotTimings) -> Self {
        let (client_ctx, entities) = receive_alternate::dev_mod_descriptors();
        let mut descriptors = switch_descriptors(&entities, timings);
        let mut mesh = player_descriptor(&[]).mesh.unwrap();
        mesh.mounts = Some(
            SLOT_NAMES
                .map(
                    |weapon| postretro_entities::data_descriptors::MountDescriptor {
                        item: weapon.to_owned(),
                        attachments: Some([(HAND.to_owned(), prop(weapon))].into_iter().collect()),
                        muzzle_socket: None,
                        holstered: None,
                    },
                )
                .to_vec(),
        );
        descriptors[0].mesh = Some(mesh);
        let mut models = HitZoneStore::new();
        let body = body_model(FIRE_S);
        let hand = (HAND.to_owned(), SocketBinding::SkinnedJoint(0));
        models.insert_for_test(ModelHandle::from(BODY), model(body.clips, [hand]));
        models.insert_for_test(ModelHandle::from(VIEW), view_model(FIRE_S));
        for weapon in SLOT_NAMES {
            models.insert_for_test(
                ModelHandle::from(prop(weapon).as_str()),
                model(Arc::default(), []),
            );
        }
        let mut cast = Self {
            client_ctx,
            descriptors,
            client: None,
            models,
        };
        for slot in 0..SLOT_NAMES.len() {
            cast.edit(slot, |name, weapon| {
                let key = |sound: &str| Some(format!("{name}/{sound}"));
                weapon.sounds = Some(WeaponSounds {
                    fire: key("fire"),
                    reload_start: key("keys/reload_start"),
                    reload_shell: key("keys/reload_shell"),
                    reload_complete: key("keys/reload_complete"),
                    ..WeaponSounds::default()
                });
                weapon.primary.sounds = None;
                weapon.viewmodel = Some(VIEW.to_owned());
                weapon.clips = Some(clips(name, &WeaponClipAction::ALL));
            });
        }
        cast
    }

    /// Leave the weapon in `slot` with clips for `actions` alone.
    pub(super) fn with_clips(mut self, slot: usize, actions: &[WeaponClipAction]) -> Self {
        self.edit(slot, |name, weapon| {
            weapon.clips = Some(clips(name, actions))
        });
        self
    }

    /// Leave the weapon in `slot` with view clips for `actions` alone, and all the body's.
    pub(super) fn with_view(mut self, slot: usize, actions: &[WeaponClipAction]) -> Self {
        self.edit(slot, |name, weapon| {
            weapon.clips.as_mut().unwrap().view = clips(name, actions).view;
        });
        self
    }

    /// The same content with no weapon naming a clip.
    pub(super) fn without_clips(mut self) -> Self {
        for slot in 0..SLOT_NAMES.len() {
            self.edit(slot, |_, weapon| weapon.clips = None);
        }
        self
    }

    pub(super) fn edit(&mut self, slot: usize, edit: impl FnOnce(&str, &mut WeaponDescriptor)) {
        let name = SLOT_NAMES[slot];
        let mut entities = self.descriptors.iter_mut();
        let entity = entities.find(|entity| entity.canonical_name.as_deref() == Some(name));
        edit(name, entity.unwrap().weapon.as_mut().unwrap());
    }
}

/// The model `weapon` mounts.
fn prop(weapon: &str) -> String {
    format!("props/{weapon}.glb")
}

/// The weapon whose model is on `mesh`.
pub(super) fn mounted_weapon(
    mesh: &postretro_entities::components::mesh::MeshComponent,
) -> Option<&'static str> {
    let mut mounted = SLOT_NAMES.into_iter().filter(|weapon| {
        mesh.attachments
            .iter()
            .any(|held| held.model == prop(weapon))
    });
    let weapon = mounted.next();
    assert_eq!(mounted.next(), None, "one weapon at a time is in the hand");
    weapon
}

fn clips(weapon: &str, actions: &[WeaponClipAction]) -> WeaponClips {
    let mut clips = body_clips(actions);
    let body = &mut clips.body;
    for entry in [
        &mut body.idle,
        &mut body.fire,
        &mut body.reload,
        &mut body.draw,
        &mut body.put_away,
    ] {
        for event in entry.iter_mut().flat_map(|entry| entry.events.values_mut()) {
            event.sound = format!("{weapon}/{}", event.sound);
        }
    }
    // It loops all along, and its marks would drown the rest out.
    if let Some(idle) = &mut body.idle {
        idle.events.clear();
    }
    let view = WeaponClipSet::try_from_entries(|action| {
        let mut entry = view_entry(action, VIEW_FADE_MS);
        for event in entry.events.values_mut() {
            event.sound = event.sound.take().map(|key| format!("{weapon}/view/{key}"));
        }
        match action {
            WeaponClipAction::Idle => entry.events.clear(),
            WeaponClipAction::Reload => {
                entry.events.get_mut("late").unwrap().emits = Some(format!("{weapon}/seated"));
            }
            _ => {}
        }
        Ok::<_, std::convert::Infallible>(actions.contains(&action).then_some(entry))
    });
    clips.view = view.unwrap();
    clips
}

fn model<const N: usize>(
    clips: Arc<Vec<postretro_model::skeleton::AnimationClip>>,
    sockets: [(String, SocketBinding); N],
) -> ModelHitZones {
    ModelHitZones::for_test(
        Default::default(),
        clips,
        Vec::new(),
        sockets.into_iter().collect(),
        None,
        Vec::new(),
        Default::default(),
    )
}
