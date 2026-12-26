// A host and its clients through one level: what each draws of the same calls, near, far and late.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Control) · research.md (pins K1-K4)

use postretro_render_cpu::sky::DrawnControls;

use super::state::SkyControlCall;
use super::test_fixtures::{FRAME, Peers, close, level, play, set};

const START: [(&str, f32); 2] = [("power", 1.0), ("strike", 0.0)];
const POWER: usize = 0;
const STRIKE: usize = 1;
/// A snapshot's trip to a far client: 200 ms, less what keeps rounding from
/// moving its arrival a frame.
const FAR: f64 = 0.195;

/// A host with one client 200 ms away, whose clock is not the host's.
fn two_peers() -> Peers {
    let level = level(&START);
    let mut peers = Peers::new(&level);
    peers.join(&level, FAR, -731.25);
    peers.run(1.0);
    peers
}

fn queue(peers: &mut Peers, calls: impl IntoIterator<Item = SkyControlCall>) {
    for call in calls {
        peers.host.queue(call);
    }
}

fn column(frames: &[Vec<DrawnControls>], peer: usize, read: fn(&DrawnControls) -> f32) -> Vec<f32> {
    frames.iter().map(|drawn| read(&drawn[peer])).collect()
}

/// Each unbroken stretch of lit frames, as its values.
fn streaks(drawn: &[f32]) -> Vec<Vec<f32>> {
    drawn
        .split(|&at| at <= 0.0 || at >= 1.0)
        .filter(|lit| !lit.is_empty())
        .map(<[f32]>::to_vec)
        .collect()
}

fn strike(drawn: &DrawnControls) -> f32 {
    drawn.streaks[STRIKE]
}

/// The client's frames, moved back by however late it was, are the host's.
fn assert_same_but_late(frames: &[Vec<DrawnControls>], read: fn(&DrawnControls) -> f32) {
    let (host, client) = (column(frames, 0, read), column(frames, 1, read));
    let first = |drawn: &[f32]| drawn.iter().position(|&at| at > 0.0 && at < 1.0);
    let late = first(&client).expect("the client draws it") - first(&host).expect("the host does");
    let trip = (FAR / FRAME).round() as usize;
    assert!((trip..=trip + 4).contains(&late), "{late} frames late");
    // A run's last frame may read as its end or as over, by rounding alone.
    let shown = |&at: &f32| if at > 0.99 { 0.0 } else { at };
    for (at, pair) in host.iter().zip(&client[late..]).enumerate() {
        let (host, client) = (shown(pair.0), shown(pair.1));
        assert!((host - client).abs() < 0.05, "frame {at}: {host} {client}");
    }
}

#[test]
fn a_ramp_stands_at_the_hosts_value_on_a_client_and_on_one_that_joins_later() {
    let level = level(&START);
    let mut peers = two_peers();
    queue(&mut peers, [set("power", 0.0, 4000.0)]);
    peers.run(2.0);
    peers.join(&level, 0.05, 96.5);
    peers.run(0.5);
    assert!(peers.drawn.values[POWER] > 0.2 && peers.drawn.values[POWER] < 0.8);
    for client in &peers.clients {
        assert!(close(client.drawn.values[POWER], peers.drawn.values[POWER]));
    }
    peers.run(3.0);
    peers.join(&level, 0.05, 0.0);
    peers.run(0.5);
    for client in &peers.clients {
        assert_eq!(client.drawn.values[POWER], 0.0);
    }
}

// The far client hears of the play after the host has finished drawing it.
#[test]
fn a_client_200_ms_away_draws_a_100_ms_play_whole_and_once() {
    let mut peers = two_peers();
    queue(&mut peers, [play("strike", 100.0)]);
    let frames = peers.watch(2.0);
    let host = streaks(&column(&frames, 0, strike));
    let client = streaks(&column(&frames, 1, strike));
    assert_eq!((host.len(), client.len()), (1, 1));
    assert!(client[0].len() >= 4, "{:?}", client[0]);
    assert!(client[0][0] < 0.25 && *client[0].last().unwrap() > 0.75);
    assert!(client[0].is_sorted());
    assert_same_but_late(&frames, strike);
}

#[test]
fn a_client_that_joins_partway_through_a_play_or_after_it_draws_none_of_it() {
    let level = level(&START);
    let mut peers = two_peers();
    queue(&mut peers, [play("strike", 1000.0)]);
    peers.run(0.3);
    peers.join(&level, 0.0, 12.0);
    let mut frames = peers.watch(1.5);
    peers.join(&level, 0.0, -3.0);
    frames.extend(peers.watch(1.5));
    for joiner in 2..4 {
        let drawn = frames.iter().filter_map(|drawn| drawn.get(joiner));
        assert!(drawn.clone().count() > 60);
        assert!(drawn.clone().all(|drawn| drawn.streaks[STRIKE] == 0.0));
        assert!(drawn.clone().all(|drawn| drawn.values[STRIKE] == 0.0));
    }
    // The next play reaches both.
    queue(&mut peers, [play("strike", 1000.0)]);
    let frames = peers.watch(2.0);
    for joiner in 2..4 {
        assert_eq!(streaks(&column(&frames, joiner, strike)).len(), 1);
    }
}

// Pin K1 on every peer.
#[test]
fn a_play_during_a_play_starts_over_on_every_peer() {
    let mut peers = two_peers();
    queue(&mut peers, [play("strike", 1000.0)]);
    let mut frames = peers.watch(0.5);
    queue(&mut peers, [play("strike", 1000.0)]);
    frames.extend(peers.watch(2.0));
    for peer in 0..2 {
        let runs = streaks(&column(&frames, peer, strike));
        assert_eq!(runs.len(), 2, "peer {peer}");
        assert!((0.45..0.55).contains(runs[0].last().unwrap()));
        assert!((57..=60).contains(&runs[1].len()), "a full period");
        assert_eq!(strike(&frames.last().unwrap()[peer]), 0.0);
    }
    assert_same_but_late(&frames, strike);
}

