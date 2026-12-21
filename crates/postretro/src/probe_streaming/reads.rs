//! Probe reads between the controller and the drain: permits, reads in
//! flight, ready records offered to the shared drain, plan-cut records (held
//! with their permit, never offered), and the requests the issuer takes. One probe-class record is one item, keyed
//! [`probe_read_key`].
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};

use super::controller::ProbeResidencyController;
use super::probe_permit_limit;
use super::route::{ProbeCompletion, ProbeReadResult};
use super::tables::PerClass;
use crate::streaming::drain_budget::{DrainItem, DrainRank};
use crate::streaming::request::{
    ReadIdentity, ReadRanges, ReadRequest, ReadTier, StreamResource, probe_of_read_key,
    probe_read_key,
};
use crate::streaming::shared_drain::SharedDrain;

/// Failed reads of one record before it is never requested again this
/// session: a record that fails three times is corrupt, not unlucky. Its
/// faces draw unbound.
pub(crate) const MAX_PROBE_READ_FAILURES: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Absent,
    InFlight,
    Ready,
    /// Taken by a drain whose plan's time budget did not reach it: held
    /// with its permit, never offered or charged again, planned in a later
    /// drain.
    Cut,
}

/// A read record waiting for a drain to admit it.
#[derive(Debug)]
pub(crate) struct ReadyRecord {
    pub(crate) key: u32,
    pub(crate) colour: Vec<u8>,
    pub(crate) distance: Vec<u8>,
}

impl ReadyRecord {
    pub(crate) fn probe(&self) -> u32 {
        probe_of_read_key(self.key).0
    }

    pub(crate) fn class(&self) -> ReflectionProbeClass {
        class_of_key(self.key)
    }

    pub(crate) fn bytes(&self) -> u64 {
        (self.colour.len() + self.distance.len()) as u64
    }
}

pub(crate) fn class_of_key(key: u32) -> ReflectionProbeClass {
    if probe_of_read_key(key).1 {
        ReflectionProbeClass::World
    } else {
        ReflectionProbeClass::Water
    }
}

pub(crate) fn key_of(class: ReflectionProbeClass, probe: u32) -> u32 {
    probe_read_key(probe, class == ReflectionProbeClass::World)
}

/// The session's reads. Every record in flight, ready or cut by a plan's time
/// budget holds one permit, and one a drain placed keeps it until its batch
/// lands or it is taken back, so permits bound the tile bytes in hand and on
/// the stream thread together:
/// at most [`super::MAX_PROBE_STREAM_PERMITS`] records.
#[derive(Debug)]
pub(crate) struct ProbeReads {
    /// Per read key.
    phase: Vec<Phase>,
    failures: Vec<u8>,
    /// Per probe, its tile index per class (`u32::MAX` for none).
    tiles: Vec<PerClass<u32>>,
    ready: Vec<ReadyRecord>,
    /// Records a plan's time budget did not reach, in the order it left
    /// them. Each holds its permit.
    cut: Vec<ReadyRecord>,
    permits: usize,
    /// Of `permits`, those of records a drain took and has not answered for.
    /// Their keys are absent, so a probe evicted while its batch is out reads
    /// again at once, under a permit of its own.
    placed: usize,
    identity: ReadIdentity,
    failure_warned: bool,
}

impl ProbeReads {
    /// Reads over the level's records, in record order: each probe's tile
    /// index per class locates its record in the class's region.
    pub(crate) fn new(records: &[ReflectionProbeRecord], identity: ReadIdentity) -> Self {
        let tiles: Vec<PerClass<u32>> = records
            .iter()
            .map(|probe| PerClass {
                water: probe.tile(ReflectionProbeClass::Water).unwrap_or(u32::MAX),
                world: probe.tile(ReflectionProbeClass::World).unwrap_or(u32::MAX),
            })
            .collect();
        let keys = tiles.len() * 2;
        Self {
            phase: vec![Phase::Absent; keys],
            failures: vec![0; keys],
            tiles,
            ready: Vec::new(),
            cut: Vec::new(),
            permits: 0,
            placed: 0,
            identity,
            failure_warned: false,
        }
    }

    /// Read keys this session addresses: two per probe.
    pub(crate) fn key_count(&self) -> u32 {
        self.phase.len() as u32
    }

