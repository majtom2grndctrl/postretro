// Remote projectile end of life: retirement at the drawn contact, the tombstone
// as confirmation, and impacts presented before their projectile.
// See: context/lib/networking.md §Wire/codec invariants (A remote projectile
// retires where it is drawn) · research O5, O12–O22, O24, O26, O32, O36

use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_net::wire::{
    WeaponCue, WeaponCueAnchor, WeaponCueContact, WeaponCueKind, WireProjectilePresentation,
    WireShotId,
};

use super::*;

/// The projectile's network id. It flies +x at 0.1 m per tick (x = tick / 10)
/// into a wall at x = 6 (tick 60).
const P: u32 = 20;
const WALL_TICK: u32 = 60;

fn projectile_shot(pawn: u32) -> WireShotId {
    WireShotId {
        pawn,
        start_tick: 1,
        lane: 0,
        ordinal: 0,
    }
}

fn projectile(network_id: u32, pawn: u32, x: f32) -> EntitySnapshot {
    let mut snapshot = entity(network_id, x);
    snapshot.entity_class = Some("projectile:bolt".into());
    snapshot.projectile_presentation = Some(WireProjectilePresentation {
        sprite_size: None,
        model_scale: 1.0,
        shot_id: Some(projectile_shot(pawn)),
    });
    snapshot
}

/// The projectile's record stamped at `tick` (packet sequence `tick / 10`).
fn flight_packet(tick: u32, x: f32) -> RawSnapshotMessage {
    packet(tick / 10, vec![projectile(P, 5, x)])
}

fn impact(network_id: u32, pawn: u32, tick: u32, x: f32, target: Option<NetworkId>) -> WeaponCue {
    WeaponCue {
        shot_id: projectile_shot(pawn),
        kind: WeaponCueKind::Impact,
        sound: Some("impact".into()),
        additional_sound: None,
        alias: None,
        anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
            point: [x, 0.0, 0.0],
            // A zero normal still clamps at the contact (O26).
            normal: [0.0; 3],
            target,
        }]),
        tick,
        projectile: Some(NetworkId(network_id)),
        damaged_pawns: Vec::new(),
        weapon: None,
        damage_type: None,
        origin: None,
    }
}

struct Observer {
    registry: EntityRegistry,
    client: ClientReplication,
}

impl Observer {
    /// Past its opening window (first snapshot at tick 10, render tick 10).
    fn new() -> Self {
        let mut registry = EntityRegistry::new();
        let mut client = ClientReplication::new();
        receive(
            &mut client,
            &mut registry,
            &packet(1, vec![entity(1, 0.0)]),
            &mut NoPresentationBindings,
        );
        client.sample_into_registry(&mut registry, 10.0, 0.0, 1.0);
        Self { registry, client }
    }

