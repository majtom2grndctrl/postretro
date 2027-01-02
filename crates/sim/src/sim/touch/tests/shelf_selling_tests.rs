//! Items for sale where they stand: whom a press buys for, what it blocks, and
//! what it costs.

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::item_spawn::{ItemPointKeys, ItemSpawnComponent, PointPrice};
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{
    AmmoReserve, EntityId, EntityRegistry, SaleAttempt, SaleOf, Taker, TouchMode, Transform,
};
use postretro_foundation::{
    GiveDescriptor, IrNode, IrValue, LifeStateProfile, PlayerMovementComponent, enter_life_state,
};

use super::dropped_scene::{Press, REACH, Scene};
use super::item_point_tests::{health, hurt};
use super::switches::{BOTH, NEITHER, Switches};
use super::{
    health_give, install_resource_limits, non_weapon_descriptor, resource_give, spawn_give_item,
};
use crate::alloc_probe::AllocSnapshot;
use crate::item_spawner::{
    ItemSpawnResolution, Price, fire_item_spawn_member, resolve_item_spawns_for_level,
};

/// Level with the eyes of the scene's players, who look along -Z.
const EYE_Y: f32 = 1.8;

const ONCE_EACH: ItemPointKeys = ItemPointKeys {
    respawn_ms: None,
    per_player: Some(true),
    keep_taken: None,
};

/// A metre from the first player's eye, `degrees` to the right of their sight.
fn off_sight(degrees: f32) -> Vec3 {
    let angle = degrees.to_radians();
    Vec3::new(angle.sin(), EYE_Y, -angle.cos())
}

/// Something for sale on a point of its own.
struct Shelf {
    point: EntityId,
    name: String,
}

impl Shelf {
    /// A shelf a tick after its level loaded.
    fn stock(scene: &mut Scene, name: &str, price: u32, at: Vec3) -> Self {
        Self::stock_with(scene, name, price, at, ItemPointKeys::default())
    }

    fn stock_with(
        scene: &mut Scene,
        name: &str,
        price: u32,
        at: Vec3,
        keys: ItemPointKeys,
    ) -> Self {
        let mut registry = scene.ctx.registry.borrow_mut();
        let point = registry.spawn(Transform {
            position: at,
            ..Transform::default()
        });
        let component = ItemSpawnComponent {
            item_name: name.into(),
            keys,
            price: PointPrice::Asks {
                amount: price,
                resource: "cash".into(),
            },
            ..ItemSpawnComponent::default()
        };
        registry.set_component(point, component).unwrap();
        // This point alone: an earlier shelf keeps what is left on it.
        let mut resolution = ItemSpawnResolution::default();
        let descriptors = &scene.descriptors;
        resolution.resolve(&mut registry, descriptors, None, &scene.spawns, true, point);
        resolution.finish(descriptors, None, &scene.spawns);
        Self {
            point,
            name: name.into(),
        }
    }

    fn item(&self, scene: &Scene) -> Option<EntityId> {
        let registry = scene.ctx.registry.borrow();
        let point = registry.get_component::<ItemSpawnComponent>(self.point);
        point.unwrap().active_item
    }

    fn attempt(&self, pawn: EntityId, sold: bool) -> SaleAttempt {
        SaleAttempt {
            pawn,
            of: SaleOf::Item(self.name.clone()),
            sold,
        }
    }
}

/// Let everybody carry cash and shells, and start them with `cash`.
fn fund(scene: &Scene, cash: u32) {
    let mut registry = scene.ctx.registry.borrow_mut();
    install_resource_limits(
        &mut registry,
        &[("cells", 999.0), ("shells", 999.0), ("cash", 999.0)],
    );
    for &pawn in &scene.pawns {
        let mut reserve = AmmoReserve::from_vocabulary(registry.resources());
        reserve.set_exact("cash", cash);
        registry.set_component(pawn, reserve).unwrap();
    }
}

