//! A dialog's `onCommit` that asks, whichever machine named it.

use super::*;

/// Commit the dialog on top of `who`'s screen.
fn commit(party: &mut Party, who: Who) {
    assert_eq!(menus_of(party, who).last().unwrap(), "confirm", "{who:?}");
    on_machine_of(party, who, |app| press_at(app, "confirm", "ok"));
}

#[test]
fn a_dialog_asks_the_host_on_commit_for_whoever_commits_it() {
    for (who, other) in [(Who::Host, Who::Guest(NEAR)), (Who::Guest(NEAR), Who::Host)] {
        let mut party = open(&[NEAR]);
        hold(&party, who, "cash", 50);
        hold(&party, other, "cash", 50);

        // One the host opened, whose commit crossed the wire to a guest.
        stand_at(&mut party, who, on_plate("desk"));
        party.frames(12);
        assert!(menus_of(&party, other).is_empty(), "{who:?}");
        assert_eq!(counts(&party, who, ["cash", "slugs"]), [50, 0], "{who:?}");
        commit(&mut party, who);
        party.frames(4);
        assert!(menus_of(&party, who).is_empty(), "{who:?}: it closes");
        assert_eq!(counts(&party, who, ["cash", "slugs"]), [0, 8], "{who:?}");
        assert_eq!(counts(&party, other, ["cash", "slugs"]), [50, 0]);

        // One their own button opened, whose commit is a request.
        press_shop(&mut party, who, "offerLamp");
        commit(&mut party, who);
        party.frames(4);
        let lamps = [who, other].map(|who| own(&party, who, "skills.lamp"));
        assert_eq!(lamps, [1.0, 0.0], "{who:?}");
    }
}
