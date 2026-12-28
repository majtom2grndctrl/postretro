// Live status instances: a dense, registry-owned table of the entities that
// carry at least one, keyed by status, applier and stamped faction, plus the
// off-tick applications latched to the next fixed tick. Bookkeeping only; the
// sim's status stage deals the damage.
// See: context/lib/entity_model.md §Components (Status effects)

use postretro_foundation::status::{MAX_STATUS_INSTANCES, StatusDeclaration, StatusStacking};

use super::allegiance::AllegianceStamp;
use crate::registry::EntityId;

/// Who applied an instance: the applying impact's damager, or with none the
/// applying source id. Separate appliers keep separate instances, and so do
/// one applier's applications stamped with different factions
/// (`StatusInstance::keyed_by`): two departed damagers of different factions
/// share a source id but not an instance, so each tick reads its own row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatusApplier {
    Entity(EntityId),
    /// An interned source id ([`StatusTable::source_id`]).
    Source(u16),
}

/// One live instance on one entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusInstance {
    /// Index into the committed vocabulary's `statuses`.
    pub status: u16,
    pub applier: StatusApplier,
    /// Interned source id of the applying hit: the contributor its ticks
    /// credit.
    pub source: u16,
    /// The applying hit's stamp, so each tick reads its pair's row after the
    /// applier left. Its faction is part of the instance key; a refresh keeps
    /// the creating application's attacker.
    pub stamp: Option<AllegianceStamp>,
    pub stacks: u8,
    /// Creation order, unique per table.
    pub serial: u64,
    /// Host tick of the next damage tick.
    pub next_due: u64,
    /// Host tick whose stage ends the instance; `None` lasts until cleared.
    pub expires: Option<u64>,
    /// Host tick of the latest application, for per-tick dedupe.
    pub last_applied: u64,
}

impl StatusInstance {
    /// Whether an application of `status` by `applier` stamped `stamp` lands
    /// on this instance: the instance key is status, applier and the stamp's
    /// faction. A live damager's faction does not change, so for an entity
    /// applier the faction never splits its instances; a source applier's
    /// does, so a refresh never carries one faction's row onto another's hit.
    fn keyed_by(
        &self,
        status: u16,
        applier: StatusApplier,
        stamp: Option<AllegianceStamp>,
    ) -> bool {
        self.status == status
            && self.applier == applier
            && self.stamp.map(|stamp| stamp.faction) == stamp.map(|stamp| stamp.faction)
    }

    /// Expiry rank for replacement: until-cleared outranks every timed one.
    fn time_left_rank(&self) -> u64 {
        self.expires.unwrap_or(u64::MAX)
    }
}

/// The instances one entity carries, in creation order.
#[derive(Debug, Clone)]
pub struct StatusSet {
    pub entity: EntityId,
    /// The entity's registry slot, so removal fixes the slot index in O(1).
    slot: usize,
    len: usize,
    instances: [Option<StatusInstance>; MAX_STATUS_INSTANCES],
}

impl StatusSet {
    fn new(entity: EntityId, slot: usize) -> Self {
        Self {
            entity,
            slot,
            len: 0,
            instances: [None; MAX_STATUS_INSTANCES],
        }
    }

    pub fn instances(&self) -> impl Iterator<Item = &StatusInstance> {
        self.instances[..self.len].iter().flatten()
    }