fn set(registry: &mut EntityRegistry, pawn: EntityId, resource: &str, count: u32) {
    let mut reserve = registry.get_component::<AmmoReserve>(pawn).unwrap().clone();
    reserve.set_exact(resource, count);
    registry.set_component(pawn, reserve).unwrap();
}

fn hold(scene: &Scene, pawn: EntityId, resource: &str, count: u32) {
    set(&mut scene.ctx.registry.borrow_mut(), pawn, resource, count);
}

fn count(scene: &Scene, pawn: EntityId, resource: &str) -> u32 {
    let registry = scene.ctx.registry.borrow();
    let reserve = registry.get_component::<AmmoReserve>(pawn).unwrap();
    reserve.available(resource)
}

/// What was tried since the last look.
fn tried(scene: &Scene) -> Vec<SaleAttempt> {
    scene.ctx.sales.borrow_mut().take_attempts()
}

/// Have `name` be a `press` item that gives `gives`, by `take_when` if any.
fn supply(scene: &mut Scene, name: &str, gives: Vec<GiveDescriptor>, take_when: Option<bool>) {
    let mut item = non_weapon_descriptor(name, TouchMode::Press, REACH, gives);
    item.touchable.as_mut().unwrap().take_when = take_when.map(|value| IrNode::Const {
        value: IrValue::Bool(value),
    });
    scene.descriptors.push(item);
}

fn set_health(registry: &mut EntityRegistry, pawn: EntityId, current: f32) {
    let health = registry.get_component::<HealthComponent>(pawn).unwrap();
    let health = HealthComponent {
        current,
        ..health.clone()
    };
    registry.set_component(pawn, health).unwrap();
}

#[test]
fn priced_shotgun_prompt_cant_afford_blocks_trigger_when_full_leave_and_trade_wieldable_purchase() {
    let mut switches = Switches::new(WhenFull::Leave, 1);
    let pawn = switches.scene.pawns[0];
    fund(&switches.scene, 399);
    let shelf = Shelf::stock(&mut switches.scene, "shotgun", 400, off_sight(0.0));
    let shotgun = shelf.item(&switches.scene).expect("stocked");

    // Short of the price it is still what the press is for.
    switches.press(&[]);
    let chosen = switches.choice().by_use.unwrap();
    assert_eq!((chosen.item, chosen.trades), (shotgun, false));
    let price = Price {
        amount: 400,
        resource: 2,
    };
    assert_eq!(chosen.price, Some(price));
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert!(switches.scene.on_floor(shotgun));
    assert_eq!(count(&switches.scene, pawn, "cash"), 399);
    assert_eq!(tried(&switches.scene), [shelf.attempt(pawn, false)]);

    hold(&switches.scene, pawn, "cash", 400);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [shotgun]);
    assert_eq!(count(&switches.scene, pawn, "cash"), 0);
    assert_eq!(tried(&switches.scene), [shelf.attempt(pawn, true)]);

    // With full slots `use` buys no other, and works nothing behind it.
    let shelf = Shelf::stock(&mut switches.scene, "rifle", 400, off_sight(0.0));
    let rifle = shelf.item(&switches.scene).unwrap();
    hold(&switches.scene, pawn, "cash", 400);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [shotgun]);
    assert_eq!(tried(&switches.scene), [shelf.attempt(pawn, false)]);

    // `trade_wieldable` does, for who can pay.
    let offered = switches.choice().by_trade.unwrap();
    assert_eq!((offered.item, offered.trades), (rifle, true));
    assert_eq!(offered.price, Some(price));
    hold(&switches.scene, pawn, "cash", 399);
    switches.press(&[(pawn, Press::Trade)]);
    assert_eq!(switches.scene.carried(pawn), [shotgun]);
    assert_eq!(count(&switches.scene, pawn, "cash"), 399);
    assert_eq!(tried(&switches.scene), [shelf.attempt(pawn, false)]);
    hold(&switches.scene, pawn, "cash", 400);
    switches.press(&[(pawn, Press::Trade)]);
    assert_eq!(switches.scene.carried(pawn), [rifle]);
    assert!(switches.scene.on_floor(shotgun));
    assert_eq!(count(&switches.scene, pawn, "cash"), 0);
    assert_eq!(tried(&switches.scene), [shelf.attempt(pawn, true)]);
}

