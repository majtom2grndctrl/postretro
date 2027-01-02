//! What a run remembers of an item point: by what its item lists, what it asked,
//! and who took from it.

use postretro_entities::components::item_spawn::{
    ItemPointKeys, ItemSpawnComponent, ItemTake, PointPrice,
};
use postretro_entities::slot_table::{
    ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_entities::{DataRegistry, Taker};
use postretro_foundation::{Credits, Seat};

use super::*;
use crate::level_memory::{EmptiedPlaces, forget_for_fresh_start, read_level};
use crate::scripting::save_files::{MapRecord, TakerRecord};

const AT: Vec3 = Vec3::new(3.0, 1.0, -2.0);
const RUNNER: [u8; 16] = [7; 16];

fn slot(persist: bool) -> SlotRecord {
    SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(0.0)),
        range: None,
        persist,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::None,
        per_owner: true,
        accumulate: None,
    })
}

fn mod_of(items: Vec<EntityTypeDescriptor>) -> ScriptCtx {
    let ctx = ScriptCtx::new();
    ctx.data_registry.borrow_mut().entities = items;
    let mut slots = ctx.slot_table.borrow_mut();
    slots.insert("keys.saved".into(), slot(true)).unwrap();
    slots.insert("keys.door".into(), slot(false)).unwrap();
    drop(slots);
    ctx
}

fn raises(slot: &str) -> GiveDescriptor {
    GiveDescriptor::Slot {
        slot: slot.into(),
        amount: NumberOrIr::Literal(1.0),
    }
}

fn item(gives: Vec<GiveDescriptor>) -> EntityTypeDescriptor {
    non_weapon_descriptor("thing", TouchMode::Auto, 1.0, gives)
}

/// What is remembered of a point of `thing` with `keys` that `takers` took from.
fn remembered(
    ctx: &ScriptCtx,
    keys: ItemPointKeys,
    price: PointPrice,
    takers: &[Taker],
) -> MapRecord {
    let mut registry = EntityRegistry::new();
    let point = registry.spawn(Transform {
        position: AT,
        ..Transform::default()
    });
    let component = ItemSpawnComponent {
        item_name: "thing".into(),
        keys,
        price,
        takes: takers
            .iter()
            .map(|&taker| ItemTake {
                taker,
                waited_ticks: 0,
                released: false,
            })
            .collect(),
        ..ItemSpawnComponent::default()
    };
    registry.set_component(point, component).unwrap();
    read_level(
        "arena".into(),
        &registry,
        &TouchSystem::default(),
        &ctx.data_registry.borrow(),
        &ctx.slot_table.borrow(),
    )
}

const GUEST: Taker = Taker::Seat(Seat(1));

#[test]
fn a_take_is_remembered_where_its_item_lists_what_a_save_holds_or_had_a_price() {
    let health = GiveDescriptor::Health {
        amount: NumberOrIr::Literal(25.0),
    };
    let weapon = GiveDescriptor::Weapon {
        weapon: "pistol".into(),
    };
    let priced = PointPrice::Asks {
        amount: 5,
        resource: "cash".into(),
    };
    let kept = ItemPointKeys {
        keep_taken: Some(true),
        ..ItemPointKeys::default()
    };
    let plain = ItemPointKeys::default();
    for (gives, keys, price, expected) in [
        (vec![health], plain, PointPrice::Free, true),
        (vec![weapon], plain, PointPrice::Free, true),
        (vec![raises("keys.saved")], plain, PointPrice::Free, true),
        (vec![raises("keys.door")], plain, PointPrice::Free, false),
        (vec![], plain, PointPrice::Free, false),
        (vec![], plain, priced, true),
        (vec![], kept, PointPrice::Free, true),
    ] {
        let case = format!("{gives:?}, {keys:?}, {price:?}");
        let ctx = mod_of(vec![item(gives)]);
        assert!(
            remembered(&ctx, keys, price.clone(), &[]).is_empty(),
            "{case}: untaken"
        );
        // Whoever took it, for it is gone for all.
        let map = remembered(&ctx, keys, price, &[GUEST]);
        assert_eq!(!map.is_empty(), expected, "{case}");
        if let Some(point) = map.emptied_points.first() {
            assert!(point.takers.is_empty(), "{case}");
            assert_eq!(point.position, AT.to_array());
            assert_eq!(point.keep_taken, keys.keep_taken == Some(true));
        }
    }
}

#[test]
fn a_point_for_each_names_who_took_by_character_or_by_seat() {
    let ctx = mod_of(vec![item(vec![raises("keys.saved")])]);
    let each = ItemPointKeys {
        per_player: Some(true),
        ..ItemPointKeys::default()
    };
    let pawn = Taker::Pawn(EntityRegistry::new().spawn(Transform::default()));
    let takers = [GUEST, pawn, Taker::Character(RUNNER)];
    let map = remembered(&ctx, each, PointPrice::Free, &takers);
    let named = &map.emptied_points[0].takers;
    let seat = TakerRecord::Seat(Seat(1));
    assert_eq!(*named, [seat, TakerRecord::Character(RUNNER)]);
    // No pawn is there again in the next level.
    assert!(remembered(&ctx, each, PointPrice::Free, &[pawn]).is_empty());

    // One that credits everyone gives one take, whatever the point says.
    let mut team = item(vec![raises("keys.saved")]);
    team.touchable.as_mut().unwrap().credits = Credits::Everyone;
    let map = remembered(&mod_of(vec![team]), each, PointPrice::Free, &[GUEST]);
    assert!(map.emptied_points[0].takers.is_empty());
}

#[test]
fn a_fresh_start_forgets_what_its_point_does_not_keep() {
    let ctx = mod_of(vec![item(vec![raises("keys.saved")])]);
    for (keep_taken, kept) in [(None, 0), (Some(false), 0), (Some(true), 1)] {
        let keys = ItemPointKeys {
            keep_taken,
            ..ItemPointKeys::default()
        };
        let mut map = remembered(&ctx, keys, PointPrice::Free, &[GUEST]);
        assert_eq!(map.emptied_points.len(), 1);
        forget_for_fresh_start(&mut map, &ctx.data_registry.borrow());
        assert_eq!(map.emptied_points.len(), kept, "{keep_taken:?}");
    }
}

// Two points of one item in one place are two, and a record answers for one.
#[test]
fn a_record_is_for_one_place_of_its_own_item() {
    let ctx = mod_of(vec![item(vec![raises("keys.saved")])]);
    let map = remembered(&ctx, ItemPointKeys::default(), PointPrice::Free, &[GUEST]);
    let places = || EmptiedPlaces::of(&map, None, &DataRegistry::default()).points;
    assert!(!places().claims("other", AT));
    assert!(!places().claims("thing", AT + Vec3::X * 0.1));
    let mut once = places();
    assert!(once.claims("thing", AT + Vec3::splat(1.0e-5)));
    assert!(!once.claims("thing", AT));
}