    fn instances_mut(&mut self) -> impl Iterator<Item = &mut StatusInstance> {
        self.instances[..self.len].iter_mut().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// One bit per status kind with a live instance.
    pub fn presence_bits(&self) -> u64 {
        self.instances()
            .filter(|instance| instance.status < 64)
            .fold(0, |bits, instance| bits | (1 << instance.status))
    }

    fn find_mut(
        &mut self,
        status: u16,
        applier: StatusApplier,
        stamp: Option<AllegianceStamp>,
    ) -> Option<&mut StatusInstance> {
        self.instances_mut()
            .find(|instance| instance.keyed_by(status, applier, stamp))
    }

    /// Insert in creation (serial) order: a new instance goes last, a revived
    /// one back to its place. A full set first drops the instance with the
    /// least time left; among equals the oldest goes.
    fn insert(&mut self, instance: StatusInstance) {
        if self.len == MAX_STATUS_INSTANCES {
            let victim = (0..self.len)
                .min_by_key(|&index| {
                    let held = self.instances[index].expect("dense prefix");
                    (held.time_left_rank(), held.serial)
                })
                .expect("a full set has instances");
            self.remove_at(victim);
        }
        let at = self.instances[..self.len]
            .iter()
            .flatten()
            .position(|held| held.serial > instance.serial)
            .unwrap_or(self.len);
        self.instances.copy_within(at..self.len, at + 1);
        self.instances[at] = Some(instance);
        self.len += 1;
    }

    fn remove_at(&mut self, index: usize) {
        self.instances.copy_within(index + 1..self.len, index);
        self.len -= 1;
        self.instances[self.len] = None;
    }

    fn retain(&mut self, mut keep: impl FnMut(&StatusInstance) -> bool) {
        let mut index = 0;
        while index < self.len {
            let instance = self.instances[index].expect("dense prefix");
            if keep(&instance) {
                index += 1;
            } else {
                self.remove_at(index);
            }
        }
    }
}

/// A connected client's replicated status presence for one entity: bit `i`
/// set while any instance of the host's `i`-th declared status is live. The
/// client maps bits to its own statuses through the host's name table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct StatusPresenceComponent {
    pub bits: u64,
}

/// An application made outside a fixed tick, applied at the next tick start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingStatusApplication {
    pub target: EntityId,
    pub status: u16,
    pub applier: StatusApplier,
    pub source: u16,
    pub stamp: Option<AllegianceStamp>,
}

/// What an application did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusApplyOutcome {
    Created,
    /// Refreshed or stacked a live instance, or revived one the stage ended
    /// by expiry earlier on this same tick.
    Refreshed,
    /// Made outside a fixed tick: held for the next tick start, where it is
    /// judged against the target as it then stands and may still be dropped.
    Latched,
    /// This applier already applied this kind to this target this tick.
    Deduplicated,
}

/// Every live instance in the level, the latched off-tick applications and
/// the interned source ids instances credit.
#[derive(Debug, Clone, Default)]
pub struct StatusTable {
    sets: Vec<StatusSet>,
    /// Registry slot index → index into `sets`, `u32::MAX` when absent.
    by_slot: Vec<u32>,
    sources: Vec<String>,
    pending: Vec<PendingStatusApplication>,
    next_serial: u64,
    /// Whether an application counts on the current host tick (inside the
    /// fixed tick and its post-tick remote-hit flush) or latches to the next.
    immediate: bool,
    /// Due-tick scratch the status stage reuses each tick.
    due: Vec<(EntityId, u64)>,
    /// By fluid declaration index: the status that fluid applies and its
    /// interned `fluid.<name>` source. Host-only; empty on a client.
    fluid_statuses: Vec<Option<FluidStatus>>,
    /// Fluid-application scratch the status stage reuses each tick.
    fluid_scratch: Vec<(EntityId, u16, u16)>,
    /// The instances the stage of host tick `expired_tick` ended by expiry.
    /// An immediate application later on that same tick (the post-tick
    /// remote-hit flush, a policy after the stage) revives its instance, as
    /// an in-tick hit before the stage would have refreshed it. Scratch the
    /// stage refills each tick.
    expired: Vec<(EntityId, StatusInstance)>,
    expired_tick: u64,
    /// On a connected client, the host's status names that name the bits of
    /// each replicated [`StatusPresenceComponent`]; empty before the host's
    /// table installs and on the host.
    presence_names: Vec<String>,
}

/// The status one fluid applies, by name so a hot reload that reorders
/// statuses never retargets it, and the `fluid.<name>` source it applies as.
#[derive(Debug, Clone, PartialEq)]
pub struct FluidStatus {
    pub status: String,
    pub source: u16,
}

const ABSENT: u32 = u32::MAX;

/// The expiry tick an application on `tick` sets.
fn expires_at(declaration: &StatusDeclaration, tick: u64) -> Option<u64> {
    declaration
        .duration_ticks
        .map(|duration| tick + u64::from(duration))
}