#[test]
fn a_press_for_something_useless_to_the_player_costs_nothing_and_works_no_switch() {
    for useless in ["medkit", "refusal", "pistol"] {
        let mut switches = Switches::new(WhenFull::Leave, 3);
        let pawn = switches.scene.pawns[0];
        fund(&switches.scene, 500);
        hurt(&switches.scene, pawn);
        set_health(&mut switches.scene.ctx.registry.borrow_mut(), pawn, 100.0);
        switches.scene.give(pawn, "pistol");
        supply(&mut switches.scene, "medkit", vec![health_give(25.0)], None);
        let shells = vec![resource_give("shells", 8.0)];
        supply(&mut switches.scene, "refusal", shells, Some(false));
        let shelf = Shelf::stock(&mut switches.scene, useless, 50, off_sight(0.0));
        let item = shelf.item(&switches.scene).expect("stocked");

        assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER, "{useless}");
        assert!(switches.scene.on_floor(item), "{useless}");
        assert_eq!(count(&switches.scene, pawn, "cash"), 500, "{useless}");
        let attempts = tried(&switches.scene);
        assert_eq!(attempts, [shelf.attempt(pawn, false)], "{useless}");
    }
}

#[test]
fn priced_take_when_only_narrows_and_priced_key_sells_unless_take_when_false() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 500);
    hurt(&scene, pawn);
    supply(&mut scene, "medkit", vec![health_give(25.0)], Some(true));
    supply(&mut scene, "key", Vec::new(), None);
    supply(&mut scene, "barred_key", Vec::new(), Some(false));

    let medkit = Shelf::stock(&mut scene, "medkit", 50, off_sight(0.0));
    set_health(&mut scene.ctx.registry.borrow_mut(), pawn, 100.0);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [medkit.attempt(pawn, false)]);
    set_health(&mut scene.ctx.registry.borrow_mut(), pawn, 50.0);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [medkit.attempt(pawn, true)]);
    assert_eq!(
        (health(&scene, pawn), count(&scene, pawn, "cash")),
        (75.0, 450)
    );

    let key = Shelf::stock(&mut scene, "key", 50, off_sight(0.0));
    for left in [400, 350] {
        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(tried(&scene), [key.attempt(pawn, true)]);
        assert_eq!(count(&scene, pawn, "cash"), left);
        let mut registry = scene.ctx.registry.borrow_mut();
        fire_item_spawn_member(&mut registry, key.point, &scene.spawns);
    }
    scene.move_to(key.item(&scene).unwrap(), Vec3::new(50.0, 1.0, 50.0));

    let barred = Shelf::stock(&mut scene, "barred_key", 50, off_sight(0.0));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [barred.attempt(pawn, false)]);
    assert_eq!(count(&scene, pawn, "cash"), 350);
}

#[test]
fn p27_same_tick_trigger_spend_or_heal_evaluated_against_live_tick_state() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 400);
    let gun = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
    scene.tick_through(&[(pawn, Press::Use)], |registry| {
        set(registry, pawn, "cash", 350);
    });
    assert_eq!(scene.carried(pawn), []);
    assert_eq!(count(&scene, pawn, "cash"), 350);
    assert_eq!(tried(&scene), [gun.attempt(pawn, false)]);
    scene.move_to(gun.item(&scene).unwrap(), Vec3::new(50.0, 1.0, 50.0));

    hurt(&scene, pawn);
    supply(&mut scene, "medkit", vec![health_give(25.0)], None);
    let medkit = Shelf::stock(&mut scene, "medkit", 50, off_sight(0.0));
    scene.tick_through(&[(pawn, Press::Use)], |registry| {
        set_health(registry, pawn, 100.0);
    });
    assert!(medkit.item(&scene).is_some());
    assert_eq!(count(&scene, pawn, "cash"), 350);
    assert_eq!(tried(&scene), [medkit.attempt(pawn, false)]);
}

