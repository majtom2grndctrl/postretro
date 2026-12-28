use postretro_net::wire::{WeaponCueContact, WeaponCueKind, WireShotId};

use super::*;

fn shot(pawn: u32, ordinal: u8) -> WireShotId {
    WireShotId {
        pawn,
        start_tick: 10,
        lane: 0,
        ordinal,
    }
}

fn activate(shot_id: WireShotId, tick: u32) -> WeaponCue {
    WeaponCue {
        shot_id,
        kind: WeaponCueKind::Activate,
        sound: None,
        additional_sound: None,
        alias: None,
        anchor: WeaponCueAnchor::Entity {
            entity: NetworkId(shot_id.pawn),
            origin: [0.0; 3],
        },
        tick,
        projectile: None,
        damaged_pawns: Vec::new(),
        weapon: None,
        damage_type: None,
        origin: None,
    }
}

fn impact(shot_id: WireShotId, tick: u32, target: Option<NetworkId>) -> WeaponCue {
    WeaponCue {
        kind: WeaponCueKind::Impact,
        anchor: WeaponCueAnchor::Contacts(vec![WeaponCueContact {
            point: [1.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            target,
        }]),
        ..activate(shot_id, tick)
    }
}

fn kinds_and_ticks(cues: &[WeaponCue]) -> Vec<(WeaponCueKind, u32)> {
    cues.iter().map(|cue| (cue.kind, cue.tick)).collect()
}

// Research O29: cues present in tick order, then arrival order; a hitscan
// shot's activate and impact share a tick and present activate first; a snap
// releasing several shots presents them all, in order.
#[test]
fn held_cues_release_in_tick_then_arrival_order_when_render_tick_reaches_them() {
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    store.receive(impact(shot(1, 0), 30, None), &mut out);
    store.receive(activate(shot(2, 0), 20), &mut out);
    store.receive(impact(shot(2, 0), 20, None), &mut out);
    store.receive(activate(shot(1, 0), 25), &mut out);
    assert!(out.is_empty(), "nothing presents on arrival");
    store.release_due(Some(19.5), None, &mut out);
    assert!(out.is_empty());
    store.release_due(Some(20.0), None, &mut out);
    assert_eq!(
        kinds_and_ticks(&out),
        [(WeaponCueKind::Activate, 20), (WeaponCueKind::Impact, 20)]
    );
    out.clear();
    // A snap past both remaining ticks releases them on one frame, in order.
    store.release_due(Some(60.0), None, &mut out);
    assert_eq!(
        kinds_and_ticks(&out),
        [(WeaponCueKind::Activate, 25), (WeaponCueKind::Impact, 30)]
    );
    assert_eq!(store.len(), 0);
}

// A client hitscan's HIT can be ingested on its FIRE's admission tick, so the
// host sends the impact cue before the activate; both share tick and shot. The
// activate still presents first.
#[test]
fn same_tick_activate_arriving_after_its_impact_presents_first() {
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    store.receive(activate(shot(9, 0), 20), &mut out);
    store.receive(impact(shot(1, 0), 20, None), &mut out);
    store.receive(activate(shot(1, 0), 20), &mut out);
    store.release_due(Some(20.0), None, &mut out);
    assert_eq!(
        out.iter()
            .map(|cue| (cue.shot_id, cue.kind))
            .collect::<Vec<_>>(),
        [
            (shot(9, 0), WeaponCueKind::Activate),
            (shot(1, 0), WeaponCueKind::Activate),
            (shot(1, 0), WeaponCueKind::Impact),
        ]
    );
}

// Research O27, O28, O30: a cue whose tick has passed presents on its arrival
// frame, once; before the clock names a tick every cue presents on arrival; a
// held render tick (starvation) releases nothing early.
#[test]
fn passed_and_pre_clock_cues_present_on_arrival_and_starvation_holds_the_rest() {
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    store.receive(activate(shot(1, 0), 5), &mut out);
    store.release_due(None, None, &mut out);
    assert_eq!(out.len(), 1, "presents before the clock names a tick");
    out.clear();
    store.receive(activate(shot(1, 1), 10), &mut out);
    store.receive(activate(shot(1, 2), 50), &mut out);
    store.release_due(Some(40.0), None, &mut out);
    assert_eq!(kinds_and_ticks(&out), [(WeaponCueKind::Activate, 10)]);
    out.clear();
    for _ in 0..10 {
        store.release_due(Some(40.0), None, &mut out);
    }
    assert!(out.is_empty(), "a held render tick releases nothing");
    store.release_due(Some(40.0), None, &mut out);
    store.release_due(Some(80.0), None, &mut out);
    assert_eq!(kinds_and_ticks(&out), [(WeaponCueKind::Activate, 50)]);
}

// Research O32, O38: a cue naming the local pawn presents on its arrival frame,
// with its shot's held activate before it, and whole; a teammate hit waits.
#[test]
fn cue_naming_local_pawn_presents_on_arrival_with_its_shot_activate_first() {
    let local = NetworkId(9);
    let teammate = NetworkId(8);
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    store.receive(activate(shot(3, 0), 40), &mut out);
    store.receive(activate(shot(4, 0), 41), &mut out);
    store.receive(impact(shot(4, 0), 44, Some(teammate)), &mut out);
    let mut pellets = impact(shot(3, 0), 42, None);
    pellets.anchor = WeaponCueAnchor::Contacts(vec![
        WeaponCueContact {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            target: None,
        },
        WeaponCueContact {
            point: [1.0; 3],
            normal: [0.0, 0.0, 1.0],
            target: Some(local),
        },
    ]);
    store.receive(pellets, &mut out);
    store.release_due(Some(30.0), Some(local), &mut out);
    assert_eq!(
        out.iter()
            .map(|cue| (cue.shot_id, cue.kind))
            .collect::<Vec<_>>(),
        [
            (shot(3, 0), WeaponCueKind::Activate),
            (shot(3, 0), WeaponCueKind::Impact)
        ]
    );
    assert_eq!(
        store.len(),
        2,
        "the teammate's shot stays on the render tick"
    );

    // A splash that damaged the local pawn from a world contact (O43).
    out.clear();
    let mut splash = impact(shot(5, 0), 60, None);
    splash.damaged_pawns = vec![local];
    store.receive(splash, &mut out);
    store.release_due(Some(30.0), Some(local), &mut out);
    assert_eq!(kinds_and_ticks(&out), [(WeaponCueKind::Impact, 60)]);
}

// Research O25, O44: at the bound the earliest-tick cue among the held and the
// arriving one presents; nothing is dropped; a shot's activate never presents
// after its impact.
#[test]
fn full_store_presents_earliest_tick_cue_and_drops_none() {
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    for index in 0..MAX_HELD_UNMATCHED_CUES as u32 {
        store.receive(activate(shot(1, (index % 16) as u8), 100 + index), &mut out);
    }
    assert!(out.is_empty());
    // The arriving cue is later than the earliest held one: the held one goes.
    store.receive(impact(shot(1, 0), 200, None), &mut out);
    assert_eq!(kinds_and_ticks(&out), [(WeaponCueKind::Activate, 100)]);
    // The arriving cue is the earliest: it presents itself.
    store.receive(activate(shot(2, 0), 50), &mut out);
    assert_eq!(out.last().map(|cue| cue.tick), Some(50));
    assert_eq!(store.len(), MAX_HELD_UNMATCHED_CUES);
    assert_eq!(store.stats().early_releases, 2);
    assert_eq!(store.stats().peak, MAX_HELD_UNMATCHED_CUES);
    // Everything still held presents later, in order: none dropped.
    store.release_due(Some(f64::from(u32::MAX)), None, &mut out);
    assert_eq!(out.len(), MAX_HELD_UNMATCHED_CUES + 2);
    let released: Vec<u32> = out[2..].iter().map(|cue| cue.tick).collect();
    assert!(released.windows(2).all(|pair| pair[0] <= pair[1]));
}

#[test]
fn clear_drops_every_held_cue_unfired() {
    let mut store = HeldCues::default();
    let mut out = Vec::new();
    store.receive(activate(shot(1, 0), 10), &mut out);
    store.clear();
    store.release_due(None, None, &mut out);
    assert!(out.is_empty());
    assert_eq!(store.len(), 0);
}
