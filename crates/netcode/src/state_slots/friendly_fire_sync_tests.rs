// The live friendly-fire overlay across the host's snapshot record and a client's apply.
// See: context/lib/networking.md §Admission and content parity

use std::sync::Arc;

use log::Level;
use postretro_entities::{
    FactionDescriptor, FactionRegistry, FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor,
    FriendlyFireDispatch, FriendlyFireRowDescriptor, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    PLAYER_FACTION_NAME, ScriptCtx,
};
use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary};
use postretro_net::state_slots::{
    FRIENDLY_FIRE_RECORD_KIND_DELTA, FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE, RawFriendlyFireRecord,
};
use postretro_test_log_capture::LogCapture;

use super::{ClientStateApply, HostStateReplication};
use crate::scripting::state_persistence::{PersistedState, collect_persisted_friendly_fire};
use crate::scripting_systems::system_reactions::apply_set_friendly_fire;

const CLIENT_A: u64 = 1;
const CLIENT_B: u64 = 2;
const DRONES: f32 = 2.0;
const RAIDERS: f32 = 3.0;

fn vocabulary(names: &[&str]) -> DefenseVocabulary {
    DefenseVocabulary {
        damage_types: names
            .iter()
            .map(|name| DamageTypeDeclaration {
                name: name.to_string(),
                matrix: Default::default(),
            })
            .collect(),
        ..Default::default()
    }
}

/// Player → drones `{ damage: 0 }` authored, cross-faction default `{ damage: 0.5 }`.
fn factions(drones_to_raiders: Option<f32>) -> FactionRegistry {
    let mut rows = vec![FriendlyFireDescriptor {
        from_faction: PLAYER_FACTION_NAME.to_string(),
        to_faction: "drones".to_string(),
        row: FriendlyFireRowDescriptor::damage(0.0),
    }];
    rows.extend(drones_to_raiders.map(|damage| FriendlyFireDescriptor {
        from_faction: "drones".to_string(),
        to_faction: "raiders".to_string(),
        row: FriendlyFireRowDescriptor::damage(damage),
    }));
    FactionRegistry::from_descriptors(vec![
        FactionDescriptor {
            name: "drones".to_string(),
        },
        FactionDescriptor {
            name: "raiders".to_string(),
        },
    ])
    .unwrap()
    .with_friendly_fire(
        rows,
        &FriendlyFireDefaultsDescriptor {
            same_faction: None,
            cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
        },
    )
    .unwrap()
}

