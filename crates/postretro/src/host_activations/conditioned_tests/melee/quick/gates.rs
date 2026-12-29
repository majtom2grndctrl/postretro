// The pawn's own gates on a client's quick melee: life and vaults.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Blocked {
    Dead,
    Vaulting,
}

const BLOCKED: std::ops::Range<u32> = 10..30;

fn kill(registry: &RefCell<EntityRegistry>, pawn: EntityId) {
    let mut registry = registry.borrow_mut();
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.current = 0.0;
    registry.set_component(pawn, health).unwrap();
}

/// Close `blocked` on the client from [`BLOCKED`]'s first tick, and on the host
/// as it resolves that tick.
fn close(joined: &mut Joined, blocked: Blocked) {
    let pawn = joined.fixture.local_actors.pawn;
    match blocked {
        Blocked::Dead => {
            if joined.tick == BLOCKED.start {
                kill(&joined.fixture.local, pawn);
            }
            if joined.fixture.about_to_resolve(START + BLOCKED.start) {
                kill(&joined.fixture.host, joined.fixture.host_actors.pawn);
            }
        }
        Blocked::Vaulting => {
            let vaulting = BLOCKED.contains(&joined.tick);
            set_vault(
                &mut joined.fixture.local.borrow_mut(),
                pawn,
                vaulting,
                false,
            );
        }
    }
}

fn empty_the_hand(joined: &Joined) {
    let fixture = &joined.fixture;
    for (registry, pawn) in [
        (&fixture.host, fixture.host_actors.pawn),
        (&fixture.local, fixture.local_actors.pawn),
    ] {
        let mut registry = registry.borrow_mut();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[0] = None;
        registry.set_component(pawn, inventory).unwrap();
    }
}

fn gated(link: LinkConfig, blocked: Blocked, armed: bool) -> Joined {
    let mut joined = Joined::holding(link, rifle());
    if !armed {
        empty_the_hand(&joined);
    }
    if blocked == Blocked::Vaulting {
        joined.fixture.vault_ticks = Some(START + BLOCKED.start..START + BLOCKED.end);
    }
    joined
}

#[test]
fn conditioned_quick_press_swings_nothing_dead_or_in_a_vault_that_blocks_fire() {
    for link in links() {
        for blocked in [Blocked::Dead, Blocked::Vaulting] {
            for armed in [true, false] {
                let mut joined = gated(link, blocked, armed);
                while joined.tick < 80 {
                    close(&mut joined, blocked);
                    let pressed = [2, 15, 50].contains(&joined.tick);
                    joined.step(Hands {
                        quick: pressed && (joined.tick != 2 || blocked == Blocked::Dead),
                        ..OPEN
                    });
                }
                let ran = match blocked {
                    // Before the pawn died, and no tick after.
                    Blocked::Dead => [(2, QUICK)],
                    Blocked::Vaulting => [(50, QUICK)],
                };
                joined.assert_both_ran(&ran);
            }
        }
    }
}

#[test]
fn conditioned_forged_quick_start_dead_or_in_a_vault_is_refused() {
    for link in links() {
        for blocked in [Blocked::Dead, Blocked::Vaulting] {
            for armed in [true, false] {
                let mut joined = gated(link, blocked, armed);
                while joined.tick < 15 {
                    close(&mut joined, blocked);
                    joined.step(OPEN);
                }
                joined.forge(quick(15));
                while joined.tick < 60 {
                    close(&mut joined, blocked);
                    joined.step(OPEN);
                }
                joined.assert_refused(quick(15));
            }
        }
    }
}

#[test]
fn conditioned_quick_melee_swings_with_an_empty_hand() {
    for link in links() {
        let mut joined = Joined::holding(link, rifle());
        empty_the_hand(&joined);
        joined.play(40, taps(&[0, RECOVERY - 1, RECOVERY + 10]));
        // The second press waits one tick for the recovery.
        joined.assert_both_ran(&[(0, QUICK), (RECOVERY, QUICK)]);
        near(joined.fixture.damage(), 2.0 * KNIFE_DAMAGE);
    }
}