#[test]
fn behind_eye_ignored_and_trade_yields_to_switch_while_leave_blocks_switch() {
    for cash in [0, 400] {
        // Behind the player's back, half a metre away.
        let mut switches = Switches::new(WhenFull::Leave, 2);
        let pawn = switches.scene.pawns[0];
        fund(&switches.scene, cash);
        let behind = Vec3::new(0.0, EYE_Y, 0.5);
        Shelf::stock(&mut switches.scene, "shotgun", 400, behind);
        assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH, "{cash} cash");
        assert_eq!(count(&switches.scene, pawn, "cash"), cash);
        assert_eq!(tried(&switches.scene), []);

        for (when_full, worked) in [(WhenFull::Trade, BOTH), (WhenFull::Leave, NEITHER)] {
            let mut switches = Switches::new(when_full, 1);
            let pawn = switches.scene.pawns[0];
            fund(&switches.scene, cash);
            let held = switches.scene.give(pawn, "pistol");
            Shelf::stock(&mut switches.scene, "shotgun", 400, off_sight(0.0));
            assert_eq!(
                switches.press(&[(pawn, Press::Use)]),
                worked,
                "{when_full:?} with {cash} cash"
            );
            assert_eq!(switches.scene.carried(pawn), [held]);
            assert_eq!(count(&switches.scene, pawn, "cash"), cash);
        }
    }
}

/// Regression: the gun looked at yielded to the switch before the look was
/// settled, so the press bought the medkit beside it.
#[test]
fn a_gun_that_yields_to_a_switch_leaves_nothing_beside_it_to_the_press() {
    for (cash, priced) in [(0, true), (500, true), (500, false)] {
        let mut switches = Switches::new(WhenFull::Trade, 1);
        let scene = &mut switches.scene;
        let pawn = scene.pawns[0];
        fund(scene, cash);
        hurt(scene, pawn);
        let held = scene.give(pawn, "pistol");
        supply(scene, "medkit", vec![health_give(25.0)], None);
        let gun = Shelf::stock(scene, "shotgun", 400, off_sight(0.0));
        if priced {
            Shelf::stock(scene, "medkit", 50, off_sight(15.0));
        } else {
            let medkit = scene.descriptors.last().unwrap();
            let mut registry = scene.ctx.registry.borrow_mut();
            spawn_give_item(&mut registry, medkit, off_sight(15.0));
        }
        let case = format!("{cash} cash, a priced medkit: {priced}");

        switches.press(&[]);
        let choice = switches.choice();
        assert_eq!((choice.by_use, choice.world_use), (None, true), "{case}");
        let offered = choice.by_trade.map(|choice| choice.item);
        assert_eq!(offered, gun.item(&switches.scene), "{case}");

        assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH, "{case}");
        let scene = &switches.scene;
        assert_eq!(scene.carried(pawn), [held], "{case}");
        let left = (health(scene, pawn), count(scene, pawn, "cash"));
        assert_eq!(left, (50.0, cash), "{case}");
        assert_eq!(tried(scene), [], "{case}");
    }
}

/// Regression: every frame built each shelf's price and looked its item up by
/// name to learn that nobody had taken anything.
#[test]
fn asking_what_is_hidden_costs_nothing_while_every_shelf_is_full() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 400);
    let shelf = Shelf::stock_with(&mut scene, "shotgun", 400, off_sight(0.0), ONCE_EACH);
    let hidden = |scene: &Scene| {
        let registry = scene.ctx.registry.borrow();
        let data = scene.ctx.data_registry.borrow();
        let probe = AllocSnapshot::arm();
        let hidden = scene.system.hidden_items(&registry, &data);
        let allocations = probe.allocs_since();
        let taker = Taker::of(&registry, pawn);
        (
            allocations,
            hidden.from(taker).into_iter().collect::<Vec<_>>(),
        )
    };
    assert_eq!(hidden(&scene), (0, vec![]));

    scene.tick(&[(pawn, Press::Use)]);
    let (_, gone) = hidden(&scene);
    assert_eq!(gone, [shelf.item(&scene).expect("for the others")]);
}

