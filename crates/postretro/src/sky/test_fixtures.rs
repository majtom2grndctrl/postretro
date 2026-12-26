// A host and its clients drawing one level's sky controls, their records carried as snapshot bytes.
// See: context/lib/testing_guide.md

use std::collections::VecDeque;

use postretro_foundation::{SkyControlPlay, SkyControlSet};
use postretro_level_format::sky::{SkyControl, SkySection};
use postretro_net::wire::{WireSkyControls, decode, encode};
use postretro_render_cpu::flash_limiter::{
    LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame,
};
use postretro_render_cpu::sky::DrawnControls;

use super::state::{SkyControlCall, SkyControls};
use crate::netcode::{sky_controls_from_wire, sky_controls_to_wire};

/// One fixed tick and one drawn frame.
pub(super) const FRAME: f64 = 1.0 / 60.0;

/// A level whose sky uses these controls, in this order.
pub(super) fn level(controls: &[(&str, f32)]) -> SkySection {
    SkySection {
        controls: controls
            .iter()
            .map(|&(name, start)| SkyControl {
                name: name.to_owned(),
                start,
            })
            .collect(),
        skies: Vec::new(),
        images: Vec::new(),
        textures: Vec::new(),
    }
}

pub(super) fn set(control: &str, value: f32, period_ms: f32) -> SkyControlCall {
    SkyControlCall::Set(SkyControlSet {
        control: control.to_owned(),
        value,
        period_ms,
    })
}

pub(super) fn play(control: &str, period_ms: f32) -> SkyControlCall {
    SkyControlCall::Play(SkyControlPlay {
        control: control.to_owned(),
        period_ms,
    })
}

pub(super) fn limiter(enabled: bool) -> LimiterFrameUniform {
    let elapsed = LimiterFrameInput {
        elapsed_seconds: FRAME as f32,
    };
    pack_limiter_frame(elapsed, enabled, false)
}

pub(super) fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-3
}

/// `controls`' record as its bytes arrive at another peer.
pub(super) fn sent(controls: &SkyControls) -> Vec<u8> {
    encode(&sky_controls_to_wire(controls.record()))
}

pub(super) struct Client {
    pub(super) controls: SkyControls,
    pub(super) drawn: DrawnControls,
    /// Seconds a snapshot takes to arrive.
    delay: f64,
    /// Its script clock less the host's.
    pub(super) ahead: f64,
    inbox: VecDeque<(f64, Vec<u8>)>,
}

pub(super) struct Peers {
    pub(super) host: SkyControls,
    /// What the host drew last.
    pub(super) drawn: DrawnControls,
    pub(super) clients: Vec<Client>,
    /// The host's script clock.
    pub(super) time: f64,
    pub(super) limiting: bool,
    ticks: u32,
}

impl Peers {
    /// A host alone, with its limiter off.
    pub(super) fn new(level: &SkySection) -> Self {
        Self {
            host: SkyControls::for_level(level),
            drawn: DrawnControls::default(),
            clients: Vec::new(),
            time: 0.0,
            limiting: false,
            ticks: 0,
        }
    }

    /// Joins a client now, its level the same but for `level`'s own order.
    pub(super) fn join(&mut self, level: &SkySection, delay: f64, ahead: f64) {
        self.clients.push(Client {
            controls: SkyControls::for_level(level),
            drawn: DrawnControls::default(),
            delay,
            ahead,
            inbox: VecDeque::new(),
        });
    }

    /// One tick, its snapshot where one is due, and one frame on every peer.
    pub(super) fn step(&mut self) {
        self.time += FRAME;
        self.ticks += 1;
        self.host.apply_pending(self.time);
        let limiter = limiter(self.limiting);
        if let Some(drawn) = self.host.present(self.time, &limiter) {
            self.drawn.clone_from(drawn);
        }
        self.host.finish_presentation(true);
        for client in &mut self.clients {
            if self.ticks.is_multiple_of(2) {
                client.inbox.push_back((self.time, sent(&self.host)));
            }
            let mut newest = None;
            while client
                .inbox
                .front()
                .is_some_and(|(at, _)| at + client.delay <= self.time)
            {
                newest = client.inbox.pop_front();
            }
            let record = newest.map(|(_, bytes)| {
                let record: WireSkyControls = decode(&bytes).expect("the record decodes");
                record.validate().expect("the record validates");
                sky_controls_from_wire(record)
            });
            let now = self.time + client.ahead;
            client
                .controls
                .intake_received(record, Some(client.ahead), now);
            if let Some(drawn) = client.controls.present(now, &limiter) {
                client.drawn.clone_from(drawn);
            }
            client.controls.finish_presentation(true);
        }
    }

    pub(super) fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            self.step();
        }
    }

    /// Runs `seconds`, giving every peer's drawn controls each frame, the
    /// host's first.
    pub(super) fn watch(&mut self, seconds: f64) -> Vec<Vec<DrawnControls>> {
        (0..(seconds / FRAME).round() as u32)
            .map(|_| {
                self.step();
                let clients = self.clients.iter().map(|client| &client.drawn);
                std::iter::once(&self.drawn)
                    .chain(clients)
                    .cloned()
                    .collect()
            })
            .collect()
    }
}
