// Tests: the visual heat a weapon's glow shows, over the shots each machine
// presents.
// See: context/lib/entity_model.md §2 (Model glow)

use std::sync::Arc;

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::MountDescriptor;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    AiCue, AiEmission, Emitter, EntityId, EntityTypeDescriptor, MeshDescriptor, WeaponEmission,
};
use postretro_foundation::{
    ActivationLane, BehaviorGraphDescriptor, PresentationEasing, ShotId, UnchargedGlow, VisualHeat,
};

use super::glow_test_fixtures::*;
use super::*;
use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};

pub(super) const RIFLE: VisualHeat = VisualHeat {
    heat_per_shot: 12.5,
    hot_at: 100.0,
    cool_per_second: 67.0,
    cool_delay_ms: 250.0,
    easing: PresentationEasing::Linear,
};
const SHOT_GAP: f64 = 0.11;

/// A weapon whose glow asks for exactly its share of `heat`.
pub(super) fn warming(name: &str, heat: VisualHeat) -> EntityTypeDescriptor {
    weapon(
        name,
        Some(
            UnchargedGlow::ByVisualHeat {
                cold: level(0.0),
                hot: level(1.0),
                visual_heat: heat,
            }
            .into(),
        ),
    )
}

fn emitted(address: &'static str, emitter: Emitter, weapon: &str) -> WeaponEmission {
    WeaponEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address,
        emitter,
        weapon: Some(weapon.to_owned()),
        shooter: None,
    }
}

fn at(id: EntityId) -> Emitter {
    Emitter::Entity {
        id,
        origin: glam::Vec3::ZERO,
    }
}

pub(super) fn shot(holder: EntityId, weapon: &str) -> WeaponEmission {
    emitted("activate", at(holder), weapon)
}

/// One frame on which `holder` fires `weapon` as many times as `count`.
fn fire(stage: &mut Stage, holder: EntityId, weapon: &str, count: usize) {
    stage.frame_firing(FrameShots {
        weapon: &vec![shot(holder, weapon); count],
        ..Default::default()
    });
}

fn first_person(stage: &Stage) -> f32 {
    stage.glow.first_person().unwrap().strength()
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
}

/// A pawn with `name` in hand, in first person and on its body.
fn armed_pawn(stage: &mut Stage, name: &str) -> EntityId {
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, name);
    stage.edit::<MeshComponent>(pawn, |mesh| {
        mesh.attachments = vec![mounted("hand", MODEL, name)];
    });
    pawn
}

// The acceptance curve: an eighth a shot, full on the eighth and no sooner,
// 250 ms at full, then to nothing in 100 / 67 s.
#[test]
fn a_rifle_warms_over_eight_shots_and_fades_alike_at_every_frame_rate() {
    for hz in [30_u32, 60, 240] {
        let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE)]);
        stage.dt = 1.0 / f64::from(hz);
        let pawn = armed_pawn(&mut stage, "rifle");
        stage.frame();
        assert_eq!(first_person(&stage), 0.0, "never fired");

        let begun = stage.time;
        let mut last_shot = 0.0;
        for fired in 1..=8 {
            // The first frame at or past the instant the shot falls due.
            while stage.time < begun + f64::from(fired - 1) * SHOT_GAP - 1e-9 {
                stage.frame();
                near(first_person(&stage), (fired - 1) as f32 / 8.0);
            }
            last_shot = stage.time;
            fire(&mut stage, pawn, "rifle", 1);
            near(first_person(&stage), fired as f32 / 8.0);
        }

        assert_eq!(first_person(&stage), 1.0);
        let faded = 0.25 + 100.0 / 67.0;
        let mut dark_at = None;
        while stage.time < last_shot + 2.0 {
            let since = stage.time - last_shot;
            stage.frame();
            let shown = first_person(&stage);
            let expected = (1.0 - 0.67 * (since - 0.25).max(0.0)).max(0.0);
            near(shown, expected as f32);
            assert_eq!(stage.mount(pawn, 0), shown, "third person");
            if since <= 0.25 {
                assert_eq!(shown, 1.0, "{hz} Hz: holds through the delay");
            }
            if shown == 0.0 {
                dark_at.get_or_insert(since);
            }
        }
        let late = dark_at.unwrap() - faded;
        assert!((0.0..=stage.dt).contains(&late), "{hz} Hz: {late} s late");
    }
}