    fn receive(&mut self, raw: &RawSnapshotMessage) -> ApplyOutcome {
        let outcome = receive(
            &mut self.client,
            &mut self.registry,
            raw,
            &mut NoPresentationBindings,
        );
        if let Some(id) = self.client.entity_for_network_id(NetworkId(P))
            && self
                .registry
                .get_component::<DescriptorProvenance>(id)
                .is_err()
        {
            self.registry
                .set_component(
                    id,
                    DescriptorProvenance {
                        canonical_name: "bolt".into(),
                        owned_components: Default::default(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::ProjectilePresentation,
                    },
                )
                .unwrap();
        }
        outcome
    }

    fn cue(&mut self, cue: WeaponCue) {
        self.client.hold_observer_weapon_cues([cue]);
    }

    fn tombstone(&mut self, sequence: u32) -> ApplyOutcome {
        let mut raw = packet(sequence, vec![]);
        raw.records.push(tombstone(P));
        self.receive(&raw)
    }

    /// One frame at `render_tick`: sample, then release cues. Returns the
    /// presented cues and the flashes due.
    fn frame(&mut self, render_tick: f64) -> (Vec<WeaponCue>, usize) {
        self.client
            .sample_into_registry(&mut self.registry, render_tick, 0.0, 1.0);
        let mut presented = Vec::new();
        self.client.release_observer_weapon_cues(
            &mut self.registry,
            Some(render_tick),
            &mut presented,
        );
        (presented, self.client.take_projectile_flashes().len())
    }

    fn entity(&self) -> Option<EntityId> {
        self.client.entity_for_network_id(NetworkId(P))
    }

    fn drawn_x(&self) -> Option<f32> {
        self.registry
            .presentation()
            .transform(self.entity()?)
            .ok()
            .map(|transform| transform.position.x)
    }
}

/// Receive the flight's records at ticks 30..=60 (x 3..6).
fn fly_whole_flight(observer: &mut Observer) {
    for tick in [30, 40, 50, WALL_TICK] {
        observer.receive(&flight_packet(tick, tick as f32 / 10.0));
    }
}

// Research O12, O26; AC 40/41: the matched cue's burst, sound and named events
// are held; the flight clamps at the contact plane; all fire with one flash on
// the frame the drawn body reaches it. Then O14: the body hides, stays mapped
// through a resend, and the tombstone clears it with no second flash.
#[test]
fn matched_cue_retires_projectile_at_drawn_contact_with_flash_burst_and_sound_together() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    let mut last_x = 0.0;
    for render in [30.0, 40.0, 50.0, 55.0, 59.5] {
        let (presented, flashes) = observer.frame(render);
        assert!(
            presented.is_empty() && flashes == 0,
            "nothing fires early at {render}"
        );
        let x = observer.drawn_x().expect("still flying");
        assert!(x > last_x && x < 6.0, "advances short of the wall: {x}");
        last_x = x;
    }
    let (presented, flashes) = observer.frame(60.0);
    assert_eq!(
        presented.len(),
        1,
        "burst and sound present on the retirement frame"
    );
    assert_eq!(flashes, 1);
    assert_eq!(
        observer.drawn_x(),
        None,
        "no body from the retirement frame"
    );
    let entity = observer.entity().expect("stays mapped until its tombstone");

    // A resend for the retired body applies but never redraws it.
    observer.receive(&flight_packet(70, 6.0));
    assert_eq!(observer.frame(70.0), (Vec::new(), 0));
    assert_eq!(observer.drawn_x(), None);
    let outcome = observer.tombstone(8);
    assert_eq!(outcome.ack.unwrap().despawn_tombstones.len(), 1);
    assert!(!observer.registry.exists(entity));
    assert_eq!(observer.frame(80.0), (Vec::new(), 0), "no second flash");
    assert_eq!(observer.client.retirement.len(), (0, 0));
}

// Research O13: the tombstone lands before the drawn contact; it is acked on
// receipt and the body keeps flying, then retires and leaves at the contact.
#[test]
fn tombstone_before_drawn_contact_is_acked_and_body_flies_to_the_contact() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    observer.frame(45.0);
    let entity = observer.entity().unwrap();
    let outcome = observer.tombstone(7);
    assert_eq!(
        outcome.ack.unwrap().despawn_tombstones.len(),
        1,
        "acked on receipt"
    );
    assert!(observer.registry.exists(entity));
    observer.frame(50.0);
    assert!(observer.drawn_x().is_some_and(|x| x < 6.0), "keeps flying");
    let (presented, flashes) = observer.frame(60.0);
    assert_eq!((presented.len(), flashes), (1, 1));
    assert!(
        !observer.registry.presentation().draws(entity),
        "undrawn at its contact; every draw path sees it undrawn before it goes"
    );
    observer.frame(60.5);
    assert!(
        !observer.registry.exists(entity),
        "leaves after its contact frame"
    );
    assert_eq!(observer.client.retirement.len(), (0, 0));
}

// Research O15, O5: the cue arrives before the projectile's first record, which
// then maps hidden; it emerges, flies to the contact and retires there with
// flash, burst and sound together; nothing fires on arrival.
#[test]
fn cue_before_first_record_holds_then_retires_at_contact_after_emergence() {
    let mut observer = Observer::new();
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    assert_eq!(
        observer.frame(20.0),
        (Vec::new(), 0),
        "nothing fires on arrival"
    );
    fly_whole_flight(&mut observer);
    observer.frame(25.0);
    assert_eq!(observer.drawn_x(), None, "hidden before its first sample");
    let (presented, flashes) = observer.frame(35.0);
    assert!(presented.is_empty() && flashes == 0);
    assert!(observer.drawn_x().is_some(), "emerged and flying");
    let (presented, flashes) = observer.frame(60.0);
    assert_eq!((presented.len(), flashes), (1, 1));
}