#[test]
fn away_from_a_switch_use_trades_for_a_gun_it_can_pay_for() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    let pawn = scene.pawns[0];
    fund(&scene, 399);
    let held = scene.give(pawn, "pistol");
    let shelf = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
    let shotgun = shelf.item(&scene).unwrap();
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [held]);
    assert_eq!(tried(&scene), [shelf.attempt(pawn, false)]);
    hold(&scene, pawn, "cash", 400);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [shotgun]);
    assert!(scene.on_floor(held));
    assert_eq!(count(&scene, pawn, "cash"), 0);
}

#[test]
fn twenty_degree_look_cone_boundary_and_priority_over_free_items() {
    for (degrees, in_sight) in [(15.0, true), (19.5, true), (20.5, false), (25.0, false)] {
        let mut switches = Switches::new(WhenFull::Leave, 2);
        let pawn = switches.scene.pawns[0];
        fund(&switches.scene, 400);
        let shelf = Shelf::stock(&mut switches.scene, "shotgun", 400, off_sight(degrees));
        let shotgun = shelf.item(&switches.scene);
        switches.press(&[]);
        let prompted = switches.choice().by_use.map(|choice| choice.item);
        assert_eq!(prompted, shotgun.filter(|_| in_sight), "{degrees}");
        let worked = switches.press(&[(pawn, Press::Use)]);
        assert_eq!(worked, if in_sight { NEITHER } else { BOTH }, "{degrees}");
        let left = count(&switches.scene, pawn, "cash");
        assert_eq!(left, if in_sight { 0 } else { 400 }, "{degrees}");
    }

    for (degrees, cash) in [(25.0, 400), (15.0, 400), (15.0, 0)] {
        let mut scene = Scene::new(WhenFull::Leave, 2);
        let pawn = scene.pawns[0];
        fund(&scene, cash);
        let shelf = Shelf::stock(&mut scene, "shotgun", 400, off_sight(degrees));
        let free = scene.place("pistol", off_sight(-10.0));
        let aside = scene.place("rifle", off_sight(60.0));
        scene.move_to(free, Vec3::new(50.0, 1.0, 50.0));
        scene.tick(&[]);
        let expected = if degrees > 20.0 {
            Some(aside)
        } else {
            shelf.item(&scene)
        };
        assert_eq!(scene.use_prompt(pawn), expected, "{degrees}, {cash} cash");
        // Nearer the line of sight than the shelf item, and still behind it.
        scene.move_to(free, off_sight(-10.0));
        scene.tick(&[]);
        let expected = if degrees > 20.0 {
            Some(free)
        } else {
            shelf.item(&scene)
        };
        assert_eq!(scene.use_prompt(pawn), expected, "{degrees}, {cash} cash");
    }
}

#[test]
fn unaffordable_aimed_gun_blocks_adjacent_affordable_medkit_while_useless_free_item_never_blocks() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 100);
    hurt(&scene, pawn);
    supply(&mut scene, "medkit", vec![health_give(25.0)], None);
    let gun = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
    let medkit = Shelf::stock(&mut scene, "medkit", 50, off_sight(15.0));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [gun.attempt(pawn, false)]);
    assert_eq!(
        (health(&scene, pawn), count(&scene, pawn, "cash")),
        (50.0, 100)
    );

    // Looking at the medkit buys it.
    scene.looks.insert(pawn, (0.0, -15.0_f32.to_radians()));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [medkit.attempt(pawn, true)]);
    assert_eq!(
        (health(&scene, pawn), count(&scene, pawn, "cash")),
        (75.0, 50)
    );

    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 400);
    scene.give(pawn, "pistol");
    scene.place("pistol", off_sight(0.0));
    let gun = Shelf::stock(&mut scene, "shotgun", 400, off_sight(15.0));
    let shotgun = gun.item(&scene);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(tried(&scene), [gun.attempt(pawn, true)]);
    assert!(scene.carried(pawn).contains(&shotgun.unwrap()));
}

