// A client whose guns each name what quick melee swings while they are in hand.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::put_away::{select, two_guns};
use super::*;
use postretro_entities::components::inventory::HandQuickMelee;

const BUTT_DAMAGE: f32 = 45.0;
/// The first gun swings the player's knife and the second its own butt.
const KNIFE_GUN: usize = 0;
const BUTT_GUN: usize = 1;

/// As slow as the knife.
fn butt() -> WeaponDescriptor {
    let mut butt = knife_json();
    butt["damage"] = json!(BUTT_DAMAGE);
    weapon(butt)
}

fn delayed_link() -> LinkConfig {
    let [_, delayed] = links();
    delayed
}

/// Returns the host's butt too.
fn knife_and_butt(link: LinkConfig) -> (Joined, EntityId) {
    let mut joined = two_guns(link, knife_json());
    let butt = joined.fixture.equip(&butt(), "butt", |inventory, weapon| {
        inventory.hand_quick_melee[KNIFE_GUN] = HandQuickMelee::Pawns;
        inventory.hand_quick_melee[BUTT_GUN] = HandQuickMelee::Weapon(weapon);
    });
    (joined, butt)
}

/// Each start the host fired with a quick weapon, and the weapon.
fn swung(joined: &Joined) -> Vec<(u32, EntityId)> {
    joined
        .fired()
        .filter(|shot| shot.shot_id.lane == QUICK)
        .map(|shot| (shot.shot_id.start_tick - START, shot.weapon))
        .collect()
}

#[test]
fn conditioned_each_gun_swings_its_own_quick_weapon_from_the_tick_after_a_switch() {
    // The switch cuts the first stab, or comes once it has struck and while the knife
    // recovers. The butt waits for neither. Stalled, the host hears of each start from
    // a command made with the other gun in hand.
    for (switch, stalled, knife_strikes) in [(1, true, 1.0), (LIVE + 2, false, 2.0)] {
        let (mut joined, butt) = knife_and_butt(delayed_link());
        let knife = joined.knife;
        if stalled {
            joined.fixture.stall_uplink();
        }
        let play = |tick: u32| match tick {
            0 | 61 => STAB,
            60 => select(KNIFE_GUN),
            _ if tick == switch => select(BUTT_GUN),
            _ if tick == switch + 1 => STAB,
            _ => OPEN,
        };
        joined.play(switch + 5, play);
        joined.fixture.end_stall();
        joined.play(100, play);
        joined.settle();
        let starts = [(0, knife), (switch + 1, butt), (61, knife)];
        assert_eq!(joined.sent(), starts.map(|(tick, _)| (tick, QUICK)));
        assert_eq!(swung(&joined), starts, "switch {switch}");
        assert_eq!(joined.fixture.lane_refusals, [], "switch {switch}");
        near(
            joined.fixture.damage(),
            knife_strikes * KNIFE_DAMAGE + BUTT_DAMAGE,
        );
    }
}

// Each peer reads its own content, and the host's judges.
#[test]
fn conditioned_a_client_that_swings_another_weapon_deals_the_hosts_damage() {
    let (mut joined, butt) = knife_and_butt(delayed_link());
    {
        let pawn = joined.fixture.local_actors.pawn;
        let mut registry = joined.fixture.local.borrow_mut();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.hand_quick_melee[BUTT_GUN] = HandQuickMelee::Pawns;
        registry.set_component(pawn, inventory).unwrap();
    }
    joined.play(40, |tick| match tick {
        0 => select(BUTT_GUN),
        1 => STAB,
        _ => OPEN,
    });
    joined.assert_both_ran(&[(1, QUICK)]);
    assert_eq!(swung(&joined), [(1, butt)]);
    near(joined.fixture.damage(), BUTT_DAMAGE);
}