// Pin K2 on every peer. The client drew the play late, and takes the set at the
// host's value.
#[test]
fn a_set_during_a_play_stays_at_its_target_on_every_peer() {
    let mut peers = two_peers();
    queue(&mut peers, [play("strike", 1000.0)]);
    peers.run(0.5);
    queue(&mut peers, [set("strike", 0.9, 1000.0)]);
    peers.run(0.5);
    let host = peers.drawn.values[STRIKE];
    assert!((host - 0.7).abs() < 0.03, "{host}");
    assert!(close(peers.clients[0].drawn.values[STRIKE], host));
    peers.run(3.0);
    assert!(close(peers.drawn.values[STRIKE], 0.9));
    assert!(close(peers.clients[0].drawn.values[STRIKE], 0.9));
}

// Pin K3 on every peer.
#[test]
fn a_play_during_a_set_rests_at_0_on_every_peer() {
    let mut peers = two_peers();
    queue(&mut peers, [set("strike", 0.8, 4000.0)]);
    peers.run(2.0);
    queue(&mut peers, [play("strike", 500.0)]);
    let frames = peers.watch(4.0);
    for peer in 0..2 {
        let values = column(&frames, peer, |drawn| drawn.values[STRIKE]);
        let start = values.iter().position(|&at| at == 0.0).expect("from 0");
        assert!(values[start..start + 29].is_sorted(), "peer {peer}");
        assert!(values[start + 32..].iter().all(|&at| at == 0.0));
    }
}

// Pin K4 on every peer.
#[test]
fn two_plays_in_one_tick_start_one_streak_on_every_peer() {
    let mut peers = two_peers();
    queue(&mut peers, [play("strike", 500.0), play("strike", 500.0)]);
    let frames = peers.watch(2.0);
    for peer in 0..2 {
        assert_eq!(streaks(&column(&frames, peer, strike)).len(), 1);
    }
}

// A streak with two maps shows one a play, the same on every peer whatever its
// clock reads; one a `set` moves shows the first.
#[test]
fn every_peer_shows_one_map_a_play_and_over_many_plays_both() {
    const MAPS: u32 = 2;
    let level = level(&START);
    let mut peers = two_peers();
    peers.join(&level, 0.05, 4096.4);
    peers.run(0.5);
    let mut shown = [0; MAPS as usize];
    for _ in 0..24 {
        queue(&mut peers, [play("strike", 500.0)]);
        let frames = peers.watch(1.1);
        let maps: Vec<u32> = (0..3)
            .map(|peer| {
                let mut lit = frames
                    .iter()
                    .map(|drawn| &drawn[peer])
                    .filter(|drawn| strike(drawn) > 0.0)
                    .map(|drawn| drawn.plays[STRIKE] % MAPS);
                let map = lit.next().expect("the play is drawn");
                assert!(lit.all(|other| other == map), "one map a play");
                map
            })
            .collect();
        assert_eq!(maps, [maps[0]; 3]);
        shown[maps[0] as usize] += 1;
    }
    assert!(shown.iter().all(|&count| count >= 4), "{shown:?}");

    queue(&mut peers, [set("strike", 0.5, 300.0)]);
    for drawn in peers.watch(1.0).last().unwrap() {
        assert!(close(strike(drawn), 0.5));
        assert_eq!(drawn.plays[STRIKE], 0);
    }
}

// Skies stay out of the level digest, so a client's level may list its controls
// another way, or lack one.
#[test]
fn a_client_whose_level_orders_its_controls_differently_moves_the_right_one() {
    let mut peers = Peers::new(&level(&START));
    peers.join(
        &level(&[("strike", 0.0), ("fog", 0.4), ("power", 1.0)]),
        0.0,
        5.0,
    );
    peers.join(&level(&[("strike", 0.0)]), 0.0, 0.0);
    peers.run(0.1);
    queue(&mut peers, [set("power", 0.0, 1000.0)]);
    peers.run(0.6);
    let host = peers.drawn.values[POWER];
    assert!(host > 0.3 && host < 0.5);
    let reordered = &peers.clients[0].drawn.values;
    assert!(close(reordered[2], host));
    assert_eq!(reordered[..2], [0.0, 0.4]);
    assert_eq!(peers.clients[1].drawn.values, [0.0]);
}

// Each peer's limiter bounds its own screen; the wire carries script's value.
#[test]
fn each_peers_limiter_fades_a_cut_and_the_wire_keeps_it() {
    let level = level(&START);
    let mut peers = Peers::new(&level);
    peers.limiting = true;
    peers.join(&level, 0.0, 0.0);
    peers.run(0.5);
    queue(&mut peers, [set("power", 0.0, 0.0)]);
    let frames = peers.watch(1.0);
    for peer in 0..2 {
        let values = column(&frames, peer, |drawn| drawn.values[POWER]);
        let fading = values.iter().filter(|&&at| at > 0.0 && at < 1.0).count();
        assert!((13..=16).contains(&fading), "peer {peer}: {fading} frames");
        assert_eq!(*values.last().unwrap(), 0.0);
    }
    let (_, sent) = &peers.host.record()[0];
    assert_eq!(sent.value_at(peers.time), 0.0);
    assert_eq!(sent.period_ms, 0.0);
}