/// Refresh or stack `instance` on `tick`: time left resets, a `"stack"`
/// kind gains a stack up to `maxStacks`, and the tick phase never moves.
fn refresh(instance: &mut StatusInstance, declaration: &StatusDeclaration, tick: u64) {
    instance.last_applied = tick;
    instance.expires = expires_at(declaration, tick);
    if declaration.stacking == StatusStacking::Stack {
        instance.stacks = (instance.stacks + 1).min(declaration.max_stacks.max(1));
    }
}

impl StatusTable {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    pub fn sets(&self) -> &[StatusSet] {
        &self.sets
    }

    pub fn pending(&self) -> &[PendingStatusApplication] {
        &self.pending
    }

    pub fn applications_immediate(&self) -> bool {
        self.immediate
    }

    pub fn set_applications_immediate(&mut self, immediate: bool) {
        self.immediate = immediate;
    }

    /// Intern `source_id`, returning its stable index. Interning allocates
    /// only the first time a source id is seen.
    pub fn intern_source(&mut self, source_id: &str) -> u16 {
        if let Some(index) = self.sources.iter().position(|known| known == source_id) {
            return index as u16;
        }
        if self.sources.len() >= usize::from(u16::MAX) {
            log::warn!("[Status] source-id table is full; crediting `{source_id}` as the last");
            return u16::MAX - 1;
        }
        self.sources.push(source_id.to_string());
        (self.sources.len() - 1) as u16
    }

    pub fn source_id(&self, source: u16) -> &str {
        self.sources
            .get(usize::from(source))
            .map_or("", String::as_str)
    }

    pub(crate) fn set_at(&self, slot: usize) -> Option<&StatusSet> {
        let index = *self.by_slot.get(slot)?;
        (index != ABSENT).then(|| &self.sets[index as usize])
    }

    fn set_index(&self, slot: usize, entity: EntityId) -> Option<usize> {
        let index = *self.by_slot.get(slot)?;
        (index != ABSENT && self.sets[index as usize].entity == entity).then_some(index as usize)
    }