// Research O18: the first record is already the end pose; the render tick
// reaches the contact tick no later than the first sample's tick. It retires on
// that frame at the contact, once, and its body never draws.
#[test]
fn contact_at_or_before_first_sample_retires_without_ever_drawing() {
    let mut observer = Observer::new();
    observer.receive(&flight_packet(WALL_TICK, 6.0));
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    assert_eq!(observer.frame(59.0), (Vec::new(), 0));
    assert_eq!(observer.drawn_x(), None);
    let (presented, flashes) = observer.frame(61.0);
    assert_eq!((presented.len(), flashes), (1, 1));
    assert_eq!(
        observer.drawn_x(),
        None,
        "never drawn away from the contact"
    );
}

// Research O19: the render tick reaches the cue's tick while the projectile is
// unmapped: burst and sound fire then without a flash; the record that maps
// afterwards is never drawn and never flashes; its tombstone clears it.
#[test]
fn impact_presented_before_its_projectile_maps_keeps_that_projectile_undrawn() {
    let mut observer = Observer::new();
    observer.cue(impact(P, 5, 30, 3.0, None));
    let (presented, flashes) = observer.frame(30.0);
    assert_eq!((presented.len(), flashes), (1, 0));
    observer.receive(&flight_packet(40, 3.0));
    for render in [40.0, 50.0] {
        assert_eq!(observer.frame(render), (Vec::new(), 0));
        assert_eq!(observer.drawn_x(), None);
    }
    let entity = observer.entity().unwrap();
    observer.tombstone(6);
    assert!(!observer.registry.exists(entity));
    assert_eq!(observer.client.retirement.len(), (0, 0));
}

// Research O20: the cue lands after the tombstone while the body still flies;
// it matches the retiring body, which retires at the contact, flashing once.
#[test]
fn cue_after_tombstone_matches_the_retiring_body() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.frame(45.0);
    let mut raw = packet(7, vec![]);
    let mut contact = tombstone(P);
    contact.reason = crate::netcode::PROJECTILE_CONTACT_DESPAWN_REASON;
    raw.records.push(contact);
    observer.receive(&raw);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    observer.frame(50.0);
    let (presented, flashes) = observer.frame(60.0);
    assert_eq!((presented.len(), flashes), (1, 1));
    observer.frame(60.5);
    assert_eq!(observer.entity(), None);
}

// Research O21, O16: with no matched cue, the body draws to its newest sample
// and retires there, never extrapolating past it; a contact tombstone flashes
// there and a cue matched later adds its burst and sound without a second
// flash; a range expiry ends unflashed.
#[test]
fn tombstone_without_cue_ends_at_newest_sample_and_flashes_only_on_contact() {
    for reason in [crate::netcode::PROJECTILE_CONTACT_DESPAWN_REASON, 0] {
        let mut observer = Observer::new();
        fly_whole_flight(&mut observer);
        observer.frame(45.0);
        let mut raw = packet(7, vec![]);
        let mut record = tombstone(P);
        record.reason = reason;
        raw.records.push(record);
        observer.receive(&raw);
        observer.frame(59.0);
        assert!(observer.drawn_x().is_some_and(|x| x <= 6.0));
        let (presented, flashes) = observer.frame(75.0);
        assert!(presented.is_empty());
        assert_eq!(flashes, usize::from(reason != 0), "reason {reason}");
        assert_eq!(observer.drawn_x(), None);
        observer.frame(75.5);
        assert_eq!(
            observer.entity(),
            None,
            "never draws past its newest sample"
        );
        if reason != 0 {
            observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
            let (presented, flashes) = observer.frame(76.0);
            assert_eq!(
                (presented.len(), flashes),
                (1, 0),
                "late cue: burst and sound only"
            );
        }
    }
}

// Research O22: the drawn body has already crossed the contact plane when the
// cue lands (a late HIT; host samples overshot, then stepped back). It retires
// on the frame the cue is known, and no later frame draws it past the plane.
#[test]
fn cue_landing_after_body_crossed_plane_retires_it_that_frame() {
    let mut observer = Observer::new();
    for (tick, x) in [(30, 3.0), (40, 4.0), (50, 5.0), (60, 6.5), (70, 6.0)] {
        observer.receive(&flight_packet(tick, x));
    }
    observer.frame(62.0);
    assert!(
        observer.drawn_x().is_some_and(|x| x > 6.0),
        "overshoot before the cue"
    );
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    let (presented, flashes) = observer.frame(62.5);
    assert_eq!((presented.len(), flashes), (1, 1));
    assert_eq!(observer.drawn_x(), None);
}

