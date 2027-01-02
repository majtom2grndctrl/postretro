use postretro_net::wire::ServerControlMessage;

use super::*;

/// The cash in the character `id` was last sent to save.
fn saved_cash(party: &Party, id: u64) -> Option<u32> {
    let received = party.relay.received(id);
    let loadout = received.iter().rev().find_map(|message| match message {
        ServerControlMessage::FinalCharacter { loadout, .. } => Some(loadout.clone()),
        _ => None,
    })??;
    let cash = loadout.reserve.iter().find(|(name, _)| name == "cash");
    Some(cash.map_or(0, |(_, count)| *count))
}

#[test]
fn p35_guest_buy_and_immediate_leave_is_atomic_with_saved_character() {
    for frames_between in [0, 1] {
        let guest = Who::Guest(NEAR);
        let mut party = open(&[NEAR]);
        hold(&party, guest, "cash", 100);
        press_shop(&mut party, guest, "pass");
        party.frames(frames_between);
        assert!(party.relay.client(NEAR).request_final_character());
        party.until("the character is sent", |party| {
            saved_cash(party, NEAR).is_some()
        });
        party.frames(4);

        let left = (saved_cash(&party, NEAR), shared(&party, "stock.pass"));
        let paid = frames_between > 0;
        let whole = if paid {
            (Some(0), 1.0)
        } else {
            (Some(100), 0.0)
        };
        assert_eq!(left, whole, "{frames_between} frames between");

        // Pressed again with the character already on its way.
        hold(&party, guest, "cash", 100);
        press_shop(&mut party, guest, "vend");
        party.frames(4);
        assert_eq!(counts(&party, guest, ["cash", "slugs"]), [100, 0]);
    }
}