    /// Apply `status` to `entity` on host tick `tick`. The caller has checked
    /// the target is live with health above zero.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        slot: usize,
        entity: EntityId,
        status: u16,
        declaration: &StatusDeclaration,
        applier: StatusApplier,
        source: u16,
        stamp: Option<AllegianceStamp>,
        tick: u64,
    ) -> StatusApplyOutcome {
        if let Some(index) = self.set_index(slot, entity)
            && let Some(instance) = self.sets[index].find_mut(status, applier, stamp)
        {
            if instance.last_applied == tick {
                return StatusApplyOutcome::Deduplicated;
            }
            refresh(instance, declaration, tick);
            return StatusApplyOutcome::Refreshed;
        }
        let (instance, outcome) = match self.take_expired(entity, status, applier, stamp, tick) {
            Some(mut instance) => {
                // Same serial and phase: the instance continues.
                refresh(&mut instance, declaration, tick);
                (instance, StatusApplyOutcome::Refreshed)
            }
            None => {
                let serial = self.next_serial;
                self.next_serial += 1;
                let instance = StatusInstance {
                    status,
                    applier,
                    source,
                    stamp,
                    stacks: 1,
                    serial,
                    next_due: tick + u64::from(declaration.tick_ticks.max(1)),
                    expires: expires_at(declaration, tick),
                    last_applied: tick,
                };
                (instance, StatusApplyOutcome::Created)
            }
        };
        let index = match self.set_index(slot, entity) {
            Some(index) => index,
            None => {
                if self.by_slot.len() <= slot {
                    self.by_slot.resize(slot + 1, ABSENT);
                }
                self.sets.push(StatusSet::new(entity, slot));
                let index = self.sets.len() - 1;
                self.by_slot[slot] = index as u32;
                index
            }
        };
        self.sets[index].insert(instance);
        outcome
    }

    /// Take the instance of `status` by `applier` stamped `stamp` on `entity`
    /// that this tick's stage ended by expiry, if `tick` is that stage's tick.
    fn take_expired(
        &mut self,
        entity: EntityId,
        status: u16,
        applier: StatusApplier,
        stamp: Option<AllegianceStamp>,
        tick: u64,
    ) -> Option<StatusInstance> {
        if tick != self.expired_tick {
            return None;
        }
        let at = self.expired.iter().position(|(held, instance)| {
            *held == entity && instance.keyed_by(status, applier, stamp)
        })?;
        Some(self.expired.swap_remove(at).1)
    }

    /// Latch an application made outside a fixed tick.
    pub(crate) fn latch(&mut self, application: PendingStatusApplication) {
        self.pending.push(application);
    }

    /// Take the latched applications, leaving the buffer's capacity behind
    /// for [`Self::restore_pending_buffer`].
    pub(crate) fn take_pending(&mut self) -> Vec<PendingStatusApplication> {
        std::mem::take(&mut self.pending)
    }

    pub(crate) fn restore_pending_buffer(&mut self, mut buffer: Vec<PendingStatusApplication>) {
        buffer.clear();
        if self.pending.is_empty() {
            self.pending = buffer;
        }
    }

    /// Remove every instance of `status` on `entity`, and its latched
    /// applications.
    pub(crate) fn clear_kind(&mut self, slot: usize, entity: EntityId, status: u16) {
        self.pending
            .retain(|pending| !(pending.target == entity && pending.status == status));
        self.expired
            .retain(|(held, instance)| !(*held == entity && instance.status == status));
        if let Some(index) = self.set_index(slot, entity) {
            self.sets[index].retain(|instance| instance.status != status);
            self.drop_if_empty(index);
        }
    }

    /// Remove every instance on `entity` and its latched applications.
    pub(crate) fn clear_entity(&mut self, slot: usize, entity: EntityId) {
        self.pending.retain(|pending| pending.target != entity);
        self.expired.retain(|(held, _)| *held != entity);
        if let Some(index) = self.set_index(slot, entity) {
            self.remove_set(index);
        }
    }

    /// A level unload: forget every live instance, every latched application
    /// and the instances this tick's stage ended. Kept: the interned source
    /// ids (stable indices the installed fluid statuses hold), the fluid
    /// statuses themselves, a connected client's presence name table, the
    /// serial counter and the reused scratch buffers' capacity.
    pub(crate) fn clear(&mut self) {
        for set in &self.sets {
            self.by_slot[set.slot] = ABSENT;
        }
        self.sets.clear();
        self.pending.clear();
        self.expired.clear();
    }

    fn drop_if_empty(&mut self, index: usize) {
        if self.sets[index].is_empty() {
            self.remove_set(index);
        }
    }

    fn remove_set(&mut self, index: usize) {
        let removed = self.sets.swap_remove(index);
        self.by_slot[removed.slot] = ABSENT;
        if let Some(moved) = self.sets.get(index) {
            self.by_slot[moved.slot] = index as u32;
        }
    }

    /// Whether `entity` carries a live instance of `status`.
    pub(crate) fn has(&self, slot: usize, entity: EntityId, status: u16) -> bool {
        self.set_index(slot, entity).is_some_and(|index| {
            self.sets[index]
                .instances()
                .any(|instance| instance.status == status)
        })
    }

    pub(crate) fn instance(
        &self,
        slot: usize,
        entity: EntityId,
        serial: u64,
    ) -> Option<StatusInstance> {
        let index = self.set_index(slot, entity)?;
        self.sets[index]
            .instances()
            .find(|instance| instance.serial == serial)
            .copied()
    }

    pub(crate) fn instance_mut(
        &mut self,
        slot: usize,
        entity: EntityId,
        serial: u64,
    ) -> Option<&mut StatusInstance> {
        let index = self.set_index(slot, entity)?;
        self.sets[index]
            .instances_mut()
            .find(|instance| instance.serial == serial)
    }

    /// Fill the reusable due scratch with every instance due on `tick`, in
    /// table order and, within an entity, creation order. Stacks clamp to a
    /// lowered `maxStacks` here, the first tick after a hot reload.
    pub(crate) fn collect_due(
        &mut self,
        tick: u64,
        statuses: &[StatusDeclaration],
    ) -> Vec<(EntityId, u64)> {
        let mut due = std::mem::take(&mut self.due);
        due.clear();
        for set in &mut self.sets {
            let entity = set.entity;
            for instance in set.instances_mut() {
                if let Some(declaration) = statuses.get(usize::from(instance.status)) {
                    instance.stacks = instance.stacks.min(declaration.max_stacks.max(1));
                }
                if instance.next_due <= tick {
                    due.push((entity, instance.serial));
                }
            }
        }
        due
    }

    /// Hand the due scratch back for the next tick.
    pub(crate) fn restore_due(&mut self, due: Vec<(EntityId, u64)>) {
        self.due = due;
    }

    /// End every instance whose time ran out by `tick`, after its due tick
    /// landed, keeping the ended ones until the next stage so an application
    /// later on this tick revives its instance. Allocation-free once the
    /// ended-instance scratch has grown.
    pub(crate) fn expire(&mut self, tick: u64) {
        self.expired.clear();
        self.expired_tick = tick;
        let mut index = 0;
        while index < self.sets.len() {
            let set = &mut self.sets[index];
            let mut at = 0;
            while at < set.len {
                let instance = set.instances[at].expect("dense prefix");
                if instance.expires.is_some_and(|end| end <= tick) {
                    self.expired.push((set.entity, instance));
                    set.remove_at(at);
                } else {
                    at += 1;
                }
            }
            if self.sets[index].is_empty() {
                self.remove_set(index);
            } else {
                index += 1;
            }
        }
    }

    /// Keep instances and latched applications across a vocabulary commit by
    /// status name; a removed kind's go.
    pub(crate) fn remap(&mut self, map: impl Fn(u16) -> Option<u16>) {
        // A commit never lands between a tick's stage and its post-tick
        // flush; drop the ended instances rather than remap them.
        self.expired.clear();
        self.pending
            .retain_mut(|pending| match map(pending.status) {
                Some(status) => {
                    pending.status = status;
                    true
                }
                None => false,
            });
        let mut index = 0;
        while index < self.sets.len() {
            let set = &mut self.sets[index];
            set.retain(|instance| map(instance.status).is_some());
            for instance in set.instances_mut() {
                instance.status = map(instance.status).expect("retained above");
            }
            if self.sets[index].is_empty() {
                self.remove_set(index);
            } else {
                index += 1;
            }
        }
    }
}