// Research O32, O36: a contact on the local pawn presents on its arrival frame,
// retiring the incoming projectile then, hidden or not, with its flash; an
// unmapped projectile's impact presents without a flash and its record maps
// undrawn.
#[test]
fn local_pawn_hit_retires_incoming_projectile_on_arrival_frame() {
    for hidden in [false, true] {
        let mut observer = Observer::new();
        let pawn = observer.registry.spawn(Transform::default());
        observer.client.arm_local_pawn_for_test(NetworkId(9), pawn);
        fly_whole_flight(&mut observer);
        if !hidden {
            observer.frame(40.0);
            assert!(observer.drawn_x().is_some());
        }
        observer.cue(impact(P, 5, WALL_TICK, 6.0, Some(NetworkId(9))));
        let (presented, flashes) = observer.frame(if hidden { 25.0 } else { 40.5 });
        assert_eq!((presented.len(), flashes), (1, 1), "hidden: {hidden}");
        for render in [41.0, 70.0] {
            assert_eq!(observer.frame(render), (Vec::new(), 0));
            assert_eq!(observer.drawn_x(), None, "never draws again");
        }
    }

    let mut observer = Observer::new();
    let pawn = observer.registry.spawn(Transform::default());
    observer.client.arm_local_pawn_for_test(NetworkId(9), pawn);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, Some(NetworkId(9))));
    assert_eq!(
        observer.frame(20.0).0.len(),
        1,
        "unmapped: presents on arrival"
    );
    assert_eq!(observer.client.take_projectile_flashes().len(), 0);
    fly_whole_flight(&mut observer);
    for render in [35.0, 70.0] {
        assert_eq!(observer.frame(render), (Vec::new(), 0));
        assert_eq!(observer.drawn_x(), None);
    }
}

// AC 51: matching is by the cue's stated projectile id, so two shooters' shots
// with equal lane and ordinal never cross-match.
#[test]
fn impact_cue_retires_only_the_projectile_it_names() {
    let mut observer = Observer::new();
    const Q: u32 = 21;
    for tick in [30, 40, 50, WALL_TICK] {
        let x = tick as f32 / 10.0;
        observer.receive(&packet(
            tick / 10,
            vec![projectile(P, 5, x), projectile(Q, 6, x)],
        ));
    }
    observer.cue(impact(Q, 6, WALL_TICK, 6.0, None));
    observer.frame(60.0);
    let q = observer.client.entity_for_network_id(NetworkId(Q)).unwrap();
    assert!(
        !observer.registry.presentation().draws(q),
        "the named shot retired"
    );
    assert!(observer.drawn_x().is_some(), "the other shot flies on");
}

// Research O24; AC 55: demotion despawns every retiring body from the
// registry, drops held cues unfired and clears every store.
#[test]
fn demotion_despawns_retiring_bodies_and_clears_every_store() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    observer.cue(impact(30, 7, 90, 1.0, None));
    observer.frame(45.0);
    observer.tombstone(7);
    let entity = observer.entity().unwrap();
    observer.client.despawn_all_mapped(&mut observer.registry);
    observer.client.reset_for_demotion();
    assert!(!observer.registry.exists(entity));
    assert_eq!(observer.client.retirement.len(), (0, 0));
    assert_eq!(observer.client.held_cues.len(), 0);
    let mut presented = Vec::new();
    observer
        .client
        .release_observer_weapon_cues(&mut observer.registry, None, &mut presented);
    assert!(presented.is_empty(), "held cues drop unfired");
}

// AC 55: impacts presented before their projectile stay under their bound.
#[test]
fn presented_impact_record_stays_under_its_bound() {
    let mut observer = Observer::new();
    let count = super::super::projectile_retirement::MAX_PRESENTED_IMPACTS + 10;
    for index in 0..count {
        observer.cue(impact(1000 + index as u32, 5, 20, 1.0, None));
    }
    observer.frame(30.0);
    assert_eq!(
        observer.client.retirement.len().1,
        super::super::projectile_retirement::MAX_PRESENTED_IMPACTS
    );
}

