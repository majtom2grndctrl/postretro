// Resource seeding & persistence: refilling resources start full (ignoring
// loadout `reserve`), non-refilling resources use loadout `reserve`, and unspent
// cash (which no weapon spends) survives save, level change, and join (AC 18).
// See: context/lib/items.md §1 · context/lib/networking.md

use postretro_combat_model::CarriedState;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_foundation::NumberOrIr;
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};

use crate::loadout_wire::{HostGear, carried_to_wire, check_join_loadout};

fn vocab() -> ResourceVocabulary {
    ResourceVocabulary {
        resources: vec![
            ResourceDeclaration {
                name: "plasma".to_string(),
                max: NumberOrIr::Literal(100.0),
                refill: Some(ResourceRefillDeclaration {
                    per_second: NumberOrIr::Literal(25.0),
                    delay_ms: NumberOrIr::Literal(600.0),
                }),
            },
            ResourceDeclaration {
                name: "shells".to_string(),
                max: NumberOrIr::Literal(50.0),
                refill: None,
            },
            ResourceDeclaration {
                name: "cash".to_string(),
                max: NumberOrIr::Literal(999_999.0),
                refill: None,
            },
        ],
    }
}

#[test]
fn refill_starts_full_others_use_loadout_reserve_and_unspent_cash_persists_across_save_level_join()
{
    let vocab = vocab();
    let mut reserve = AmmoReserve::from_vocabulary(&vocab);
    // Refilling resource starts full and ignores loadout reserve seeding.
    assert_eq!(reserve.available("plasma"), 100);
    reserve.seed_loadout_reserve("plasma", 10);
    assert_eq!(reserve.available("plasma"), 100);
    // Non-refilling resource takes loadout reserve.
    reserve.seed_loadout_reserve("shells", 16);
    assert_eq!(reserve.available("shells"), 16);
    // Cash (which no weapon spends) starts at 0 and keeps granted value.
    reserve.credit_capped("cash", 350, 999_999);
    assert_eq!(reserve.available("cash"), 350);

    // Save round-trip preserves cash alongside shells and plasma.
    let carried = CarriedState {
        reserve: reserve.clone(),
        ..Default::default()
    };
    let record = crate::scripting::save_files::LoadoutRecord::from_carried(Some(&carried));
    let mut warnings = Vec::new();
    let restored = record.to_carried(&mut warnings).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(restored.reserve.available("cash"), 350);
    assert_eq!(restored.reserve.available("shells"), 16);
    assert_eq!(restored.reserve.available("plasma"), 100);

    // Level-change restore keeps cash.
    let mut next_level = AmmoReserve::from_vocabulary(&vocab);
    next_level.restore_carried(&restored.reserve, &vocab, false);
    assert_eq!(next_level.available("cash"), 350);

    // Join check keeps registered unspent cash even when no weapon references it.
    let descriptors: Vec<EntityTypeDescriptor> = Vec::new();
    let defense = DefenseVocabulary::default();
    let gear = HostGear::new(&descriptors, &defense, &vocab, &[]);
    let wire = carried_to_wire(Some(&carried)).unwrap();
    let mut join_warnings = Vec::new();
    let checked = check_join_loadout(&wire, &gear, &mut join_warnings).unwrap();
    assert!(join_warnings.is_empty(), "{join_warnings:?}");
    assert_eq!(checked.reserve.available("cash"), 350);
    assert_eq!(checked.reserve.available("shells"), 16);
    assert_eq!(checked.reserve.available("plasma"), 100);
}