impl crate::registry::EntityRegistry {
    /// The live status table.
    pub fn statuses(&self) -> &StatusTable {
        &self.statuses
    }

    /// Mark whether applications count on the current host tick (inside the
    /// fixed tick and its post-tick remote-hit flush) or latch to the next.
    pub fn set_status_applications_immediate(&mut self, immediate: bool) {
        self.statuses.set_applications_immediate(immediate);
    }

    /// Intern a source id for an applier or a credited contributor.
    pub fn intern_status_source(&mut self, source_id: &str) -> u16 {
        self.statuses.intern_source(source_id)
    }

    /// Apply registered status `status` to `target`, stamped with the
    /// applying hit's allegiance (`None` for a script or fluid application,
    /// whose ticks read no row). Inside a fixed tick it
    /// counts on this tick; outside one it latches to the next tick start
    /// ([`StatusApplyOutcome::Latched`]). Returns `None` when refused: a stale
    /// target, one without health, an unregistered kind, or, counting on
    /// this tick, a target at health ≤ 0. A latched application's health is
    /// judged when it applies, after the script damage pending at that tick
    /// start evaluates, so a policy that recovers the target first keeps it.
    pub fn apply_status(
        &mut self,
        target: EntityId,
        status: u16,
        applier: StatusApplier,
        source: u16,
        stamp: Option<AllegianceStamp>,
    ) -> Option<StatusApplyOutcome> {
        if !self.statuses.applications_immediate() {
            if !self.status_target_latches(target, status) {
                return None;
            }
            self.statuses.latch(PendingStatusApplication {
                target,
                status,
                applier,
                source,
                stamp,
            });
            return Some(StatusApplyOutcome::Latched);
        }
        if !self.status_target_accepts(target, status) {
            return None;
        }
        let tick = self.host_tick();
        let vocabulary = std::sync::Arc::clone(self.defense_vocabulary());
        let declaration = vocabulary.statuses.get(usize::from(status))?;
        Some(self.statuses.apply(
            target.slot_index(),
            target,
            status,
            declaration,
            applier,
            source,
            stamp,
            tick,
        ))
    }

