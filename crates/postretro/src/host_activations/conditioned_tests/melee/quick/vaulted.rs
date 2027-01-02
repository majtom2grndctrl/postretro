// A fire-blocking vault after a strike has finished, with its combo still open.

use super::*;

/// Play `hands` to tick `end`, vaulting over the ten ticks from `vault` on both
/// peers.
fn vault_through(joined: &mut Joined, vault: u32, end: u32, hands: impl Fn(u32) -> Hands) {
    let vault = vault..vault + 10;
    let pawn = joined.fixture.local_actors.pawn;
    joined.fixture.vault_ticks = Some(START + vault.start..START + vault.end);
    while joined.tick < end {
        let vaulting = vault.contains(&joined.tick);
        set_vault(
            &mut joined.fixture.local.borrow_mut(),
            pawn,
            vaulting,
            false,
        );
        joined.step(hands(joined.tick));
    }
}

/// The chained knife for quick melee, or in hand.
fn combo(link: LinkConfig, lane: ActivationLane) -> Joined {
    let knife = put_away::chained_knife();
    if lane == QUICK {
        Joined::armed(link, rifle(), None, knife)
    } else {
        Joined::holding(link, weapon(knife))
    }
}

fn press_on(lane: ActivationLane, presses: [u32; 2]) -> impl Fn(u32) -> Hands {
    move |tick| match (presses.contains(&tick), lane) {
        (false, _) => OPEN,
        (true, QUICK) => STAB,
        (true, _) => FIRE,
    }
}

// Regression: the host kept the combo its client's vault had ended, and refused the
// next start for not continuing it.
#[test]
fn conditioned_vault_ends_a_finished_strikes_combo_on_both_peers() {
    for link in links() {
        for lane in [QUICK, PRIMARY] {
            let mut joined = combo(link, lane);
            vault_through(&mut joined, 25, 80, press_on(lane, [0, 50]));
            joined.assert_both_ran(&[(0, lane), (50, lane)]);
            let strikes = joined.fixture.declared_strikes();
            assert_eq!(strikes, [(START, 0), (START + 50, 0)], "{lane:?}");
        }
    }
}

#[test]
fn conditioned_start_made_before_a_vault_and_delivered_after_continues_its_combo() {
    const VAULT: u32 = 21;
    // The first strike begins on the host some twenty ticks late, so it is still
    // live when the vault's first tick resolves, and the next start waits.
    let [quick, slow] = links();
    // Of this link's draws, ones that bring the vault's first tick through the
    // burst that ends the stall.
    let quick = LinkConfig {
        seed: 0x1504,
        ..quick
    };
    for (link, stall) in [(quick, 22), (slow, 21)] {
        for lane in [QUICK, PRIMARY] {
            let mut joined = combo(link, lane);
            let hands = press_on(lane, [0, 20]);
            joined.fixture.stall_uplink();
            vault_through(&mut joined, VAULT, stall, &hands);
            joined.fixture.end_stall();
            vault_through(&mut joined, VAULT, 100, &hands);
            joined.settle();
            let vaulted = resolved_on(&joined.fixture, START + VAULT);
            let vaulted = vaulted.expect("fixture: the vault's first tick resolves");
            let continued = joined.fired().nth(1).expect("the start is admitted");
            assert!(continued.fire_tick > vaulted, "fixture: it comes late");
            assert_eq!(joined.admitted(), [(0, lane), (20, lane)], "{link:?}");
            let strikes = joined.fixture.declared_strikes();
            assert_eq!(strikes, [(START, 0), (START + 20, 1)]);
        }
    }
}
