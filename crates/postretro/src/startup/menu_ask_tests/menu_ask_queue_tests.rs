use log::Level;
use postretro_foundation::asks::Ask;
use postretro_test_log_capture::LogCapture;

use super::*;

#[test]
fn hundred_guest_asks_cap_at_sixty_four_with_one_warning_without_dropping_other_player() {
    let (greedy, other) = (Who::Guest(NEAR), Who::Guest(FAR));
    let mut party = open(&[NEAR, FAR]);
    let log = LogCapture::start();
    for who in [greedy, other, Who::Host] {
        hold(&party, who, "cash", 500);
    }
    // The last of them in a shop's own order, so a bound that kept the newest
    // would sell a snack.
    on_machine_of(&mut party, greedy, |app| {
        for index in 0..100 {
            let name = if index < 64 { "penny" } else { "snack" };
            app.raise_ask(Ask::transaction(name));
        }
    });
    press_shop(&mut party, other, "vend");
    press_shop(&mut party, Who::Host, "vend");
    party.frame();

    let seen = ["cash", "xp", "snacks", "slugs"];
    assert_eq!(counts(&party, greedy, seen), [436, 64, 0, 0]);
    assert_eq!(counts(&party, other, seen), [450, 0, 0, 8]);
    assert_eq!(counts(&party, Who::Host, seen), [450, 0, 0, 8]);
    log.assert_logged_once(Level::Warn, "are dropped");
    party.frames(6);
    assert_eq!(counts(&party, greedy, seen), [436, 64, 0, 0]);
}