#[test]
fn a_shot_adds_to_the_heat_left_and_restarts_the_delay() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE)]);
    let pawn = armed_pawn(&mut stage, "rifle");
    // Two in one frame count twice.
    fire(&mut stage, pawn, "rifle", 2);
    near(first_person(&stage), 0.25);
    // 27 frames after the shot, 450 ms, have cooled for 200.
    stage.frames(27);
    let left = 0.25 - 0.67 * 0.2;
    near(first_person(&stage), left);
    fire(&mut stage, pawn, "rifle", 1);
    let warmed = left - 0.67 / 60.0 + 0.125;
    near(first_person(&stage), warmed);
    stage.frames(15);
    near(first_person(&stage), warmed);
    stage.frame();
    near(first_person(&stage), warmed - 0.67 / 60.0);
}

#[test]
fn heat_stops_at_its_ceiling() {
    let instant = VisualHeat {
        heat_per_shot: 5000.0,
        cool_delay_ms: 0.0,
        ..RIFLE
    };
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE), warming("flare", instant)]);
    let pawn = armed_pawn(&mut stage, "flare");
    stage.give(pawn, 1, "rifle");
    fire(&mut stage, pawn, "flare", 1);
    assert_eq!(first_person(&stage), 1.0, "full in one shot");
    stage.frame();
    near(first_person(&stage), 1.0 - 0.67 / 60.0);

    // Fifty shots cool as eight do.
    stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = 1);
    fire(&mut stage, pawn, "rifle", 50);
    stage.frames(30);
    near(first_person(&stage), 1.0 - 0.67 * 0.25);
}

#[test]
fn a_weapon_put_away_keeps_cooling() {
    let mut stage = Stage::unlimited(vec![
        warming("rifle", RIFLE),
        weapon("beacon", Some(UnchargedGlow::Plain(steady(0.5)).into())),
    ]);
    let pawn = armed_pawn(&mut stage, "rifle");
    stage.give(pawn, 1, "beacon");
    fire(&mut stage, pawn, "rifle", 8);
    let mut hold = |slot, name| {
        stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = slot);
        stage.edit::<MeshComponent>(pawn, |mesh| {
            mesh.attachments = vec![mounted("hand", MODEL, name)];
        });
        stage.frames(30);
        (first_person(&stage), stage.mount(pawn, 0))
    };
    assert_eq!(hold(1, "beacon"), (0.5, 0.5));
    let (shown, on_body) = hold(0, "rifle");
    near(shown, 1.0 - 0.67 * 0.75);
    assert_eq!(on_body, shown);
}

fn attack(npc: EntityId, launched: bool) -> AiEmission {
    let graph: BehaviorGraphDescriptor = serde_json::from_value(serde_json::json!({
        "initial": "idle",
        "moveSpeed": 3.0,
        "attacks": {
            "shoot": { "weapon": "rifle" },
            "bite": { "strike": { "name": "strike", "arc": 90, "reach": 2.0, "damage": 10.0 }, "cooldownMs": 800.0 },
        },
        "activities": { "idle": { "animation": "idle", "motion": "hold" } },
        "transitions": { "*": [] },
    }))
    .unwrap();
    AiEmission {
        sounds: None,
        action: None,
        shot_id: launched.then(shot_id),
        address: None,
        emitter: at(npc),
        cue: AiCue::Attack {
            graph: Arc::new(graph),
            attack: if launched { "shoot" } else { "bite" }.to_owned(),
        },
    }
}

fn shot_id() -> ShotId {
    ShotId::from_parts(9, 40, ActivationLane::Primary, 0)
}

#[test]
fn each_holder_on_a_simulating_machine_heats_its_own_weapon() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE), heat_weapon("blaster", None)]);
    let local = armed_pawn(&mut stage, "rifle");
    let remote = armed_pawn(&mut stage, "rifle");
    let mut body = MeshComponent::stateless(DARK_MODEL.to_owned());
    body.attachments = vec![mounted("hand", MODEL, "rifle")];
    let npc = stage.spawn_mesh(body);
    stage.frame_firing(FrameShots {
        weapon: &[shot(remote, "rifle"), shot(remote, "rifle")],
        ai: &[attack(npc, true), attack(npc, false)],
        observed: &[],
    });
    near(first_person(&stage), 0.0);
    near(stage.mount(local, 0), 0.0);
    near(stage.mount(remote, 0), 0.25);
    near(stage.mount(npc, 0), 0.125);

    // A weapon that runs real heat shows that, whatever it fires.
    let hot = stage.give(remote, 1, "blaster");
    stage.set_heat(hot, 50.0, false);
    stage.edit::<MeshComponent>(remote, |mesh| {
        mesh.attachments = vec![mounted("hand", MODEL, "blaster")];
    });
    fire(&mut stage, remote, "blaster", 3);
    near(stage.mount(remote, 0), 0.5);
}

