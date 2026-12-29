// The pawn's own state: quick melee is fire, so what refuses fire refuses it.

use super::*;

fn hosts() -> [(&'static str, Host); 2] {
    [
        ("a rifle", Host::holding(rifle())),
        ("nothing", Host::empty_handed()),
    ]
}

#[test]
fn a_quick_press_swings_nothing_in_a_vault_or_dead_and_none_is_kept() {
    for (what, mut host) in hosts() {
        host.play(9, |_| OPEN);
        host.vault_with(14, |_| QUICK);
        host.play(40, |_| QUICK);
        assert_eq!(
            host.quick_started(),
            [0u32; 0],
            "{what}: held out of the vault"
        );
    }
    for (what, mut host) in hosts() {
        host.set_health(0.0);
        host.play(3, |_| OPEN);
        host.step(QUICK);
        host.set_health(100.0);
        host.play(40, |_| QUICK);
        assert_eq!(
            host.quick_started(),
            [0u32; 0],
            "{what}: pressed while dead"
        );
    }
}

#[test]
fn a_vault_and_a_death_cut_a_live_quick_swing() {
    type Cut = fn(&mut Host);
    let cuts: [(&str, Cut); 2] = [
        ("a vault", |host| host.vault_until(4)),
        ("a death", |host| {
            host.set_health(0.0);
            host.step(OPEN);
            host.set_health(100.0);
        }),
    ];
    for (cut, cut_by) in cuts {
        for (what, mut host) in hosts() {
            host.play(2, quick_taps(&[0]));
            cut_by(&mut host);
            let body = host.body(1.0);
            host.play(40, |_| OPEN);
            assert_eq!(host.damage(body), 0.0, "{cut} over {what}");
        }
    }
}
