//! The controller's per-drain orderings, kept by change: departures,
//! capacity victims, the mandatory set, requestable targets and retry
//! candidates. Each cluster sits in each under the key it had when last
//! re-keyed, and only clusters whose state, class or target changed since
//! are re-keyed, so no drain walks every cluster or every target to decide
//! them. A drain copies each ordering it hands the renderer.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Capacity order)

use std::cmp::{Ordering, Reverse};
use std::collections::BTreeSet;

use super::*;

/// When a cluster was last seen, drawn or targeted: never, at a target
/// update's time, or still seen now. Kept lazily, so a target update stamps
/// only what changed: a cluster still seen is `Live`, every live cluster
/// sharing the update's time, and takes the time of the last update that saw
/// it once it stops.
#[derive(Debug, Clone, Copy)]
pub(super) enum Seen {
    Never,
    At(f64),
    Live,
}

impl Seen {
    const fn rank(self) -> u8 {
        match self {
            Self::Never => 0,
            Self::At(_) => 1,
            Self::Live => 2,
        }
    }

    /// The seconds it stands for, `now` while live; negative infinity never.
    pub(super) fn seconds(self, now: Option<f64>) -> f64 {
        match self {
            Self::Never => f64::NEG_INFINITY,
            Self::At(seconds) => seconds,
            Self::Live => now.unwrap_or(f64::NEG_INFINITY),
        }
    }

    /// Stops being live at the last update that saw it.
    pub(super) fn stamped(last_update: Option<f64>) -> Self {
        last_update.map_or(Self::Never, Self::At)
    }
}

impl PartialEq for Seen {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Seen {}

impl PartialOrd for Seen {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Seen {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::At(left), Self::At(right)) => left.total_cmp(right),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// Least recently seen first: last drawn, then last targeted, then id.
pub(super) type DepartureKey = (Seen, Seen, u32);
/// The pressure comparator: class rank, lower priority, farthest lead, then
/// least recently seen.
pub(super) type VictimKey = (u8, u32, Reverse<u32>, Seen, Seen, u32);
/// Request order: class, higher priority, nearest lead, then id.
pub(super) type RequestKey = (TargetClass, Reverse<u32>, u32, u32);

/// Where one cluster sits in the orderings, as last re-keyed.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Indexed {
    departure: Option<DepartureKey>,
    victim: Option<VictimKey>,
    mandatory: bool,
    request: Option<RequestKey>,
    read_retry: bool,
    cap_retry: Option<Seen>,
    /// Queued to be re-keyed.
    dirty: bool,
    /// Queued for the next target update to recompute its class.
    class_dirty: bool,
}

/// Work the walks did, counted per cluster they visited: what the bounded
/// walk tests read at cluster counts N and 4N.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WalkWork {
    /// Clusters a target update recomputed a class for.
    pub(crate) classified: u64,
    /// Clusters re-keyed in the orderings.
    pub(crate) rekeyed: u64,
    /// Failed clusters a target update checked for a retry.
    pub(crate) retry_checks: u64,
    /// Keys the workers' target table was told about: each change, or
    /// every target on a whole publish.
    pub(crate) published: u64,
}

#[derive(Debug, Default)]
pub(super) struct TargetIndex {
    dirty: Vec<u32>,
    class_dirty: Vec<u32>,
    departures: BTreeSet<DepartureKey>,
    victims: BTreeSet<VictimKey>,
    mandatory: BTreeSet<u32>,
    requests: BTreeSet<RequestKey>,
    /// Read failures, targeted and returned once, that retry when the
    /// horizon next changes.
    read_retries: BTreeSet<u32>,
    /// Targeted whole-map-cap refusals, by their refusal time: each retries
    /// one hysteresis window after it.
    cap_retries: BTreeSet<(Seen, u32)>,
    /// Clusters whose suppression a horizon change, or a planned resize of the
    /// pool, lifts.
    pub(super) suppressed: BTreeSet<u32>,
    /// Running hysteresis timers by start, on the hysteresis clock.
    pub(super) hysteresis: BTreeSet<(Seen, u32)>,
    /// Clusters whose target membership changed since the last hand-off
    /// told the renderer.
    pub(super) unsent: BTreeSet<u32>,
    /// Clusters whose membership or drain class changed since the workers'
    /// target table last heard.
    unpublished: BTreeSet<u32>,
    /// The workers' table is new: the next publish sends every target.
    publish_whole: bool,
    /// Clusters by residency state, in `ClusterResidencyState` order.
    state_counts: [usize; 7],
    /// Per cluster, the other side of each of its seam portals: a visible
    /// cluster warms each of them.
    pub(super) seam_partners: Vec<Vec<u32>>,
    /// The latest target update's visible clusters.
    pub(super) prev_visible: BTreeSet<u32>,
    #[cfg(test)]
    pub(super) work: WalkWork,
}

