// What cuts a host's swing: the bodies it struck stay struck, no later tick
// sweeps, and its combo is over.

use super::*;
use crate::weapon::execution::cancel_weapon_activations;
use postretro_foundation::{MovementState, PlayerMovementComponent, StrikeTimings};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};

// Pinned ordering P15, on a host.
#[test]
fn a_cut_swing_keeps_its_victims_and_sweeps_no_more() {
    type Cut = fn(&mut Host);
    let cuts: [(&str, Cut); 6] = [
        ("a switch", |host| {
            for slot in [GUN, BLADE] {
                host.step(Hands {
                    select: Some(slot),
                    ..OPEN
                });
            }
        }),
        ("a drop", |host| {
            host.step(Hands { drop: true, ..OPEN });
        }),
        ("a death", |host| {
            host.set_health(0.0);
            host.step(OPEN);
            host.set_health(100.0);
        }),
        ("a vault", |host| host.vault_until(11)),
        ("a hot reload", |host| {
            host.hot_reload(blade_with(|blade| blade["damage"] = json!(31)));
        }),
        ("a level change", |host| {
            cancel_weapon_activations(&mut host.ctx.registry.borrow_mut());
        }),
    ];
    for (what, cut) in cuts {
        let mut host = Host::new(blade());
        let struck = host.body(1.0);
        host.tap(8, &[0]);
        assert!((host.damage(struck) - 30.0).abs() < 1e-3, "fixture: struck");
        cut(&mut host);
        assert_eq!(host.weapon(BLADE).state.activation_cursor(), None, "{what}");
        let newcomer = host.body(1.0);
        // A press where the chain would have been open, then one recovered.
        host.tap(RECOVERY + 5, &[OPENS + 2]);
        assert!((host.damage(struck) - 30.0).abs() < 1e-3, "{what}");
        assert_eq!(host.damage(newcomer), 0.0, "{what}: no later sweep");
        assert_eq!(host.started(), [(0, 0)], "{what} ends the combo");
    }
}

#[test]
fn retiming_a_strike_cuts_its_swing_and_reinstalling_the_same_timing_does_not() {
    let mut host = Host::new(blade());
    host.tap(3, &[0]);
    install_strike_timings(&host.ctx, None);
    assert!(host.weapon(BLADE).state.activation_cursor().is_some());

    let slower: postretro_entities::WeaponDescriptor =
        serde_json::from_value(blade_with(|blade| {
            blade["primary"]["steps"][0]["window"]["endMs"] = json!(240);
        }))
        .unwrap();
    let mut table = StrikeTimings::default();
    table.add_weapon("blade", &slower, &|_| None);
    let role = host.ctx.owner_slot_writes_enabled.clone();
    host.ctx
        .registry
        .borrow_mut()
        .set_strike_timings(table, role);
    assert_eq!(host.weapon(BLADE).state, WieldableState::Idle);

    // The next swing runs the table's window, not the descriptor's.
    let start = RECOVERY + 5;
    let swept = host.sweeps(start + 20, taps(&[start], &[]));
    assert_eq!(swept, (start + 7..=start + 14).collect::<Vec<_>>());
}

#[test]
fn a_connected_client_keeps_the_timing_its_weapon_was_given() {
    let mut host = Host::new(blade());
    host.ctx.owner_slot_writes_enabled.set(false);
    host.ctx
        .data_registry
        .borrow_mut()
        .upsert_entity_type(weapon_type(
            "blade",
            blade_with(|blade| blade["primary"]["steps"][0]["swingMs"] = json!(900)),
        ));
    install_strike_timings(&host.ctx, None);
    host.step(OPEN);
    let weapon = host.weapon(BLADE);
    let combo = weapon.activation_programs.primary.unwrap();
    assert_eq!(combo.strikes[0].timing.swing_ms, 400);
}

impl Host {
    /// Replace the blade's descriptor the way a hot reload commits it.
    pub(super) fn hot_reload(&mut self, blade: Value) {
        let old = self.ctx.data_registry.borrow().entities.clone();
        let mut new = old.clone();
        let edited = weapon_type("blade", blade);
        let index = new
            .iter()
            .position(|descriptor| descriptor.canonical_name == edited.canonical_name)
            .unwrap();
        new[index] = edited;
        self.commit(&old, new);
    }

    pub(super) fn commit(&mut self, old: &[EntityTypeDescriptor], new: Vec<EntityTypeDescriptor>) {
        let plan = plan_descriptor_refresh(old, &new, &self.ctx.registry.borrow());
        apply_descriptor_refresh_plan(&plan, &mut self.ctx.registry.borrow_mut()).unwrap();
        self.ctx
            .data_registry
            .borrow_mut()
            .replace_entity_types(new);
        WeaponSpeeds::install(&self.ctx);
        install_strike_timings(&self.ctx, None);
    }

    pub(super) fn set_health(&mut self, current: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let health = HealthComponent {
            max: 100.0,
            current,
            hitbox: None,
            death_handled: false,
            pending_kill_credit: None,
            zone_multipliers: Default::default(),
            contributor_ledger: Default::default(),
        };
        registry.set_component(self.pawn, health).unwrap();
    }

    pub(super) fn vault_until(&mut self, end: u32) {
        self.vault_with(end, |_| OPEN);
    }

    /// Vault with fire refused from this tick to just before `end`. The world
    /// has no ledge, so each tick re-arms the vault movement would abort.
    pub(super) fn vault_with(&mut self, end: u32, hands: impl Fn(u32) -> Hands) {
        while self.tick < end {
            self.set_movement(MovementState::Vault {
                elapsed_ms: 16.0,
                target: Vec3::new(1.0, 1.0, 0.0),
                start_offset: Vec3::ZERO,
                mover: None,
                entry_speed: 0.0,
            });
            self.step(hands(self.tick));
        }
        self.set_movement(MovementState::Normal);
    }

    fn set_movement(&mut self, state: MovementState) {
        let mut registry = self.ctx.registry.borrow_mut();
        let mut movement = registry
            .get_component::<PlayerMovementComponent>(self.pawn)
            .unwrap()
            .clone();
        movement.vault = Some(postretro_foundation::VaultParams {
            max_height: 1.6,
            swim_max_height: 0.9,
            duration_ms: 320.0,
            from: Default::default(),
            allow_fire: false,
        });
        movement.movement_state = state;
        registry.set_component(self.pawn, movement).unwrap();
    }
}
