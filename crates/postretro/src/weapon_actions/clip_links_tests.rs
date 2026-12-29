// What a weapon's body and view entries resolve to, and the warning each authoring
// error in them gets.
// See: context/lib/entity_model.md §Components (Weapon clips)

use WeaponClipAction as Action;
use log::Level;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::animation::DEFAULT_CROSSFADE_MS;
use postretro_foundation::{BodyClipEvent, WeaponClipAction, WeaponClips};
use postretro_model::ModelHandle;
use postretro_test_log_capture::LogCapture;

use super::super::machine_test_fixtures::{
    BODY, PLAYER, VIEW, body_clips, body_model, mirror_in_view, player_descriptor, view_model,
    weapon,
};
use super::*;
use crate::viewmodel::motion::ResolvedClips;

fn models() -> HitZoneStore {
    let mut models = HitZoneStore::new();
    models.insert_for_test(ModelHandle::from(BODY), body_model(1.0));
    models
}

fn content(entities: Vec<EntityTypeDescriptor>) -> DataRegistry {
    let mut content = DataRegistry::default();
    content.replace_entity_types(entities);
    content
}

fn edit_clips(content: &mut DataRegistry, weapon: &str, edit: impl FnOnce(&mut WeaponClips)) {
    let mut entities = content.entities.clone();
    let named =
        |entity: &&mut EntityTypeDescriptor| entity.canonical_name.as_deref() == Some(weapon);
    let entity = entities.iter_mut().find(named).unwrap();
    edit(entity.weapon.as_mut().unwrap().clips.as_mut().unwrap());
    content.replace_entity_types(entities);
}

/// Three errors on one weapon: a state the body lacks, one whose clip its model
/// lacks, and an event its clip lacks. The rest of the weapon plays.
fn faulty(name: &str) -> EntityTypeDescriptor {
    let mut faulty = weapon(name, &[Action::Idle, Action::Fire, Action::Reload], |_| {});
    let clips = faulty.weapon.as_mut().unwrap().clips.as_mut().unwrap();
    clips.body.idle.as_mut().unwrap().state = "no_state".to_owned();
    clips.body.fire.as_mut().unwrap().state = "no_clip".to_owned();
    let sound = "unheard".to_owned();
    let reload = clips.body.reload.as_mut().unwrap();
    let unheard = BodyClipEvent { sound };
    reload.events.insert("no_event".to_owned(), unheard);
    faulty
}

/// A player whose `no_clip` state names a clip its model lacks.
fn player(loadout: &[&str]) -> EntityTypeDescriptor {
    let mut player = player_descriptor(loadout);
    let states = &mut player.mesh.as_mut().unwrap().animations;
    let mut unresolved = states["rifle_fire"].clone();
    unresolved.clip = "missing".to_owned();
    states.insert("no_clip".to_owned(), unresolved);
    player
}

const ERRORS: [&str; 3] = [
    "clips.body.idle on entity `player`: it declares no animation state `no_state`",
    "clips.body.fire on entity `player`: state `no_clip`: the model has no clip `missing`",
    "clips.body.reload on entity `player`: state `rifle_reload`: clip `rifle_reload` has no \
     event `no_event`",
];

#[track_caller]
fn assert_warned(logs: &LogCapture, weapon: &str, times: usize) {
    for error in ERRORS {
        let error = format!("`{weapon}` {error}");
        let records = logs.records();
        let warned = records
            .iter()
            .filter(|record| record.level == Level::Warn && record.message.contains(&error));
        assert_eq!(warned.count(), times, "{error}");
    }
}