impl Indexed {
    /// In the departure order as last re-keyed.
    pub(super) const fn is_departure(&self) -> bool {
        self.departure.is_some()
    }

    /// In the victim order as last re-keyed.
    pub(super) const fn is_victim(&self) -> bool {
        self.victim.is_some()
    }
}

impl TargetIndex {
    pub(super) fn new(topology: &PlannerTopology) -> Self {
        let cluster_count = topology.cluster_count();
        let mut seam_partners = vec![Vec::new(); cluster_count];
        for seam in &topology.seam_portals {
            seam_partners[seam.back_cluster_id as usize].push(seam.front_cluster_id);
            seam_partners[seam.front_cluster_id as usize].push(seam.back_cluster_id);
        }
        for partners in &mut seam_partners {
            partners.sort_unstable();
            partners.dedup();
        }
        let mut state_counts = [0; 7];
        state_counts[ClusterResidencyState::Absent as usize] = cluster_count;
        Self {
            seam_partners,
            state_counts,
            publish_whole: true,
            ..Self::default()
        }
    }

    pub(super) fn state_count(&self, state: ClusterResidencyState) -> usize {
        self.state_counts[state as usize]
    }

    /// Clusters whose state changed since the last target update, for it to
    /// reclassify; each leaves the queue.
    pub(super) fn take_class_dirty(&mut self, states: &mut [ClusterState]) -> Vec<u32> {
        let dirty = std::mem::take(&mut self.class_dirty);
        for &cluster_id in &dirty {
            states[cluster_id as usize].indexed.class_dirty = false;
        }
        dirty
    }

    pub(super) fn departures(&self) -> impl Iterator<Item = u32> + '_ {
        self.departures.iter().map(|key| key.2)
    }

    pub(super) fn victims(&self) -> impl Iterator<Item = u32> + '_ {
        self.victims.iter().map(|key| key.5)
    }

    pub(super) fn mandatory(&self) -> impl Iterator<Item = u32> + '_ {
        self.mandatory.iter().copied()
    }

    pub(super) fn requests(&self) -> impl Iterator<Item = &RequestKey> + '_ {
        self.requests.iter()
    }

    pub(super) fn read_retries(&self) -> impl Iterator<Item = u32> + '_ {
        self.read_retries.iter().copied()
    }

    /// Whole-map-cap refusals due a retry at `now`, out of the queue.
    pub(super) fn take_due_cap_retries(
        &mut self,
        states: &mut [ClusterState],
        now: f64,
    ) -> Vec<u32> {
        let mut due = Vec::new();
        while let Some(&(refused_at, cluster_id)) = self.cap_retries.first() {
            if now - refused_at.seconds(None) < HYSTERESIS_SECONDS {
                break;
            }
            self.cap_retries.pop_first();
            states[cluster_id as usize].indexed.cap_retry = None;
            due.push(cluster_id);
        }
        due
    }

    pub(super) fn is_clean(&self) -> bool {
        self.dirty.is_empty()
    }
}

impl ClusterState {
    pub(super) fn seen_visible(&self) -> Seen {
        if self.visible_live {
            Seen::Live
        } else {
            self.last_visible
        }
    }

    pub(super) fn seen_target(&self) -> Seen {
        if self.target_live {
            Seen::Live
        } else {
            self.last_target
        }
    }
}

/// What the workers' target table needs this frame.
#[derive(Debug, PartialEq)]
pub(crate) enum WorkerTargets {
    /// The table is new: publish every target ([`ShResidencyController::target_classes`]).
    Whole,
    /// Each cluster whose membership or class changed since the last
    /// publish, with its class now, `None` once it left the targets.
    Changes(Vec<(u32, Option<DrainClass>)>),
}

impl ShResidencyController {
    /// The workers' target table changes since it last heard, bounded by
    /// what changed: each changed cluster once. A new table (the first call,
    /// or after [`Self::republish_worker_targets`]) gets every target once.
    pub(crate) fn take_worker_target_changes(&mut self) -> WorkerTargets {
        let changed = std::mem::take(&mut self.index.unpublished);
        if std::mem::take(&mut self.index.publish_whole) {
            #[cfg(test)]
            {
                self.index.work.published += self.targets.len() as u64;
            }
            return WorkerTargets::Whole;
        }
        #[cfg(test)]
        {
            self.index.work.published += changed.len() as u64;
        }
        WorkerTargets::Changes(
            changed
                .into_iter()
                .map(|cluster_id| {
                    let class = self.targets.contains(&cluster_id).then(|| {
                        self.states[cluster_id as usize]
                            .class
                            .map_or(DrainClass::Hysteresis, TargetClass::drain_class)
                    });
                    (cluster_id, class)
                })
                .collect(),
        )
    }