#[test]
fn only_a_shot_heats() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE)]);
    let pawn = armed_pawn(&mut stage, "rifle");
    let mut nameless = shot(pawn, "rifle");
    nameless.weapon = None;
    stage.frame_firing(FrameShots {
        weapon: &[
            emitted("dry_fire", at(pawn), "rifle"),
            emitted("reload_started", at(pawn), "rifle"),
            emitted("impact", Emitter::Contacts(Vec::new()), "rifle"),
            emitted("activate", Emitter::Contacts(Vec::new()), "rifle"),
            nameless,
        ],
        ..Default::default()
    });
    assert_eq!(first_person(&stage), 0.0);
}

// A host may tune the weapon to a real heat resource; the glow this client
// authored still shows the heat its shots make.
#[test]
fn a_resource_the_weapon_was_tuned_to_does_not_drive_visual_heat() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE), heat_weapon("blaster", None)]);
    let pawn = armed_pawn(&mut stage, "rifle");
    let rifle = stage
        .registry
        .get_component::<Inventory>(pawn)
        .unwrap()
        .wieldables[0]
        .unwrap();
    let tuned = WeaponComponent::from_descriptor(&stage.descriptor("blaster"));
    stage.edit::<WeaponComponent>(rifle, |weapon| weapon.heat = tuned.heat);
    stage.set_heat(rifle, 100.0, true);
    fire(&mut stage, pawn, "rifle", 2);
    near(first_person(&stage), 0.25);
}

#[test]
fn heat_goes_with_its_holder_and_its_level() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE)]);
    let pawn = armed_pawn(&mut stage, "rifle");
    let other = armed_pawn(&mut stage, "rifle");
    fire(&mut stage, pawn, "rifle", 8);
    fire(&mut stage, other, "rifle", 8);
    assert_eq!(stage.glow.heats.len(), 2);
    stage.registry.despawn(other).unwrap();
    stage.frame();
    assert_eq!(stage.glow.heats.len(), 1);
    stage.glow.clear();
    stage.frame();
    assert_eq!(first_person(&stage), 0.0);
}

#[test]
fn a_warming_weapon_in_the_world_shows_cold() {
    let mut stage = Stage::unlimited(vec![warming("rifle", RIFLE)]);
    let pawn = armed_pawn(&mut stage, "rifle");
    fire(&mut stage, pawn, "rifle", 8);
    let dropped = stage.spawn_mesh(MeshComponent::stateless(MODEL.to_owned()));
    stage.provenance(dropped, "rifle", DescriptorSpawnPath::MapPlacement);
    stage.frame();
    assert_eq!(stage.body(dropped), 0.0);
}

fn cue(holder: EntityId, kind: WeaponCueKind) -> ObserverWeaponCueDelivery {
    ObserverWeaponCueDelivery {
        shot_id: shot_id(),
        kind,
        tick: 0,
        sound: None,
        additional_sound: None,
        alias: None,
        emitter: at(holder),
    }
}

fn observe(stage: &mut Stage, cues: &[ObserverWeaponCueDelivery]) {
    stage.frame_firing(FrameShots {
        observed: cues,
        ..Default::default()
    });
}

fn mount(item: &str, hand: Option<&str>, holster: Option<&str>) -> MountDescriptor {
    let at = |socket: &str, model: &str| [(socket.to_owned(), model.to_owned())].into();
    MountDescriptor {
        item: item.to_owned(),
        attachments: hand.map(|model| at("hand", model)),
        muzzle_socket: hand.is_none().then(|| "jaw".to_owned()),
        holstered: holster.map(|model| at("hip", model)),
    }
}