/// Two players in line, looking the same way, the first of them nearer.
fn two_buyers(cash: [u32; 2]) -> (Scene, [EntityId; 2]) {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let near = scene.pawns[0];
    let far = scene.add_player(Vec3::new(0.0, 1.3, 1.0), 2);
    fund(&scene, 0);
    for (pawn, cash) in [near, far].into_iter().zip(cash) {
        hold(&scene, pawn, "cash", cash);
    }
    (scene, [near, far])
}

#[test]
fn p13_two_buyers_contention_eligible_buyer_wins_dropped_gun_free_and_per_player_each_pays() {
    for (cash, left, winner) in [([500, 500], [100, 500], 0), ([399, 400], [399, 0], 1)] {
        let (mut scene, pawns) = two_buyers(cash);
        let shelf = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
        let shotgun = shelf.item(&scene).unwrap();
        scene.tick(&pawns.map(|pawn| (pawn, Press::Use)));
        assert_eq!(pawns.map(|pawn| count(&scene, pawn, "cash")), left);
        assert_eq!(scene.carried(pawns[winner]), [shotgun]);
        assert_eq!(scene.carried(pawns[1 - winner]), []);
        let mut attempts = tried(&scene);
        attempts.sort_by_key(|attempt| attempt.pawn);
        let expected = [0, 1].map(|index| shelf.attempt(pawns[index], index == winner));
        assert_eq!(attempts, expected);

        // What was paid for is free once it lies on the floor.
        scene.drop_held(pawns[winner]);
        scene.move_to(shotgun, off_sight(0.0));
        let other = pawns[1 - winner];
        hold(&scene, other, "cash", 0);
        scene.tick(&[]);
        let choice = scene.system.choice(super::PlayerId::Local(other));
        assert_eq!(choice.by_use.map(|choice| choice.price), Some(None));
        scene.tick(&[(other, Press::Use)]);
        assert_eq!(scene.carried(other), [shotgun]);
        assert_eq!(tried(&scene), []);
    }

    let (mut scene, pawns) = two_buyers([400, 900]);
    let at = off_sight(0.0);
    let shelf = Shelf::stock_with(&mut scene, "shotgun", 400, at, ONCE_EACH);
    for _ in 0..2 {
        scene.tick(&pawns.map(|pawn| (pawn, Press::Use)));
    }
    assert_eq!(pawns.map(|pawn| count(&scene, pawn, "cash")), [0, 500]);
    assert!(pawns.iter().all(|&pawn| scene.carried(pawn).len() == 1));
    let sold = pawns.map(|pawn| shelf.attempt(pawn, true));
    assert_eq!(tried(&scene), sold, "once each, and no second try");
    assert!(shelf.item(&scene).is_some());
}

#[test]
fn priced_auto_item_never_sells_on_overlap() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 400);
    let shelf = Shelf::stock(&mut scene, "auto", 400, off_sight(0.0));
    for _ in 0..3 {
        scene.tick(&[]);
    }
    assert_eq!(scene.carried(pawn), []);
    assert_eq!(count(&scene, pawn, "cash"), 400);
    assert_eq!(tried(&scene), []);

    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn).len(), 1);
    assert_eq!(tried(&scene), [shelf.attempt(pawn, true)]);
}