    /// Apply every latched application on the tick just started, in landing
    /// order. Runs after the script damage pending at this tick start has
    /// evaluated, so one whose target is gone, at health ≤ 0 after those
    /// policies, or whose kind was removed is dropped here, and one whose
    /// target a policy recovered applies. Allocation-free once the latch
    /// buffer has grown.
    pub fn apply_latched_statuses(&mut self) {
        if self.statuses.pending().is_empty() {
            return;
        }
        let pending = self.statuses.take_pending();
        let tick = self.host_tick();
        let vocabulary = std::sync::Arc::clone(self.defense_vocabulary());
        for application in &pending {
            if !self.status_target_accepts(application.target, application.status) {
                continue;
            }
            let Some(declaration) = vocabulary.statuses.get(usize::from(application.status)) else {
                continue;
            };
            self.statuses.apply(
                application.target.slot_index(),
                application.target,
                application.status,
                declaration,
                application.applier,
                application.source,
                application.stamp,
                tick,
            );
        }
        self.statuses.restore_pending_buffer(pending);
    }

    /// What an off-tick application needs at the call: a live target, not held,
    /// with health and a registered kind. Its health may change before the tick
    /// start that applies it.
    fn status_target_latches(&self, target: EntityId, status: u16) -> bool {
        self.exists(target)
            && !self.is_held(target)
            && usize::from(status) < self.defense_vocabulary().statuses.len()
            && self
                .get_component::<crate::components::health::HealthComponent>(target)
                .is_ok()
    }

    /// What an application counting on this tick needs: a live target, not held,
    /// with health above zero and a registered kind.
    fn status_target_accepts(&self, target: EntityId, status: u16) -> bool {
        self.exists(target)
            && !self.is_held(target)
            && usize::from(status) < self.defense_vocabulary().statuses.len()
            && self
                .get_component::<crate::components::health::HealthComponent>(target)
                .is_ok_and(|health| !crate::components::health::is_depleted(health))
    }

    /// Remove every instance of `status` on `target`, whoever applied it, and
    /// discard its latched applications.
    pub fn clear_status(&mut self, target: EntityId, status: u16) {
        if self.exists(target) {
            self.statuses
                .clear_kind(target.slot_index(), target, status);
        }
    }

    /// Remove every instance on `target`: the death latch, a respawn.
    pub fn clear_statuses(&mut self, target: EntityId) {
        if self.exists(target) {
            self.statuses.clear_entity(target.slot_index(), target);
        }
    }

    /// Whether `target` carries a live instance of `status`.
    pub fn has_status(&self, target: EntityId, status: u16) -> bool {
        self.exists(target) && self.statuses.has(target.slot_index(), target, status)
    }

    /// One bit per status kind live on `target`.
    pub fn status_presence_bits(&self, target: EntityId) -> u64 {
        if !self.exists(target) {
            return 0;
        }
        self.statuses
            .set_at(target.slot_index())
            .filter(|set| set.entity == target)
            .map_or(0, StatusSet::presence_bits)
    }

    /// The instance `serial` on `target`, if still live.
    pub fn status_instance(&self, target: EntityId, serial: u64) -> Option<StatusInstance> {
        self.statuses.instance(target.slot_index(), target, serial)
    }

    /// Move instance `serial`'s next damage tick on by `ticks`.
    pub fn advance_status_tick(&mut self, target: EntityId, serial: u64, ticks: u32) {
        if let Some(instance) = self
            .statuses
            .instance_mut(target.slot_index(), target, serial)
        {
            instance.next_due += u64::from(ticks.max(1));
        }
    }