    /// The workers' target table was replaced: its next publish is whole.
    pub(crate) fn republish_worker_targets(&mut self) {
        self.index.publish_whole = true;
    }
}

impl ShResidencyController {
    /// Something a cluster's place in the orderings reads changed.
    pub(super) fn mark_dirty(&mut self, cluster_id: u32) {
        let indexed = &mut self.states[cluster_id as usize].indexed;
        if !indexed.dirty {
            indexed.dirty = true;
            self.index.dirty.push(cluster_id);
        }
    }

    /// The cluster's residency state moves to `state`: counted, re-keyed, and
    /// reclassified at the next target update (a held frame's classes read
    /// whether a cluster holds its payload). Staying put changes nothing.
    pub(super) fn set_state(&mut self, cluster_id: u32, state: ClusterResidencyState) {
        let cluster = &mut self.states[cluster_id as usize];
        if cluster.state == state {
            return;
        }
        self.index.state_counts[cluster.state as usize] -= 1;
        self.index.state_counts[state as usize] += 1;
        cluster.state = state;
        self.mark_reclassify(cluster_id);
    }

    /// The next target update recomputes the cluster's class, and its place
    /// in the orderings is re-keyed.
    pub(super) fn mark_reclassify(&mut self, cluster_id: u32) {
        let indexed = &mut self.states[cluster_id as usize].indexed;
        if !indexed.class_dirty {
            indexed.class_dirty = true;
            self.index.class_dirty.push(cluster_id);
        }
        self.mark_dirty(cluster_id);
    }

    /// Whether the cluster is evicting: no departure, victim or sample.
    /// Kept in `part_evicted` meanwhile, a departure by default.
    pub(super) fn set_evicting(&mut self, cluster_id: u32, evicting: bool) {
        self.states[cluster_id as usize].evicting = evicting;
        if evicting {
            self.part_evicted.entry(cluster_id).or_insert(false);
        } else {
            self.part_evicted.remove(&cluster_id);
        }
        self.mark_dirty(cluster_id);
    }

    /// The cluster's target membership, class and priority: the renderer
    /// learns membership at the next hand-off, and the cluster's seen times
    /// stop being live once it is no target (or a Hysteresis one).
    pub(super) fn set_target(&mut self, cluster_id: u32, directive: Option<TargetDirective>) {
        let targeted = directive.is_some();
        let worker_class = |class: Option<TargetClass>| class.map(TargetClass::drain_class);
        if worker_class(self.states[cluster_id as usize].class)
            != worker_class(directive.map(|directive| directive.class))
            || self.targets.contains(&cluster_id) != targeted
        {
            self.index.unpublished.insert(cluster_id);
        }
        if self.targets.contains(&cluster_id) != targeted {
            if targeted {
                self.targets.insert(cluster_id);
            } else {
                self.targets.remove(&cluster_id);
            }
            if !self.index.unsent.remove(&cluster_id) {
                self.index.unsent.insert(cluster_id);
            }
        }
        let last_update = self.last_time;
        let state = &mut self.states[cluster_id as usize];
        state.class = directive.map(|directive| directive.class);
        state.effective_priority = directive.map_or(0, |directive| directive.effective_priority);
        let target_live =
            directive.is_some_and(|directive| directive.class != TargetClass::Hysteresis);
        if state.target_live && !target_live {
            state.last_target = Seen::stamped(last_update);
        }
        state.target_live = target_live;
        self.mark_dirty(cluster_id);
    }

    /// Whether a targeted cluster is drawn this update.
    pub(super) fn set_visible_live(&mut self, cluster_id: u32, live: bool) {
        let last_update = self.last_time;
        let state = &mut self.states[cluster_id as usize];
        if state.visible_live && !live {
            state.last_visible = Seen::stamped(last_update);
        }
        state.visible_live = live;
        self.mark_dirty(cluster_id);
    }

    pub(super) fn set_suppressed(&mut self, cluster_id: u32, suppressed: bool) {
        self.states[cluster_id as usize].suppressed = suppressed;
        if suppressed {
            self.index.suppressed.insert(cluster_id);
        } else {
            self.index.suppressed.remove(&cluster_id);
        }
    }