/// A machine's committed content and overlay: commit the vocabulary, then
/// the factions, as a staged commit does.
fn commit(ctx: &ScriptCtx, factions: FactionRegistry, types: &[&str]) {
    let mut data = ctx.data_registry.borrow_mut();
    data.defense = Arc::new(vocabulary(types));
    data.replace_factions(
        factions,
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
}

fn machine(types: &[&str]) -> ScriptCtx {
    let ctx = ScriptCtx::new();
    commit(&ctx, factions(None), types);
    ctx
}

fn write(ctx: &ScriptCtx, from: &str, to: &str, row: FriendlyFireRowDescriptor) {
    apply_set_friendly_fire(ctx, from, to, &row).expect("the write resolves");
}

fn mend_only() -> FriendlyFireRowDescriptor {
    FriendlyFireRowDescriptor {
        dispatch: Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
        ..FriendlyFireRowDescriptor::damage(0.0)
    }
}

struct Loopback {
    host: ScriptCtx,
    replication: HostStateReplication,
}

impl Loopback {
    fn new(types: &[&str]) -> Self {
        Self {
            host: machine(types),
            replication: HostStateReplication::new(),
        }
    }

    /// One snapshot frame's record for `client`, as `host_replicate` sends it.
    fn record(&mut self, client: u64) -> Option<RawFriendlyFireRecord> {
        self.replication.register_client(client);
        let data = self.host.data_registry.borrow();
        self.replication
            .ingest_friendly_fire(&self.host.friendly_fire.borrow(), &data.defense);
        self.replication.produce_friendly_fire_for_client(client)
    }

    /// Deliver `client`'s record and ack what it applied.
    fn deliver(
        &mut self,
        client: u64,
        apply: &mut ClientStateApply,
        ctx: &ScriptCtx,
    ) -> Option<RawFriendlyFireRecord> {
        let record = self.record(client);
        let data = ctx.data_registry.borrow();
        let acked = apply.apply_friendly_fire(
            &data.factions,
            &data.defense,
            &ctx.friendly_fire,
            record.as_ref(),
        );
        self.replication.apply_ack(client, 0, &[], None, acked);
        record
    }
}

fn damage(ctx: &ScriptCtx, from: f32, to: f32, damage_type: Option<&str>) -> (f32, bool) {
    let data = ctx.data_registry.borrow();
    let overlay = ctx.friendly_fire.borrow();
    let verdict = LiveFriendlyFire::new(&data.factions, &overlay).verdict(from, to, damage_type);
    (verdict.damage_scale, verdict.registers)
}

mod friendly_fire_overlay_lifecycle {
    use super::*;

    // Two writes to a pair in one frame keep the later on the host
    // and in the record; a loopback client sees it, then the next change.
    #[test]
    fn host_writes_reach_a_loopback_client_and_the_later_write_stands() {
        let mut net = Loopback::new(&["mend"]);
        let client = machine(&["mend"]);
        let mut apply = ClientStateApply::new();
        assert!(
            net.deliver(CLIENT_A, &mut apply, &client)
                .unwrap()
                .rows
                .is_empty(),
            "the first record is a complete empty set"
        );

        write(
            &net.host,
            PLAYER_FACTION_NAME,
            "drones",
            FriendlyFireRowDescriptor::damage(1.0),
        );
        write(
            &net.host,
            PLAYER_FACTION_NAME,
            "drones",
            FriendlyFireRowDescriptor::damage(0.25),
        );
        let record = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
        assert_eq!(record.kind, FRIENDLY_FIRE_RECORD_KIND_DELTA);
        assert_eq!(record.rows.len(), 1);
        assert_eq!(record.rows[0].damage, 0.25);
        assert_eq!(
            damage(&client, PLAYER_FACTION_INDEX, DRONES, None),
            (0.25, true)
        );
        assert!(net.record(CLIENT_A).is_none(), "an acked set is not resent");

        write(&net.host, "drones", "drones", mend_only());
        net.deliver(CLIENT_A, &mut apply, &client).unwrap();
        assert_eq!(damage(&client, DRONES, DRONES, Some("mend")), (0.0, true));
        assert_eq!(
            damage(&client, DRONES, DRONES, Some("bullet")),
            (0.0, false)
        );
        assert_eq!(
            damage(&client, PLAYER_FACTION_INDEX, DRONES, None),
            (0.25, true)
        );
    }
}

// A client's own write waits for the host; a late
// joiner's first record carries the host's rows; a host clear clears it.
#[test]
fn client_converges_on_host_friendly_fire() {
    let mut net = Loopback::new(&["mend"]);
    let client = machine(&["mend"]);
    client.owner_slot_writes_enabled.set(false);
    let mut apply = ClientStateApply::new();
    net.deliver(CLIENT_A, &mut apply, &client);

    write(
        &client,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(1.0),
    );
    assert_eq!(
        damage(&client, PLAYER_FACTION_INDEX, DRONES, None),
        (0.0, false)
    );
    assert!(net.record(CLIENT_A).is_none(), "the host holds nothing new");

    write(
        &net.host,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(1.0),
    );
    net.deliver(CLIENT_A, &mut apply, &client);
    assert_eq!(
        damage(&client, PLAYER_FACTION_INDEX, DRONES, None),
        (1.0, true)
    );

    let late = machine(&["mend"]);
    let mut late_apply = ClientStateApply::new();
    let baseline = net.deliver(CLIENT_B, &mut late_apply, &late).unwrap();
    assert_eq!(baseline.kind, FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE);
    assert_eq!(
        damage(&late, PLAYER_FACTION_INDEX, DRONES, None),
        (1.0, true)
    );

    write(
        &net.host,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(0.0),
    );
    let cleared = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert!(cleared.rows.is_empty());
    assert_eq!(client.friendly_fire.borrow().iter().len(), 0);
}

// Restoring a pair's table row, authored or default, leaves no
// overlay row in the record or the save; a refresh that makes an authored
// row equal a live one drops it and keeps diverged ones.
#[test]
fn overlay_drops_rows_equal_to_baseline() {
    let mut net = Loopback::new(&[]);
    let client = machine(&[]);
    let mut apply = ClientStateApply::new();
    let saved_rows = |host: &ScriptCtx| {
        let mut state = PersistedState::from_ledger(None, None, None);
        collect_persisted_friendly_fire(
            &mut state,
            &host.friendly_fire.borrow(),
            &host.data_registry.borrow().factions,
        );
        state
            .friendly_fire()
            .values()
            .map(|rows| rows.len())
            .sum::<usize>()
    };

    // Authored, mod-default (cross) and engine-default (same) pairs diverge...
    write(
        &net.host,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(1.0),
    );
    write(
        &net.host,
        "drones",
        "raiders",
        FriendlyFireRowDescriptor::damage(0.75),
    );
    write(
        &net.host,
        "raiders",
        "raiders",
        FriendlyFireRowDescriptor::damage(1.0),
    );
    assert_eq!(
        net.deliver(CLIENT_A, &mut apply, &client)
            .unwrap()
            .rows
            .len(),
        3
    );
    assert_eq!(saved_rows(&net.host), 3);
    // ...and return to their table rows.
    write(
        &net.host,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(0.0),
    );
    write(
        &net.host,
        "drones",
        "raiders",
        FriendlyFireRowDescriptor::damage(0.5),
    );
    write(
        &net.host,
        "raiders",
        "raiders",
        FriendlyFireRowDescriptor::damage(0.0),
    );
    assert!(
        net.deliver(CLIENT_A, &mut apply, &client)
            .unwrap()
            .rows
            .is_empty()
    );
    assert_eq!(saved_rows(&net.host), 0);
    assert_eq!(client.friendly_fire.borrow().iter().len(), 0);

    write(
        &net.host,
        "drones",
        "raiders",
        FriendlyFireRowDescriptor::damage(0.75),
    );
    write(
        &net.host,
        "raiders",
        "drones",
        FriendlyFireRowDescriptor::damage(0.25),
    );
    net.deliver(CLIENT_A, &mut apply, &client);
    // A staged reload authors drones → raiders `{ damage: 0.75 }`.
    commit(&net.host, factions(Some(0.75)), &[]);
    commit(&client, factions(Some(0.75)), &[]);
    net.replication.reset_schema_for_clients([CLIENT_A]);
    apply.reset_schema();
    let refreshed = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(refreshed.kind, FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE);
    assert_eq!(refreshed.rows.len(), 1);
    assert_eq!(
        (refreshed.rows[0].from_idx, refreshed.rows[0].to_idx),
        (3, 2)
    );
    assert_eq!(saved_rows(&net.host), 1);
    assert_eq!(damage(&client, DRONES, RAIDERS, None), (0.75, true));
    assert_eq!(damage(&client, RAIDERS, DRONES, None), (0.25, true));
}

// A reload that reorders the damage types keeps a live row on the
// same type on the host and a loopback client; one that drops its type
// removes the row with one warning.
#[test]
fn overlay_rebases_dispatch_types_by_name() {
    let mut net = Loopback::new(&["bullet", "mend"]);
    let client = machine(&["bullet", "mend"]);
    let mut apply = ClientStateApply::new();
    write(&net.host, "drones", "drones", mend_only());
    let first = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(first.rows[0].dispatch_types, ["mend"]);

    let reload = |net: &mut Loopback, apply: &mut ClientStateApply, types: &[&str]| {
        commit(&net.host, factions(None), types);
        commit(&client, factions(None), types);
        net.replication.reset_schema_for_clients([CLIENT_A]);
        apply.reset_schema();
    };
    reload(&mut net, &mut apply, &["mend", "bullet"]);
    let reordered = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(reordered.rows[0].dispatch_types, ["mend"]);
    for machine in [&net.host, &client] {
        assert_eq!(damage(machine, DRONES, DRONES, Some("mend")), (0.0, true));
        assert_eq!(
            damage(machine, DRONES, DRONES, Some("bullet")),
            (0.0, false)
        );
    }

    let capture = LogCapture::start();
    commit(&net.host, factions(None), &["bullet"]);
    capture.assert_logged_once(
        Level::Warn,
        "dropping the live friendly-fire row from `drones` to `drones`: its `dispatch` names damage type `mend`, which the mod no longer declares",
    );
    commit(&client, factions(None), &["bullet"]);
    net.replication.reset_schema_for_clients([CLIENT_A]);
    apply.reset_schema();
    assert!(
        net.deliver(CLIENT_A, &mut apply, &client)
            .unwrap()
            .rows
            .is_empty()
    );
    for machine in [&net.host, &client] {
        assert_eq!(machine.friendly_fire.borrow().iter().len(), 0);
    }
}

// The digest does not cover the damage-type vocabulary, so peers may declare
// it in different orders: a live `dispatch` row still names the same type on
// the client, and the client acks it.
#[test]
fn dispatch_types_resolve_by_name_across_vocabulary_orders() {
    let mut net = Loopback::new(&["bullet", "mend"]);
    let client = machine(&["mend", "bullet"]);
    let mut apply = ClientStateApply::new();
    write(&net.host, "drones", "drones", mend_only());
    let record = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(record.rows[0].dispatch_types, ["mend"]);
    assert_eq!(damage(&client, DRONES, DRONES, Some("mend")), (0.0, true));
    assert_eq!(
        damage(&client, DRONES, DRONES, Some("bullet")),
        (0.0, false)
    );
    assert!(net.record(CLIENT_A).is_none(), "the applied set is acked");
}

// A damage type the client does not declare rejects the whole record: no row
// applies, not even a well-formed one ahead of it, and the set stays unacked.
// The host resends it every snapshot; the client warns once for it.
#[test]
fn client_refuses_a_record_naming_undeclared_damage_types() {
    let mut net = Loopback::new(&["bullet", "mend"]);
    write(
        &net.host,
        PLAYER_FACTION_NAME,
        "drones",
        FriendlyFireRowDescriptor::damage(1.0),
    );
    write(&net.host, "drones", "drones", mend_only());
    let client = machine(&["bullet"]);
    let mut apply = ClientStateApply::new();
    let capture = LogCapture::start();
    let record = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(record.rows.len(), 2);
    let resent = net.deliver(CLIENT_A, &mut apply, &client).unwrap();
    assert_eq!(resent.baseline_id, record.baseline_id, "the same set again");
    capture.assert_logged_once(
        Level::Warn,
        "names undeclared damage type `mend`; keeping existing overlay",
    );
    assert_eq!(client.friendly_fire.borrow().iter().len(), 0);
    assert_eq!(
        damage(&client, PLAYER_FACTION_INDEX, DRONES, None),
        (0.0, false)
    );
    assert!(
        net.record(CLIENT_A).is_some(),
        "an unapplied set stays unacked"
    );
}