    /// The instances due this tick, into a scratch the caller hands back
    /// with [`Self::restore_status_due`].
    pub fn collect_due_statuses(&mut self) -> Vec<(EntityId, u64)> {
        let tick = self.host_tick();
        let vocabulary = std::sync::Arc::clone(self.defense_vocabulary());
        self.statuses.collect_due(tick, &vocabulary.statuses)
    }

    pub fn restore_status_due(&mut self, due: Vec<(EntityId, u64)>) {
        self.statuses.restore_due(due);
    }

    /// End every instance whose time ran out on this tick. An application
    /// counting on this same tick after it revives the ended instance.
    pub fn expire_statuses(&mut self) {
        let tick = self.host_tick();
        self.statuses.expire(tick);
    }
}

impl crate::registry::EntityRegistry {
    /// Install the status each fluid applies, in fluid declaration order:
    /// `(fluid name, status name)`. The host and single player install their
    /// manifest's fluids; a client installs none.
    pub fn set_fluid_statuses<'a>(
        &mut self,
        fluids: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    ) {
        let mut table = Vec::new();
        for (fluid, status) in fluids {
            table.push(status.map(|status| FluidStatus {
                status: status.to_string(),
                source: self.statuses.intern_source(&format!(
                    "{}{fluid}",
                    postretro_foundation::status::FLUID_SOURCE_PREFIX
                )),
            }));
        }
        self.statuses.fluid_statuses = table;
    }

    /// Apply each fluid's status to every player pawn whose last resolve put
    /// its body in that fluid at any depth, as `fluid.<name>`. A pawn without
    /// a command this tick keeps its last resolve. Runs first in the status
    /// stage, so a refresh lands before that tick's due ticks and expiry.
    /// Allocation-free once its scratch has grown.
    pub fn apply_fluid_statuses(&mut self) {
        if self.statuses.fluid_statuses.iter().all(Option::is_none) {
            return;
        }
        let mut scratch = std::mem::take(&mut self.statuses.fluid_scratch);
        scratch.clear();
        {
            let vocabulary = self.defense_vocabulary();
            for (entity, value) in self.iter_with_kind(crate::registry::ComponentKind::Immersion) {
                let crate::registry::ComponentValue::Immersion(immersion) = value else {
                    continue;
                };
                let Some(fluid) = immersion.fluid.filter(|_| immersion.immersion > 0.0) else {
                    continue;
                };
                let Some(Some(applied)) = self.statuses.fluid_statuses.get(usize::from(fluid))
                else {
                    continue;
                };
                if let Some(status) = vocabulary
                    .status_index(&applied.status)
                    .and_then(|index| u16::try_from(index).ok())
                {
                    scratch.push((entity, status, applied.source));
                }
            }
        }
        for &(entity, status, source) in &scratch {
            self.apply_status(entity, status, StatusApplier::Source(source), source, None);
        }
        self.statuses.fluid_scratch = scratch;
    }
}

impl crate::registry::EntityRegistry {
    /// Install the host's status name table on a connected client: bit `i` of
    /// a replicated presence names entry `i`. Presence that arrived before a
    /// table shows nothing; after a host reload that reorders statuses, the
    /// last installed table maps it.
    pub fn set_presence_status_names(&mut self, names: &[String]) {
        if self.statuses.presence_names != names {
            self.statuses.presence_names = names.to_vec();
        }
    }

    /// Whether `entity` shows this machine's status `name`: a connected
    /// client reads its replicated presence through the host's name table,
    /// mapping by name so a status the client does not declare shows nothing;
    /// the host and single player read their live instances.
    pub fn shows_status(&self, entity: EntityId, name: &str) -> bool {
        if let Ok(presence) = self.get_component::<StatusPresenceComponent>(entity) {
            return self.defense_vocabulary().status_index(name).is_some()
                && self
                    .statuses
                    .presence_names
                    .iter()
                    .position(|host| host == name)
                    .is_some_and(|bit| bit < 64 && presence.bits & (1 << bit) != 0);
        }
        self.defense_vocabulary()
            .status_index(name)
            .and_then(|index| u16::try_from(index).ok())
            .is_some_and(|index| self.has_status(entity, index))
    }
}