    /// The cluster's hysteresis timer, on the hysteresis clock, or none.
    pub(super) fn set_hysteresis_start(&mut self, cluster_id: u32, start: Option<f64>) {
        let state = &mut self.states[cluster_id as usize];
        if let Some(old) = state.hysteresis_started_at {
            self.index.hysteresis.remove(&(Seen::At(old), cluster_id));
        }
        state.hysteresis_started_at = start;
        if let Some(start) = start {
            self.index.hysteresis.insert((Seen::At(start), cluster_id));
        }
    }

    /// Re-key every cluster queued since the last refresh.
    pub(super) fn refresh_index(&mut self) {
        while let Some(cluster_id) = self.index.dirty.pop() {
            self.states[cluster_id as usize].indexed.dirty = false;
            self.rekey(cluster_id);
        }
        #[cfg(test)]
        self.assert_index_matches_states();
    }

    fn rekey(&mut self, cluster_id: u32) {
        #[cfg(test)]
        {
            self.index.work.rekeyed += 1;
        }
        let departure = self.departure_key(cluster_id);
        let victim = self.victim_key(cluster_id);
        let mandatory = self.is_mandatory_target(cluster_id);
        let request = self.request_key(cluster_id);
        let read_retry = self.waits_on_horizon_retry(cluster_id);
        let cap_retry = self.cap_retry_key(cluster_id);
        let index = &mut self.index;
        let indexed = &mut self.states[cluster_id as usize].indexed;
        replace_key(&mut index.departures, &mut indexed.departure, departure);
        replace_key(&mut index.victims, &mut indexed.victim, victim);
        if indexed.mandatory != mandatory {
            indexed.mandatory = mandatory;
            if mandatory {
                index.mandatory.insert(cluster_id);
            } else {
                index.mandatory.remove(&cluster_id);
            }
        }
        replace_key(&mut index.requests, &mut indexed.request, request);
        if indexed.read_retry != read_retry {
            indexed.read_retry = read_retry;
            if read_retry {
                index.read_retries.insert(cluster_id);
            } else {
                index.read_retries.remove(&cluster_id);
            }
        }
        if indexed.cap_retry != cap_retry {
            if let Some(old) = indexed.cap_retry {
                index.cap_retries.remove(&(old, cluster_id));
            }
            if let Some(new) = cap_retry {
                index.cap_retries.insert((new, cluster_id));
            }
            indexed.cap_retry = cap_retry;
        }
    }

    /// An expired departure: Sampleable, not leaving, and no target.
    fn departure_key(&self, cluster_id: u32) -> Option<DepartureKey> {
        let state = &self.states[cluster_id as usize];
        (state.state == ClusterResidencyState::Sampleable
            && !state.evicting
            && !self.targets.contains(&cluster_id)
            && !self.topology.hints.pinned.contains(&cluster_id)
            && !state.class.is_some_and(TargetClass::is_mandatory))
        .then(|| (state.seen_visible(), state.seen_target(), cluster_id))
    }

    /// A Sampleable optional target the frame does not draw outside its
    /// targets: a capacity victim. A just-installed cluster is protected
    /// until it composes.
    fn victim_key(&self, cluster_id: u32) -> Option<VictimKey> {
        let state = &self.states[cluster_id as usize];
        (self.targets.contains(&cluster_id)
            && state.state == ClusterResidencyState::Sampleable
            && !state.evicting
            && state.class.is_some_and(TargetClass::is_optional)
            && !self.drawn_outside_targets.contains(&cluster_id))
        .then(|| {
            (
                self.pressure_class_rank(cluster_id),
                state.effective_priority,
                Reverse(self.reach_lead(cluster_id)),
                state.seen_visible(),
                state.seen_target(),
                cluster_id,
            )
        })
    }

    /// An absent target, in request order; whether it may read now is the
    /// hold's to say when the request is taken.
    fn request_key(&self, cluster_id: u32) -> Option<RequestKey> {
        let state = &self.states[cluster_id as usize];
        (self.targets.contains(&cluster_id) && state.state == ClusterResidencyState::Absent).then(
            || {
                (
                    state.class.unwrap_or(TargetClass::Hysteresis),
                    Reverse(state.effective_priority),
                    self.reach_lead(cluster_id),
                    cluster_id,
                )
            },
        )
    }