/// The button's half of this is `transaction_net_gain_tests`.
#[test]
fn an_owned_gun_that_gives_back_less_than_it_costs_stays_on_its_shelf() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 0);
    hold(&scene, pawn, "shells", 20);
    scene.give(pawn, "shotgun");
    let gun = scene.descriptor_mut("shotgun").touchable.as_mut().unwrap();
    gun.if_owned = Some(vec![resource_give("shells", 8.0)]);
    let shelf = Shelf::stock(&mut scene, "shotgun", 20, off_sight(0.0));
    let price = PointPrice::Asks {
        amount: 20,
        resource: "shells".into(),
    };
    {
        let mut registry = scene.ctx.registry.borrow_mut();
        let point = registry.get_component::<ItemSpawnComponent>(shelf.point);
        let point = ItemSpawnComponent {
            price,
            ..point.unwrap().clone()
        };
        registry.set_component(shelf.point, point).unwrap();
    }
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(count(&scene, pawn, "shells"), 20);
    assert_eq!(tried(&scene), [shelf.attempt(pawn, false)]);
    assert!(shelf.item(&scene).is_some());
}

#[test]
fn a_dead_or_touch_forbidden_player_is_offered_nothing_for_sale() {
    for forbidden in [false, true] {
        let mut scene = Scene::new(WhenFull::Leave, 2);
        let pawn = scene.pawns[0];
        fund(&scene, 400);
        hurt(&scene, pawn);
        if forbidden {
            let mut registry = scene.ctx.registry.borrow_mut();
            let movement = registry.get_component::<PlayerMovementComponent>(pawn);
            let mut movement = movement.unwrap().clone();
            let profile = LifeStateProfile {
                touch: false,
                ..LifeStateProfile::default()
            };
            enter_life_state(&mut movement, 1, &profile, 1);
            registry.set_component(pawn, movement).unwrap();
        } else {
            set_health(&mut scene.ctx.registry.borrow_mut(), pawn, 0.0);
        }
        let shelf = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(scene.use_prompt(pawn), None, "forbidden: {forbidden}");
        assert_eq!(count(&scene, pawn, "cash"), 400);
        assert!(shelf.item(&scene).is_some());
        assert_eq!(tried(&scene), []);
    }
}

#[test]
fn a_reload_that_takes_the_priced_resource_away_takes_the_item_off_sale() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let pawn = scene.pawns[0];
    fund(&scene, 400);
    let shelf = Shelf::stock(&mut scene, "shotgun", 400, off_sight(0.0));
    install_resource_limits(
        &mut scene.ctx.registry.borrow_mut(),
        &[("cells", 999.0), ("shells", 999.0)],
    );
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(scene.carried(pawn), [], "never given away");
    assert!(shelf.item(&scene).is_some());
}

#[test]
fn a_point_priced_in_an_unregistered_resource_or_unreadably_stays_empty() {
    use postretro_test_log_capture::LogCapture;
    let asks = |resource: &str| PointPrice::Asks {
        amount: 5,
        resource: resource.into(),
    };
    for (price, warnings) in [
        (asks("gems"), 1),
        (asks(""), 1),
        (PointPrice::Unreadable, 0),
    ] {
        let scene = Scene::new(WhenFull::Leave, 2);
        fund(&scene, 400);
        let mut registry = scene.ctx.registry.borrow_mut();
        let point = registry.spawn(Transform::default());
        let component = ItemSpawnComponent {
            item_name: "shotgun".into(),
            price: price.clone(),
            ..ItemSpawnComponent::default()
        };
        registry.set_component(point, component).unwrap();
        let log = LogCapture::start();
        let descriptors = &scene.descriptors;
        resolve_item_spawns_for_level(&mut registry, descriptors, None, &scene.spawns, true);
        let named = "item_spawn @ (0.000, 0.000, 0.000)";
        assert_eq!(
            log.records()
                .iter()
                .filter(|record| record.level == log::Level::Warn && record.message.contains(named))
                .count(),
            warnings,
            "{price:?}"
        );
        fire_item_spawn_member(&mut registry, point, &scene.spawns);
        let point = registry.get_component::<ItemSpawnComponent>(point).unwrap();
        assert_eq!(point.active_item, None, "{price:?}");
    }
}