#[test]
fn each_clip_asset_error_warns_once_and_degrades() {
    let models = models();
    let mut other = player(&[]);
    other.canonical_name = Some("other".to_owned());
    let player = player(&["started"]);
    let entities = vec![faulty("started"), faulty("found"), player, other];
    let mut content = content(entities);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();

    // A starting weapon warns at load, any other when first wielded.
    links.check_loadouts(&content, &models);
    assert_warned(&logs, "started", 1);
    assert_warned(&logs, "found", 0);
    let (wielder, found) = links.body(&content, &models, PLAYER, "found");
    assert_warned(&logs, "found", 1);

    // The entries that name nothing are absent, and the event does nothing.
    let entry = |links: &ClipLinks, action| links.body_entry(wielder, found, action).is_some();
    assert!(!entry(&links, Plays::Idle(None)));
    assert!(!entry(&links, Plays::Fire));
    let reload = links.body_entry(wielder, found, Plays::Reload).unwrap();
    let events: Vec<_> = reload
        .events
        .iter()
        .map(|event| event.name.as_str())
        .collect();
    assert_eq!(events, ["start", "early", "late", "end"]);

    // Nothing repeats within the level, whoever asks and whatever else reloads.
    links.body(&content, &models, PLAYER, "found");
    links.body(&content, &models, PLAYER, "started");
    edit_clips(&mut content, "started", |clips| clips.body.draw = None);
    links.check_loadouts(&content, &models);
    assert_warned(&logs, "started", 1);
    assert_warned(&logs, "found", 1);

    // A reload that brings an error warns then, and one that mends it plays at once.
    edit_clips(&mut content, "found", |clips| {
        *clips = body_clips(&[Action::Idle]);
        clips.body.idle.as_mut().unwrap().state = "gone".to_owned();
    });
    links.sync(&content, &models);
    logs.assert_logged_once(Level::Warn, "declares no animation state `gone`");
    assert!(!entry(&links, Plays::Reload));
    edit_clips(&mut content, "found", |clips| {
        *clips = body_clips(&[Action::Idle])
    });
    links.sync(&content, &models);
    assert!(entry(&links, Plays::Idle(None)));

    // The next level warns afresh.
    links.clear_level();
    links.check_loadouts(&content, &models);
    assert_warned(&logs, "started", 2);

    // Another character's body may lack something else, and warns for itself.
    links.body(&content, &models, "other", "started");
    links.body(&content, &models, "other", "started");
    for error in ERRORS {
        let error = format!("`started` {error}").replace("`player`", "`other`");
        logs.assert_logged_once(Level::Warn, &error);
    }
    assert_warned(&logs, "started", 2);
}

/// [`models`], with a skinned viewmodel and one that has the same clips and no skin.
fn models_with_views() -> HitZoneStore {
    let mut models = models();
    models.insert_for_test(ModelHandle::from(VIEW), view_model(1.0));
    models.insert_for_test(ModelHandle::from(RIGID), body_model(1.0));
    models
}

const RIGID: &str = "models/rigid.glb";

/// A weapon whose view plays `actions`, edited by `edit`.
fn viewed(
    name: &str,
    actions: &[Action],
    edit: impl FnOnce(&mut WeaponClips),
) -> EntityTypeDescriptor {
    let mut viewed = weapon(name, actions, |_| {});
    mirror_in_view(&mut viewed, 40.0);
    edit(viewed.weapon.as_mut().unwrap().clips.as_mut().unwrap());
    viewed
}