    /// A targeted read failure that has left the targets once and not spent
    /// its retry: it retries once the horizon changes.
    fn waits_on_horizon_retry(&self, cluster_id: u32) -> bool {
        let state = &self.states[cluster_id as usize];
        state.state == ClusterResidencyState::Failed
            && self.targets.contains(&cluster_id)
            && state.failure.is_some_and(|failure| {
                failure.cause == FailureCause::Read && failure.left_target && !failure.retry_spent
            })
    }

    /// A targeted whole-map-cap refusal, keyed by its refusal time.
    fn cap_retry_key(&self, cluster_id: u32) -> Option<Seen> {
        let state = &self.states[cluster_id as usize];
        if state.state != ClusterResidencyState::Failed || !self.targets.contains(&cluster_id) {
            return None;
        }
        match state.failure.map(|failure| failure.cause) {
            Some(FailureCause::WholeMapCap { refused_at }) => Some(Seen::At(refused_at)),
            _ => None,
        }
    }

    pub(super) fn is_mandatory_target(&self, cluster_id: u32) -> bool {
        self.targets.contains(&cluster_id)
            && self.states[cluster_id as usize]
                .class
                .is_some_and(TargetClass::is_mandatory)
    }

    /// Tests: put a cluster in `state` as a fixture, kept in the orderings.
    #[cfg(test)]
    pub(super) fn force_state(&mut self, cluster_id: u32, state: ClusterResidencyState) {
        self.set_state(cluster_id, state);
        self.refresh_index();
    }

    /// Tests: suppress a cluster as a fixture.
    #[cfg(test)]
    pub(super) fn force_suppressed(&mut self, cluster_id: u32, suppressed: bool) {
        self.set_suppressed(cluster_id, suppressed);
        self.mark_reclassify(cluster_id);
        self.refresh_index();
    }

    /// The work the walks have done since the controller was made.
    #[cfg(test)]
    pub(crate) fn walk_work(&self) -> WalkWork {
        self.index.work
    }

    /// Tests: every ordering holds exactly the keys the states give, and the
    /// state counts match a full count.
    #[cfg(test)]
    fn assert_index_matches_states(&self) {
        let clusters = 0..self.states.len() as u32;
        let departures: BTreeSet<_> = clusters
            .clone()
            .filter_map(|id| self.departure_key(id))
            .collect();
        assert_eq!(
            self.index.departures, departures,
            "departure order is stale"
        );
        let victims: BTreeSet<_> = clusters
            .clone()
            .filter_map(|id| self.victim_key(id))
            .collect();
        assert_eq!(self.index.victims, victims, "victim order is stale");
        let mandatory: BTreeSet<_> = clusters
            .clone()
            .filter(|&id| self.is_mandatory_target(id))
            .collect();
        assert_eq!(self.index.mandatory, mandatory, "mandatory set is stale");
        let requests: BTreeSet<_> = clusters
            .clone()
            .filter_map(|id| self.request_key(id))
            .collect();
        assert_eq!(self.index.requests, requests, "request order is stale");
        let read_retries: BTreeSet<_> = clusters
            .clone()
            .filter(|&id| self.waits_on_horizon_retry(id))
            .collect();
        assert_eq!(
            self.index.read_retries, read_retries,
            "read retries are stale"
        );
        let cap_retries: BTreeSet<_> = clusters
            .clone()
            .filter_map(|id| self.cap_retry_key(id).map(|key| (key, id)))
            .collect();
        assert_eq!(self.index.cap_retries, cap_retries, "cap retries are stale");
        let suppressed: BTreeSet<_> = clusters
            .clone()
            .filter(|&id| self.states[id as usize].suppressed)
            .collect();
        assert_eq!(self.index.suppressed, suppressed, "suppressed set is stale");
        let hysteresis: BTreeSet<_> = clusters
            .clone()
            .filter_map(|id| {
                self.states[id as usize]
                    .hysteresis_started_at
                    .map(|start| (Seen::At(start), id))
            })
            .collect();
        assert!(
            self.index.hysteresis.is_subset(&hysteresis),
            "a hysteresis timer outlived its start"
        );
        let mut counts = [0usize; 7];
        for state in &self.states {
            counts[state.state as usize] += 1;
        }
        assert_eq!(self.index.state_counts, counts, "state counts are stale");
    }
}

fn replace_key<K: Ord + Copy>(set: &mut BTreeSet<K>, slot: &mut Option<K>, key: Option<K>) {
    if *slot == key {
        return;
    }
    if let Some(old) = slot.take() {
        set.remove(&old);
    }
    if let Some(new) = key {
        set.insert(new);
    }
    *slot = key;
}