    #[cfg(test)]
    pub(crate) fn permits_in_use(&self) -> usize {
        self.permits
    }

    /// Tile bytes of the ready and cut records, held until a drain installs
    /// or drops them.
    #[cfg(test)]
    pub(crate) fn ready_bytes(&self) -> u64 {
        self.ready
            .iter()
            .chain(&self.cut)
            .map(ReadyRecord::bytes)
            .sum()
    }

    fn release(&mut self, key: u32) {
        self.phase[key as usize] = Phase::Absent;
        self.permits -= 1;
    }

    /// Takes one completion: a read record whose probe is still a target and
    /// not planned becomes ready; anything else frees its permit. A
    /// completion from another session, or for a record not in flight, is
    /// dropped. Returns its charged bytes for the caller to release.
    pub(crate) fn admit(
        &mut self,
        completion: ProbeCompletion,
        controller: &ProbeResidencyController,
    ) -> u64 {
        let ProbeCompletion {
            request,
            result,
            charged_bytes,
        } = completion;
        let key = request.key;
        if request.identity != self.identity
            || self.phase.get(key as usize) != Some(&Phase::InFlight)
        {
            return charged_bytes;
        }
        let (probe, _) = probe_of_read_key(key);
        let class = class_of_key(key);
        match result {
            ProbeReadResult::Read { colour, distance }
                if controller.target(class, probe).is_some()
                    && !controller.is_planned(class, probe) =>
            {
                self.phase[key as usize] = Phase::Ready;
                self.ready.push(ReadyRecord {
                    key,
                    colour,
                    distance,
                });
            }
            ProbeReadResult::Read { .. } | ProbeReadResult::Cancelled => {
                self.release(key);
            }
            ProbeReadResult::Failed(error) => {
                self.failures[key as usize] = self.failures[key as usize].saturating_add(1);
                if !self.failure_warned {
                    self.failure_warned = true;
                    log::warn!(
                        "[Probe streaming] reading probe {probe}'s {class} record failed: {error}; \
                         it is read again up to {MAX_PROBE_READ_FAILURES} times, and draws \
                         unbound meanwhile"
                    );
                }
                self.release(key);
            }
        }
        charged_bytes
    }

    /// Offers each ready record still targeted to the drain at its live rank;
    /// one no longer targeted, or already planned, is dropped now. A cut
    /// record is never offered: it was charged once, in the drain that took
    /// it. One whose probe left the targets is dropped now too.
    pub(crate) fn offer(&mut self, controller: &ProbeResidencyController, drain: &mut SharedDrain) {
        let mut index = 0;
        while index < self.cut.len() {
            let record = &self.cut[index];
            let (class, probe) = (record.class(), record.probe());
            if controller.target(class, probe).is_some() && !controller.is_planned(class, probe) {
                index += 1;
            } else {
                let key = self.cut.remove(index).key;
                self.release(key);
            }
        }
        let mut index = 0;
        while index < self.ready.len() {
            let record = &self.ready[index];
            let (class, probe) = (record.class(), record.probe());
            match controller
                .target(class, probe)
                .filter(|_| !controller.is_planned(class, probe))
            {
                Some(target) => {
                    drain.offer(DrainItem {
                        rank: DrainRank::reflection_probe(
                            target.drain_class,
                            target.priority,
                            target.lead,
                            record.key,
                        ),
                        bytes: record.bytes(),
                    });
                    index += 1;
                }
                None => {
                    let key = self.ready.swap_remove(index).key;
                    self.release(key);
                }
            }
        }
    }

    /// The ready records `drain` admitted, per class, in admission order.
    /// Each keeps its permit until the caller says what became of it: exactly
    /// one [`Self::release_placed`] each.
    pub(crate) fn take_admitted(&mut self, drain: &SharedDrain) -> Vec<ReadyRecord> {
        let mut taken = Vec::new();
        for key in drain.admitted_keys(StreamResource::ReflectionProbe) {
            if let Some(at) = (0..self.ready.len()).find(|&at| self.ready[at].key == key) {
                taken.push(self.ready.swap_remove(at));
            }
        }
        for record in &taken {
            self.phase[record.key as usize] = Phase::Absent;
        }
        self.placed += taken.len();
        taken
    }