#[test]
fn each_view_asset_error_warns_once_a_level_and_gives_the_stand_ins_back() {
    const ERRORS: [&str; 3] = [
        "`rifle` clips.view.idle on viewmodel `models/view.glb`: the model has no clip `gone`",
        "`rifle` clips.view.reload on viewmodel `models/view.glb`: clip `rifle_reload` has no \
         event `no_event`",
        "`club` view clips: viewmodel `models/rigid.glb` has no skin",
    ];
    let actions = [Action::Idle, Action::Reload, Action::Draw];
    let rifle = viewed("rifle", &actions, |clips| {
        clips.view.idle.as_mut().unwrap().clip = "gone".to_owned();
        // The one sound of the reload is on an event its clip lacks.
        let events = &mut clips.view.reload.as_mut().unwrap().events;
        let lost = events.remove("early").unwrap();
        events.clear();
        events.insert("no_event".to_owned(), lost);
    });
    let mut club = viewed("club", &actions, |_| {});
    club.weapon.as_mut().unwrap().viewmodel = Some(RIGID.to_owned());
    // Nobody starts with either.
    let mut content = content(vec![rifle, club, player_descriptor(&[])]);
    let models = models_with_views();
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    let assert_warned = |times: usize| {
        for error in ERRORS {
            let records = logs.records();
            let warned = records
                .iter()
                .filter(|record| record.level == Level::Warn && record.message.contains(error));
            assert_eq!(warned.count(), times, "{error}");
        }
    };

    links.check_loadouts(&content, &models);
    assert_warned(1);
    let rifle = links.view(&content, &models, "rifle");
    let club = links.view(&content, &models, "club");
    let resolved = ResolvedClips {
        reload: true,
        draw: true,
        ..ResolvedClips::default()
    };
    assert_eq!(links.views.resolved(rifle, None), resolved);
    assert!(links.views.entry(rifle, Plays::Idle(None)).is_none());
    let reload = links.views.entry(rifle, Plays::Reload).unwrap();
    assert!(reload.events.is_empty());
    assert!(
        !links.views.voices_reload("rifle", |_| true),
        "its keys play"
    );
    assert_eq!(links.views.resolved(club, None), ResolvedClips::default());
    assert!(!links.views.voices_reload("club", |_| true));

    // Quiet for the rest of the level, though everything resolves again.
    edit_clips(&mut content, "rifle", |clips| clips.view.draw = None);
    links.check_loadouts(&content, &models);
    assert_warned(1);

    // A reload that brings an error warns then, and one that mends it plays at once.
    edit_clips(&mut content, "rifle", |clips| {
        clips.view.reload.as_mut().unwrap().clip = "lost".to_owned();
    });
    links.sync(&content, &models);
    logs.assert_logged_once(Level::Warn, "the model has no clip `lost`");
    assert!(!links.views.resolved(rifle, None).reload);
    let mended = viewed("rifle", &actions, |_| {});
    let mended = mended.weapon.unwrap().clips.unwrap();
    edit_clips(&mut content, "rifle", |clips| *clips = mended);
    links.sync(&content, &models);
    assert!(links.views.resolved(rifle, None).idle);
    assert!(links.views.voices_reload("rifle", |_| true));

    // The next level warns afresh.
    edit_clips(&mut content, "rifle", |clips| {
        clips.view.idle.as_mut().unwrap().clip = "gone".to_owned();
    });
    links.clear_level();
    links.check_loadouts(&content, &models);
    let gone = logs.records();
    let gone = gone
        .iter()
        .filter(|it| it.message.contains("no clip `gone`"));
    assert_eq!(gone.count(), 2);
}

/// A key that no installed sound has plays nothing, so it stands in for nothing. One
/// loaded later does so from then on, with the descriptors as they were.
#[test]
fn only_a_sound_that_can_play_voices_a_reload() {
    let mut content = content(vec![
        viewed("rifle", &[Action::Reload], |_| {}),
        player_descriptor(&["rifle"]),
    ]);
    edit_clips(&mut content, "rifle", |clips| {
        let view = &mut clips.view.reload.as_mut().unwrap().events;
        view.retain(|name, _| name == "early" || name == "late");
        let body = &mut clips.body.reload.as_mut().unwrap().events;
        body.retain(|name, _| name == "early" || name == "late");
    });
    let models = models_with_views();
    let mut links = ClipLinks::default();
    links.view(&content, &models, "rifle");
    let (wielder, rifle) = links.body(&content, &models, PLAYER, "rifle");
    let voiced_with = |loaded: &[&str]| {
        let is_loaded = |sound: &str| loaded.contains(&sound);
        (
            links.views.voices_reload("rifle", is_loaded),
            links.reload_sounds_on_body(wielder, rifle, is_loaded),
        )
    };
    assert_eq!(voiced_with(&[]), (false, false));
    assert_eq!(
        voiced_with(&["reload.start", "reload_start"]),
        (false, false)
    );
    assert_eq!(voiced_with(&["reload.late"]), (true, false));
    assert_eq!(voiced_with(&["reload_late"]), (false, true));
}

