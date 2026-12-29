// Tests: a client names its shots' damage types from its own descriptors, which
// the host's tuning row leaves out.
// See: context/lib/networking.md

use super::glow::{joined_by, launcher, row_from};
use super::*;
use postretro_foundation::AuthoredHandle;
use postretro_foundation::defense::HandleRef;

fn damage_type(name: &str) -> Option<AuthoredHandle> {
    Some(AuthoredHandle::from_handle(&HandleRef::DamageType {
        name: name.to_string(),
    }))
}

fn named(weapon: &WeaponComponent, mode: Option<u8>) -> Option<&str> {
    weapon.effective_in(mode).damage_type
}

#[test]
fn a_client_keeps_its_own_damage_types_through_the_hosts_rows() {
    let mut local = launcher(None);
    local.damage_type = damage_type("kinetic");
    local.modes[0].damage_type = damage_type("shock");

    // Alike but for the type, which no row carries.
    let mut host = launcher(None);
    let same = row_from(&host);
    assert!(net_wieldable_gameplay_matches(
        &WeaponComponent::from_descriptor(&local),
        &same
    ));

    host.range = 99.0;
    let tuned = row_from(&host);
    host.modes.clear();
    let without_mode = row_from(&host);
    let weapon = joined_by(&local, &[&same, &tuned]);
    assert_eq!(weapon.range, 99.0);
    assert_eq!(named(&weapon, None), Some("kinetic"));
    assert_eq!(named(&weapon, Some(0)), Some("shock"));
    // A row that drops the mode and one that restores it lose neither name.
    let weapon = joined_by(&local, &[&without_mode, &tuned]);
    assert_eq!(named(&weapon, Some(0)), Some("shock"));

    // A mode naming none deals the weapon's.
    local.modes[0].damage_type = None;
    let weapon = joined_by(&local, &[&tuned]);
    assert_eq!(named(&weapon, Some(0)), Some("kinetic"));
}
