// Tests: which of a connected client's shots the first-person fire kick counts.
// See: context/lib/networking.md §Combat authority

use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{Emitter, WeaponEmission};
use postretro_net::wire::{ActivationOutcome as O, NetworkId, WireActivationToken};

use super::*;
use crate::netcode::weapon_cues::{ObserverWeaponCueDelivery, WeaponCueKind};
use crate::viewmodel::motion::signals::shots_by;

/// [`presented_catchup_app`], its weapon named as a composed inventory's is.
fn armed_app(projectile: bool) -> crate::App {
    let app = presented_catchup_app(projectile);
    let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
    let mut registry = ctx.registry.borrow_mut();
    let pawn = crate::followed_player_pawn(&registry).unwrap();
    let weapon = registry
        .get_component::<Inventory>(pawn)
        .unwrap()
        .wieldables[0]
        .unwrap();
    registry
        .set_component(
            weapon,
            DescriptorProvenance {
                canonical_name: "rifle".to_owned(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::DefaultWeapon,
            },
        )
        .unwrap();
    app
}

/// What one frame's weapon pass emits, and the shots it kicks for, which a glow
/// that warms with each shot counts alike.
fn frame(app: &mut crate::App) -> (Vec<WeaponEmission>, u32) {
    let aim = app.presented_aim_pose(0.0);
    let mut emissions = Vec::new();
    app.run_client_fire_path_post_loop(0.0, 0.0, aim, &mut emissions);
    let shots = shots_by(pawn(app), &emissions);
    assert_eq!(crate::model_glow::shots_of(pawn(app), &emissions), shots);
    (emissions, shots)
}

fn pawn(app: &crate::App) -> EntityId {
    let ctx = &app.session.as_ref().unwrap().scripting.script_ctx;
    crate::followed_player_pawn(&ctx.registry.borrow()).unwrap()
}

fn emitted(emissions: &[WeaponEmission], address: &str) -> usize {
    emissions
        .iter()
        .filter(|emission| emission.address == address)
        .count()
}

#[test]
fn client_predicted_shots_each_kick_once_whatever_the_host_answers() {
    let token = WireActivationToken {
        start_tick: 10,
        lane: 0,
    };
    let accepted = O::InitiationAccepted {
        token,
        weapon: NetworkId(3),
        host_tick: 0,
    };
    for projectile in [false, true] {
        for answers in [
            vec![
                accepted,
                O::Completed {
                    token,
                    weapon: NetworkId(3),
                    recovery_ticks: 8,
                },
            ],
            vec![O::InitiationRejected {
                token,
                recovery_ticks: 0,
            }],
        ] {
            let mut app = armed_app(projectile);
            let (emissions, shots) = frame(&mut app);
            assert_eq!(shots, 3, "a burst that all fell due in one frame");
            assert_eq!(emitted(&emissions, "activate"), 3, "as many as it sounds");

            // The host's answer corrects state; it presents no shot again.
            let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
            for answer in answers {
                let effect = app
                    .client_weapon
                    .records
                    .outcome(&mut ctx.registry.borrow_mut(), answer);
                if let Some(effect) = effect {
                    assert_eq!(
                        effect.rejected,
                        matches!(answer, O::InitiationRejected { .. })
                    );
                }
                assert_eq!(frame(&mut app).1, 0, "{answer:?}");
            }
            assert_eq!(frame(&mut app).1, 0);
        }
    }
}

#[test]
fn client_dry_and_silent_pulls_kick_nothing() {
    for (presentation, clicks) in [
        (weapon::ClientPullPresentation::DryFire, 3),
        (weapon::ClientPullPresentation::Silent, 0),
    ] {
        let mut app = armed_app(false);
        for queued in &mut app.client_weapon.due {
            queued.presentation = presentation;
        }
        let (emissions, shots) = frame(&mut app);
        assert_eq!(shots, 0, "{presentation:?}");
        assert_eq!(emitted(&emissions, "dry_fire"), clicks, "{presentation:?}");
    }
}

#[test]
fn a_remote_players_shot_on_a_client_kicks_nothing() {
    let mut app = armed_app(false);
    app.client_weapon.due.clear();
    let id = EntityId::from_raw(900);
    app.observer_weapon_cues = vec![ObserverWeaponCueDelivery {
        shot_id: postretro_foundation::ShotId::from_parts(9, 40, ActivationLane::Primary, 0),
        kind: WeaponCueKind::Activate,
        tick: 0,
        sound: None,
        additional_sound: None,
        alias: None,
        emitter: Emitter::Entity {
            id,
            origin: Vec3::ZERO,
        },
        weapon: None,
        damage_type: None,
    }];
    let (emissions, shots) = frame(&mut app);
    assert_eq!(shots, 0);
    assert!(emissions.is_empty(), "it stays in its own list");
    assert_eq!(app.observer_weapon_cues.len(), 1);
}