/// An NPC whose attacks fire `weapons`, mounted by `mounts`.
fn gunner(name: &str, weapons: &[&str], mounts: Vec<MountDescriptor>) -> EntityTypeDescriptor {
    let attacks: serde_json::Map<_, _> = weapons
        .iter()
        .map(|weapon| {
            (
                format!("{weapon}_attack"),
                serde_json::json!({ "weapon": weapon }),
            )
        })
        .collect();
    let mut npc = weapon(name, None);
    npc.weapon = None;
    npc.mesh = Some(MeshDescriptor {
        mounts: Some(mounts),
        ..mesh_descriptor(DARK_MODEL)
    });
    npc.behavior = Some(
        serde_json::from_value(serde_json::json!({
            "initial": "idle",
            "moveSpeed": 3.0,
            "attacks": attacks,
            "activities": { "idle": { "animation": "idle", "motion": "hold" } },
            "transitions": { "*": [] },
        }))
        .unwrap(),
    );
    npc
}

fn draw(stage: &mut Stage, holder: EntityId, attachments: &[(&str, &str, &str)]) {
    stage.edit::<MeshComponent>(holder, |mesh| {
        mesh.attachments = attachments
            .iter()
            .map(|(socket, model, weapon)| mounted(socket, model, weapon))
            .collect();
    });
}

#[test]
fn a_client_heats_the_weapon_a_remote_holder_has_drawn() {
    let mut player = weapon("player", None);
    player.weapon = None;
    player.mesh = Some(mesh_descriptor(DARK_MODEL));
    let both = || {
        vec![
            mount("rifle", Some(MODEL), Some(MODEL)),
            mount("smg", Some(BRIGHT_MODEL), Some(MODEL)),
        ]
    };
    let mut squad = gunner("squad", &["rifle", "smg"], both());
    squad.equipment = Some(vec![
        serde_json::from_value(serde_json::json!({ "set": { "name": "any" } })).unwrap(),
    ]);
    let mut stage = Stage::client(vec![
        warming("rifle", RIFLE),
        warming("smg", RIFLE),
        player,
        gunner("guard", &["rifle"], both()),
        squad,
    ]);
    let pawn = stage.display_copy(1, "pawn:player");
    let guard = stage.display_copy(2, "descriptor:guard");
    let squad = stage.display_copy(3, "descriptor:squad");
    draw(&mut stage, pawn, &[("hand", MODEL, "rifle")]);
    draw(&mut stage, guard, &[("hand", MODEL, "rifle")]);
    // The holstered rifle comes first, on a socket no entry holds it at.
    draw(
        &mut stage,
        squad,
        &[("hip", MODEL, "rifle"), ("hand", BRIGHT_MODEL, "smg")],
    );
    let fired = |holder| cue(holder, WeaponCueKind::Activate);
    observe(
        &mut stage,
        &[
            fired(pawn),
            fired(pawn),
            fired(guard),
            fired(squad),
            cue(pawn, WeaponCueKind::Impact),
        ],
    );
    near(stage.mount(pawn, 0), 0.25);
    near(stage.mount(guard, 0), 0.125);
    near(stage.mount(squad, 0), 0.0);
    near(stage.mount(squad, 1), 0.125);
    stage.frames(120);
    near(stage.mount(pawn, 0), 0.0);
}

// The cue does not say which weapon fired, so where two could have, none heats.
#[test]
fn a_client_heats_nothing_when_the_shot_may_be_another_weapons() {
    let hand = |item: &str| mount(item, Some(MODEL), None);
    let mut stage = Stage::client(vec![
        warming("rifle", RIFLE),
        warming("smg", RIFLE),
        gunner(
            "turreted",
            &["rifle", "smg"],
            vec![hand("rifle"), mount("smg", None, None)],
        ),
        gunner(
            "juggler",
            &["rifle", "smg"],
            vec![hand("rifle"), hand("smg")],
        ),
    ]);
    let turreted = stage.display_copy(1, "descriptor:turreted");
    let juggler = stage.display_copy(2, "descriptor:juggler");
    let bolt = stage.registry.spawn(Default::default());
    for holder in [turreted, juggler] {
        draw(&mut stage, holder, &[("hand", MODEL, "rifle")]);
    }
    let fired = |holder| cue(holder, WeaponCueKind::Activate);
    observe(&mut stage, &[fired(turreted), fired(juggler), fired(bolt)]);
    near(stage.mount(turreted, 0), 0.0);
    near(stage.mount(juggler, 0), 0.0);
    assert_eq!(stage.glow.heats.len(), 0);
}