#[test]
fn a_view_entry_takes_its_own_fade_or_the_animation_default() {
    let content = content(vec![
        viewed("rifle", &[Action::Reload, Action::Fire], |clips| {
            clips.view.fire.as_mut().unwrap().crossfade_ms = None;
        }),
        // Until the next level a weapon that a reload brought has no viewmodel here.
        {
            let mut unloaded = viewed("unloaded", &[Action::Reload], |_| {});
            unloaded.weapon.as_mut().unwrap().viewmodel = None;
            unloaded
        },
    ]);
    let models = models_with_views();
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    let rifle = links.view(&content, &models, "rifle");
    let reload = links.views.entry(rifle, Plays::Reload).unwrap();
    let model = view_model(1.0);
    assert_eq!(model.clips[reload.clip_index].name, "rifle_reload");
    assert_eq!((reload.length, reload.crossfade_ms), (1.0, 40.0));
    let fire = links.views.entry(rifle, Plays::Fire).unwrap();
    assert_eq!(fire.crossfade_ms, DEFAULT_CROSSFADE_MS);
    let unloaded = links.view(&content, &models, "unloaded");
    assert_eq!(
        links.views.resolved(unloaded, None),
        ResolvedClips::default()
    );
    logs.assert_not_logged(Level::Warn, "[Weapon clips]");
}

#[test]
fn a_body_whose_model_is_missing_plays_nothing_and_says_so() {
    let content = content(vec![
        weapon("rifle", &[Action::Reload], |_| {}),
        player_descriptor(&["rifle"]),
    ]);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    let (wielder, rifle) = links.body(&content, &HitZoneStore::new(), PLAYER, "rifle");
    assert!(links.body_entry(wielder, rifle, Plays::Reload).is_none());
    logs.assert_logged_once(Level::Warn, "the model has no clip `rifle_reload`");
}

#[test]
fn an_entry_takes_its_clip_and_fade_from_the_wielders_state() {
    let mut content = content(vec![
        weapon("rifle", &[Action::Reload], |_| {}),
        weapon("bare", &[], |weapon| weapon.clips = None),
        player_descriptor(&["rifle", "bare"]),
    ]);
    let mut entities = content.entities.clone();
    let states = &mut entities[2].mesh.as_mut().unwrap().animations;
    states.get_mut("rifle_reload").unwrap().crossfade_ms = 70.0;
    content.replace_entity_types(entities);
    let mut links = ClipLinks::default();
    let logs = LogCapture::start();
    links.check_loadouts(&content, &models());

    let (wielder, rifle) = links.body(&content, &models(), PLAYER, "rifle");
    let reload = links.body_entry(wielder, rifle, Plays::Reload).unwrap();
    let model = body_model(1.0);
    assert_eq!(model.clips[reload.clip_index].name, "rifle_reload");
    assert_eq!((reload.length, reload.crossfade_ms), (1.0, 70.0));
    assert_eq!(
        links.body_sound(wielder, rifle, Plays::Reload, "early"),
        Some("reload_early")
    );
    assert!(
        links
            .body_entry(wielder, rifle, Plays::Idle(None))
            .is_none()
    );
    let (_, bare) = links.body(&content, &models(), PLAYER, "bare");
    assert!(links.body_entry(wielder, bare, Plays::Reload).is_none());
    logs.assert_not_logged(Level::Warn, "[Weapon clips]");
}