// Before the render clock names a tick remotes present at once: a matched
// flight retires at its contact with flash and cue, and a tombstoned flight with
// no cue retires at its newest sample, then leaves.
#[test]
fn flights_end_at_once_before_the_render_clock_names_a_tick() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    let entity = observer.entity().unwrap();
    observer
        .client
        .end_pending_presentation_without_clock(&mut observer.registry);
    let mut presented = Vec::new();
    observer
        .client
        .release_observer_weapon_cues(&mut observer.registry, None, &mut presented);
    assert_eq!(presented.len(), 1);
    assert_eq!(observer.client.take_projectile_flashes().len(), 1);
    assert!(!observer.registry.presentation().draws(entity));
    observer.tombstone(8);
    assert!(!observer.registry.exists(entity));

    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    let entity = observer.entity().unwrap();
    observer.tombstone(7);
    observer
        .client
        .end_pending_presentation_without_clock(&mut observer.registry);
    assert!(!observer.registry.presentation().draws(entity));
    observer
        .client
        .end_pending_presentation_without_clock(&mut observer.registry);
    assert!(!observer.registry.exists(entity), "leaves on the next pass");
    assert_eq!(observer.client.retirement.len(), (0, 0));
}

// A cue that lands after its projectile fully retired (tombstone applied, body
// gone) presents its burst and sound and leaves no presented-impact entry.
#[test]
fn late_cue_after_full_retirement_leaves_no_presented_impact_entry() {
    let mut observer = Observer::new();
    fly_whole_flight(&mut observer);
    observer.frame(45.0);
    observer.tombstone(7);
    observer.frame(75.0);
    observer.frame(76.0);
    assert_eq!(observer.entity(), None);
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    let (presented, flashes) = observer.frame(77.0);
    assert_eq!((presented.len(), flashes), (1, 0));
    assert_eq!(observer.client.retirement.len(), (0, 0));
}

// A matched flight whose tombstone landed ends at its contact once the render
// tick reaches its newest sample, even when no sample at or after the cue's tick
// ever arrives and the body never crosses the plane.
#[test]
fn tombstoned_matched_flight_ends_at_contact_without_a_contact_sample() {
    let mut observer = Observer::new();
    for tick in [30, 40] {
        observer.receive(&flight_packet(tick, tick as f32 / 10.0));
    }
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    observer.frame(35.0);
    observer.tombstone(5);
    observer.frame(39.0);
    assert!(observer.drawn_x().is_some());
    let (presented, flashes) = observer.frame(40.0);
    assert_eq!((presented.len(), flashes), (1, 1));
    assert_eq!(observer.drawn_x(), None);
}

// AC 18 with O5/O18: a projectile whose one sample the render tick passed
// stays hidden rather than emerging into a hold. Its contact tombstone is the
// newer snapshot that ends the wait: it retires at the contact on that frame
// with flash, burst and sound once, never drawn, and every store empties.
#[test]
fn starved_hidden_projectile_retires_at_its_contact_without_drawing() {
    let mut observer = Observer::new();
    observer.receive(&flight_packet(30, 3.0));
    observer.cue(impact(P, 5, WALL_TICK, 6.0, None));
    for render in [35.0, 45.0] {
        assert_eq!(observer.frame(render), (Vec::new(), 0));
        assert_eq!(observer.drawn_x(), None, "deferred at {render}");
    }
    let entity = observer.entity().unwrap();
    let mut raw = packet(7, vec![]);
    let mut contact = tombstone(P);
    contact.reason = crate::netcode::PROJECTILE_CONTACT_DESPAWN_REASON;
    raw.records.push(contact);
    observer.receive(&raw);
    let (presented, flashes) = observer.frame(46.0);
    assert_eq!((presented.len(), flashes), (1, 1));
    assert!(
        !observer.registry.presentation().draws(entity),
        "never drawn away from its contact"
    );
    assert_eq!(observer.frame(46.5), (Vec::new(), 0), "no second flash");
    assert!(!observer.registry.exists(entity));
    assert_eq!(observer.client.retirement.len(), (0, 0));
    assert_eq!(observer.client.presentation_gate.hidden_len(), 0);
}
