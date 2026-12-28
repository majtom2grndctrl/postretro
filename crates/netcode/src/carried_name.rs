// Declared names on the presentation lane, held to the length the wire takes.
// See: context/lib/networking.md §Presentation events vs. replicated state

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use postretro_net::wire;

/// `name` as `carrier` sends it. One the wire refuses is left out alone, with
/// one warning a name, so whatever else is carried beside it still goes.
/// `what` says what the name names.
pub(crate) fn carried_name(carrier: &str, what: &str, name: Option<&str>) -> Option<String> {
    static WARNED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let name = name?;
    if wire::presentation_name_fits(name) {
        return Some(name.to_owned());
    }
    let mut warned = WARNED.lock().unwrap_or_else(PoisonError::into_inner);
    if !warned.contains(name) {
        warned.insert(name.to_owned());
        log::warn!(
            "[Netcode] {carrier} leave out a {what} name of {} bytes: names are not blank and at most {} bytes",
            name.len(),
            wire::MAX_WEAPON_CUE_NAME_BYTES
        );
    }
    None
}