    /// The records earlier plans cut, oldest first, taken for this drain's
    /// plan uncharged: each keeps its permit until the caller says what became
    /// of it, as [`Self::take_admitted`]'s do.
    pub(crate) fn take_cut(&mut self) -> Vec<ReadyRecord> {
        let taken = std::mem::take(&mut self.cut);
        for record in &taken {
            self.phase[record.key as usize] = Phase::Absent;
        }
        self.placed += taken.len();
        taken
    }

    /// Records the plan did not reach: each keeps its permit, uncharged, and
    /// waits for a later drain's plan, never offered again.
    pub(crate) fn keep_cut(&mut self, records: Vec<ReadyRecord>) {
        debug_assert!(records.len() <= self.placed, "only taken records are cut");
        self.placed -= records.len().min(self.placed);
        for record in &records {
            self.phase[record.key as usize] = Phase::Cut;
        }
        self.cut.extend(records);
    }

    /// Frees the permits of `count` taken records: their batch landed, or the
    /// drain did not place them.
    pub(crate) fn release_placed(&mut self, count: usize) {
        debug_assert!(count <= self.placed, "a placed permit is freed once");
        let count = count.min(self.placed);
        self.placed -= count;
        self.permits -= count;
    }

    /// Frees every taken record's permit: the level's streaming stops, and
    /// nothing out lands.
    pub(crate) fn release_all_placed(&mut self) {
        self.release_placed(self.placed);
    }

    /// Submits every read the permits allow: the mandatory tier of both
    /// classes first, each class in capacity order, then the optional band,
    /// which stops at half the permits. A record already in hand, or one that
    /// failed too often, is not read. `tile_ranges` locates a class's tile
    /// (its colour chain and distance tile) in the file.
    pub(crate) fn request(
        &mut self,
        controller: &ProbeResidencyController,
        tile_ranges: &dyn Fn(ReflectionProbeClass, u32) -> Option<(Range<u64>, Range<u64>)>,
        submit: &mut dyn FnMut(ReadRequest) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        for tier in [ReadTier::Mandatory, ReadTier::Optional] {
            for class in ReflectionProbeClass::ALL {
                for probe in controller.wanted(class) {
                    let key = key_of(class, probe);
                    if self.phase[key as usize] != Phase::Absent
                        || self.failures[key as usize] >= MAX_PROBE_READ_FAILURES
                    {
                        continue;
                    }
                    let Some(target) = controller.target(class, probe) else {
                        continue;
                    };
                    if target.drain_class.tier() != tier {
                        continue;
                    }
                    if self.permits >= probe_permit_limit(target.drain_class) {
                        break;
                    }
                    let Some((colour, distance)) =
                        tile_ranges(class, self.tiles[probe as usize][class])
                    else {
                        continue;
                    };
                    submit(ReadRequest {
                        resource: StreamResource::ReflectionProbe,
                        key,
                        class: target.drain_class,
                        identity: self.identity,
                        ranges: ReadRanges::pair(colour, distance),
                    })?;
                    self.phase[key as usize] = Phase::InFlight;
                    self.permits += 1;
                }
            }
        }
        Ok(())
    }

    /// Every read in flight returns to absent, its permit freed: the issuer
    /// it went to is retiring, and the read is made again on the next one.
    pub(crate) fn cancel_in_flight(&mut self) {
        for key in 0..self.phase.len() as u32 {
            if self.phase[key as usize] == Phase::InFlight {
                self.release(key);
            }
        }
    }

    /// Drops every ready and cut record, freeing its permit and bytes.
    pub(crate) fn release_ready(&mut self) {
        let ready = std::mem::take(&mut self.ready);
        let cut = std::mem::take(&mut self.cut);
        for record in ready.into_iter().chain(cut) {
            self.release(record.key);
        }
    }

    /// Whether `class`'s record of `probe` is in flight or ready (tests).
    #[cfg(test)]
    pub(crate) fn in_hand(&self, class: ReflectionProbeClass, probe: u32) -> bool {
        self.phase[key_of(class, probe) as usize] != Phase::Absent
    }

    /// Ready records, in arrival order (tests).
    #[cfg(test)]
    pub(crate) fn ready(&self) -> &[ReadyRecord] {
        &self.ready
    }

    /// Records a plan's budget cut, oldest first (tests).
    #[cfg(test)]
    pub(crate) fn cut(&self) -> &[ReadyRecord] {
        &self.cut
    }
}
