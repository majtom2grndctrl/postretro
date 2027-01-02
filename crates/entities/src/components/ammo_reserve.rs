// Carrier-owned resource counts (`defineResource({ max, refill })`), indexed by
// registration order and remapped by name on hot reload.
// See: context/lib/items.md §1 · context/lib/entity_model.md §2

use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{
    DEFAULT_RESOURCE_MAX, MAX_RESOURCE_LIMIT, ResourceDeclaration, ResourceVocabulary,
    clamp_resource_max,
};
use serde::{Deserialize, Serialize};

use crate::components::limits::resource_max_now;
use crate::registry::{ComponentKind, ComponentValue, EntityId, EntityRegistry};

/// Valid evaluated ranges for resource expression parameters.
pub const RESOURCE_MAX_EVAL_RANGE: (f32, f32) = (1.0, MAX_RESOURCE_LIMIT as f32);
pub const RESOURCE_REFILL_RATE_EVAL_RANGE: (f32, f32) = (0.000_001, 1.0e6);
pub const RESOURCE_REFILL_DELAY_EVAL_RANGE: (f32, f32) = (0.0, 600_000.0);

/// Pending spawn / carry / join-seed initialization awaiting per-player
/// limit evaluation: a limit may read per-player values, which need a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourcePendingInit {
    #[default]
    None,
    /// Fresh spawn: a refilling resource fills to `max`, while a non-refilling
    /// resource seeded from a weapon loadout clamps to `max` with a warning.
    FreshSpawn,
    /// Fresh NPC direct-ammo spawn: always fills to the evaluated `max`, even
    /// when `refill` is absent, since an NPC has no loadout or pickup to fill it.
    FillToMax,
    /// Join seed arriving after spawn: if a refilling resource was still at the
    /// pre-seed `max`, fill it to the newly evaluated `max`.
    IfFull,
    /// Carried count from a level change (`warn_on_clamp: false`) or a restored
    /// save / joiner's gear (`warn_on_clamp: true`).
    Restore { carried: u32, warn_on_clamp: bool },
}

/// One carrier's count and live refill state for a single resource.
/// `count` is private so every write routes through [`AmmoReserve`]'s named
/// engine chokepoints (enforced by `resource_count_write_gate_tests`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceEntry {
    name: String,
    count: u32,
    #[serde(default = "default_resource_max")]
    pub max: u32,
    #[serde(default)]
    pub has_refill: bool,
    #[serde(default)]
    pub refill_per_second: f32,
    #[serde(default)]
    pub refill_delay_ms: f32,
    #[serde(default)]
    idle_ms: f32,
    #[serde(default)]
    refill_fraction: f32,
    #[serde(skip)]
    has_ir_max: bool,
    #[serde(skip)]
    pending: ResourcePendingInit,
}

const fn default_resource_max() -> u32 {
    DEFAULT_RESOURCE_MAX
}

impl ResourceEntry {
    fn from_declaration(decl: &ResourceDeclaration) -> Self {
        let max = match &decl.max {
            NumberOrIr::Literal(v) => clamp_resource_max(*v),
            NumberOrIr::Ir(_) => DEFAULT_RESOURCE_MAX,
        };
        let (has_refill, refill_per_second, refill_delay_ms) = match &decl.refill {
            Some(refill) => (
                true,
                match &refill.per_second {
                    NumberOrIr::Literal(v) if v.is_finite() && *v > 0.0 => *v,
                    _ => 0.0,
                },
                match &refill.delay_ms {
                    NumberOrIr::Literal(v) if v.is_finite() && *v >= 0.0 => *v,
                    _ => 0.0,
                },
            ),
            None => (false, 0.0, 0.0),
        };
        // A carrier that has spent nothing has no wait to sit out, however long
        // its delay turns out to be.
        let idle_ms = match &decl.refill {
            Some(refill) if matches!(refill.delay_ms, NumberOrIr::Ir(_)) => {
                RESOURCE_REFILL_DELAY_EVAL_RANGE.1
            }
            _ => refill_delay_ms,
        };
        let count = if has_refill { max } else { 0 };
        Self {
            name: decl.name.clone(),
            count,
            max,
            has_refill,
            refill_per_second,
            refill_delay_ms,
            idle_ms,
            refill_fraction: 0.0,
            has_ir_max: matches!(decl.max, NumberOrIr::Ir(_)),
            pending: ResourcePendingInit::FreshSpawn,
        }
    }

    fn unconfigured(name: &str) -> Self {
        Self {
            name: name.to_string(),
            count: 0,
            max: u32::MAX,
            has_refill: false,
            refill_per_second: 0.0,
            refill_delay_ms: 0.0,
            idle_ms: 0.0,
            refill_fraction: 0.0,
            has_ir_max: false,
            pending: ResourcePendingInit::None,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn idle_ms(&self) -> f32 {
        self.idle_ms
    }

    pub fn pending(&self) -> ResourcePendingInit {
        self.pending
    }
}

/// Snapshot of a single carrier resource entry, so that a shot which never
/// starts costs nothing and an offer only looked at changes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceCheckpoint {
    index: usize,
    count: u32,
    max: u32,
    idle_ms: f32,
    refill_fraction: f32,
}

/// Carrier-owned resource counts, in `defineMod({ resources })` registration
/// order. Retains the `AmmoReserve` component name (`ComponentKind::AmmoReserve`)
/// so existing registry columns and wire carried-state seams stay zero-churn.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AmmoReserve {
    entries: Vec<ResourceEntry>,
}

impl PartialEq for AmmoReserve {
    fn eq(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self.entries.iter().all(|entry| {
                other
                    .entry(&entry.name)
                    .is_some_and(|o| o.count == entry.count)
            })
    }
}

impl Eq for AmmoReserve {}

impl AmmoReserve {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a fresh carrier table for every registered resource: refilling
    /// resources start full, others start at zero, each marked `FreshSpawn` so
    /// seat binding re-settles against per-player limits.
    pub fn from_vocabulary(vocabulary: &ResourceVocabulary) -> Self {
        Self {
            entries: vocabulary
                .resources
                .iter()
                .map(ResourceEntry::from_declaration)
                .collect(),
        }
    }

    /// Ensure every resource in `vocabulary` has an entry in registration
    /// order, keeping any counts already present by name.
    pub fn seed_from_vocabulary(&mut self, vocabulary: &ResourceVocabulary) {
        if self.entries.is_empty() {
            *self = Self::from_vocabulary(vocabulary);
            return;
        }
        self.remap_to_vocabulary(vocabulary);
    }

    /// Add the declared resource `name` where this carrier has no entry for it.
    /// It goes last, so that no [`ResourceCheckpoint`] taken before it moves.
    pub fn add_declared(&mut self, vocabulary: &ResourceVocabulary, name: &str) {
        if !self.has_entry(name)
            && let Some(decl) = vocabulary.get(name)
        {
            self.entries.push(ResourceEntry::from_declaration(decl));
        }
    }

    /// Forget `name` altogether, as if it had never been held.
    pub fn remove(&mut self, name: &str) {
        self.entries.retain(|entry| entry.name != name);
    }

    /// Ensure only the listed direct-ammo resource names exist on an NPC
    /// carrier, seeded full at their `max` in vocabulary order.
    pub fn seed_npc_direct_resources<'a>(
        &mut self,
        vocabulary: &ResourceVocabulary,
        wanted: impl IntoIterator<Item = &'a str>,
    ) {
        let wanted: Vec<&str> = wanted.into_iter().collect();
        let mut next = Vec::with_capacity(wanted.len());
        for decl in &vocabulary.resources {
            if !wanted.iter().any(|w| *w == decl.name) {
                continue;
            }
            if let Some(existing) = self.entries.iter().find(|e| e.name == decl.name) {
                let mut kept = existing.clone();
                if let NumberOrIr::Literal(v) = &decl.max {
                    kept.max = clamp_resource_max(*v);
                }
                kept.has_refill = decl.refill.is_some();
                if let Some(refill) = &decl.refill {
                    if let NumberOrIr::Literal(v) = &refill.per_second
                        && v.is_finite()
                        && *v > 0.0
                    {
                        kept.refill_per_second = *v;
                    }
                    if let NumberOrIr::Literal(v) = &refill.delay_ms
                        && v.is_finite()
                        && *v >= 0.0
                    {
                        kept.refill_delay_ms = *v;
                    }
                } else {
                    kept.refill_per_second = 0.0;
                    kept.refill_delay_ms = 0.0;
                }
                next.push(kept);
            } else {
                let mut fresh = ResourceEntry::from_declaration(decl);
                // NPC direct-ammo counts start full at spawn even without refill.
                fresh.count = fresh.max;
                fresh.pending = ResourcePendingInit::FillToMax;
                next.push(fresh);
            }
        }
        self.entries = next;
    }

    pub fn entries(&self) -> &[ResourceEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [ResourceEntry] {
        &mut self.entries
    }

    pub fn entry_mut(&mut self, name: &str) -> Option<&mut ResourceEntry> {
        self.entries.iter_mut().find(|entry| entry.name == name)
    }

    pub fn entry(&self, name: &str) -> Option<&ResourceEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    pub fn has_entry(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    pub fn available(&self, name: &str) -> u32 {
        self.entry(name).map_or(0, |entry| entry.count)
    }

    pub fn max_for(&self, name: &str) -> Option<u32> {
        self.entry(name).map(|entry| entry.max)
    }

    /// Visit every stored resource and its exact balance.
    pub fn balances(&self) -> impl Iterator<Item = (&str, u32)> {
        self.entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.count))
    }

    fn entry_mut_or_insert_unconfigured(&mut self, name: &str) -> &mut ResourceEntry {
        if let Some(index) = self.entries.iter().position(|e| e.name == name) {
            return &mut self.entries[index];
        }
        self.entries.push(ResourceEntry::unconfigured(name));
        self.entries.last_mut().expect("just pushed")
    }

    /// Grant up to `amount` capped at `max`. Never lowers a balance already
    /// above `max`, and never restarts `idle_ms` (`items.md` §1).
    pub fn credit_capped(&mut self, name: &str, amount: u32, max: u32) -> u32 {
        let entry = self.entry_mut_or_insert_unconfigured(name);
        if entry.max == u32::MAX {
            entry.max = max;
        }
        if amount == 0 || entry.count >= max {
            return 0;
        }
        let added = amount.min(max - entry.count);
        entry.count += added;
        added
    }

    /// Spend up to `n` units (a shot, a magazine reload, or a committed
    /// purchase). Restarts the refill delay iff at least 1 unit was spent:
    /// a shot that cost nothing must not hold the refill back.
    pub fn spend(&mut self, name: &str, n: u32) -> u32 {
        let Some(entry) = self.entry_mut(name) else {
            return 0;
        };
        let taken = entry.count.min(n);
        entry.count -= taken;
        if taken > 0 {
            entry.idle_ms = 0.0;
            entry.refill_fraction = 0.0;
        }
        taken
    }

    /// Remove up to `n` units via `takeResource`, clamping at zero without
    /// restarting the refill delay, which only the carrier's own spending does.
    pub fn take_without_spend(&mut self, name: &str, n: u32) -> u32 {
        let Some(entry) = self.entry_mut(name) else {
            return 0;
        };
        let taken = entry.count.min(n);
        entry.count -= taken;
        taken
    }

    /// Seed a starting loadout's `reserve` onto a fresh carrier. Refilling
    /// resources ignore `reserve` because a new player starts full of them;
    /// non-refilling resources add `amount` and keep `FreshSpawn` so
    /// [`Self::settle`] clamps against per-player `max` with a warning.
    pub fn seed_loadout_reserve(&mut self, name: &str, amount: u32) {
        let entry = self.entry_mut_or_insert_unconfigured(name);
        if entry.has_refill {
            return;
        }
        entry.count = entry.count.saturating_add(amount);
        entry.pending = ResourcePendingInit::FreshSpawn;
    }

    /// Restore carried counts against `vocabulary`. Unregistered names drop
    /// with a warning; registered names mark `Restore { carried, warn_on_clamp }`
    /// so seat binding checks them against the player's own `max`.
    pub fn restore_carried(
        &mut self,
        carried: &AmmoReserve,
        vocabulary: &ResourceVocabulary,
        warn_on_clamp: bool,
    ) {
        for (name, _) in carried.balances() {
            if !vocabulary.resources.is_empty() && vocabulary.get(name).is_none() {
                log::warn!(
                    "[State] dropped carried resource `{name}`: no such resource is registered"
                );
            }
        }
        if vocabulary.resources.is_empty() {
            // Unconfigured test registry without a committed vocabulary:
            // preserve carried entries verbatim.
            self.entries.clear();
            for (name, amount) in carried.balances() {
                self.set_exact(name, amount);
            }
            return;
        }
        *self = Self::from_vocabulary(vocabulary);
        for entry in &mut self.entries {
            if let Some(carried_entry) = carried.entry(&entry.name) {
                entry.count = carried_entry.count.min(entry.max);
                entry.pending = ResourcePendingInit::Restore {
                    carried: carried_entry.count,
                    warn_on_clamp,
                };
            } else {
                // Never held before: refilling starts full, others at 0.
                entry.pending = ResourcePendingInit::FreshSpawn;
            }
        }
    }

    /// Mark unmarked entries with `pending` before an on-demand evaluation.
    pub fn mark_unmarked(&mut self, pending: ResourcePendingInit) {
        for entry in &mut self.entries {
            if entry.pending == ResourcePendingInit::None {
                entry.pending = pending;
            }
        }
    }

    /// Resolve `IfFull` against the `max` in force before re-evaluating `max`.
    pub fn resolve_pending_before_eval(&mut self) {
        for entry in &mut self.entries {
            if entry.pending == ResourcePendingInit::IfFull {
                entry.pending = if entry.has_refill && entry.count >= entry.max {
                    ResourcePendingInit::FreshSpawn
                } else {
                    ResourcePendingInit::None
                };
            }
        }
    }

    /// Apply pending spawn/carry settlements after `max` has been evaluated
    /// for `entity`. Normal mid-level `max` reductions (`ResourcePendingInit::None`)
    /// never lower `entry.count`: a player keeps the extra until a level starts.
    pub fn settle(&mut self, entity: EntityId) {
        self.settle_ready(entity, false);
    }

    /// Settle entries whose `max` is already finalized; when `defer_ir_max` is
    /// true (an unseated player pawn awaiting `bind_pawn_seat`), expression-max
    /// entries keep their pending mark for seat binding.
    pub fn settle_ready(&mut self, entity: EntityId, defer_ir_max: bool) {
        for entry in &mut self.entries {
            if defer_ir_max && entry.has_ir_max {
                continue;
            }
            match entry.pending {
                ResourcePendingInit::None | ResourcePendingInit::IfFull => {}
                ResourcePendingInit::FillToMax => {
                    entry.count = entry.max;
                }
                ResourcePendingInit::FreshSpawn => {
                    if entry.has_refill {
                        entry.count = entry.max;
                    } else if entry.count > entry.max {
                        log::warn!(
                            "[State] entity {entity}: clamped starting resource `{}` from {} to its maximum {}",
                            entry.name,
                            entry.count,
                            entry.max
                        );
                        entry.count = entry.max;
                    }
                }
                ResourcePendingInit::Restore {
                    carried,
                    warn_on_clamp,
                } => {
                    if carried > entry.max {
                        if warn_on_clamp {
                            log::warn!(
                                "[State] entity {entity}: clamped carried resource `{}` from {carried} to its maximum {}",
                                entry.name,
                                entry.max
                            );
                        }
                        entry.count = entry.max;
                    } else {
                        entry.count = carried;
                    }
                }
            }
            entry.pending = ResourcePendingInit::None;
        }
    }

    /// Advance self-refilling counts by `dt_ms` milliseconds. Never lowers a
    /// count already at or above `max`, which may have dropped below it in play.
    pub fn advance_refill(&mut self, dt_ms: f32) {
        let dt_ms = dt_ms.max(0.0);
        if dt_ms == 0.0 {
            return;
        }
        for entry in &mut self.entries {
            entry.idle_ms += dt_ms;
            if !entry.has_refill || entry.refill_per_second <= 0.0 {
                continue;
            }
            if entry.idle_ms + 1.0e-4 < entry.refill_delay_ms {
                continue;
            }
            if entry.count >= entry.max {
                entry.refill_fraction = 0.0;
                continue;
            }
            let total = entry.refill_fraction + entry.refill_per_second * (dt_ms / 1000.0);
            if total + 1.0e-5 >= 1.0 {
                let whole = (total + 1.0e-5).floor() as u32;
                let added = whole.min(entry.max - entry.count);
                entry.count += added;
                if entry.count >= entry.max {
                    entry.refill_fraction = 0.0;
                } else {
                    entry.refill_fraction = (total - whole as f32).max(0.0);
                }
            } else {
                entry.refill_fraction = total;
            }
        }
    }

    /// Go on with the refill waits `left` was in, by name. The seat's gear hands
    /// over counts alone, and a new carrier's waits are over.
    pub fn go_on_refilling(&mut self, left: &Self) {
        for entry in &mut self.entries {
            if let Some(left) = left.entry(&entry.name) {
                entry.idle_ms = left.idle_ms;
                entry.refill_fraction = left.refill_fraction;
            }
        }
    }

    /// Rebuild in the new `defineMod({ resources })` order on hot reload,
    /// preserving each existing count and refill timer by name.
    /// A lowered `max` preserves live excess; a newly added refilling resource
    /// starts full; a removed resource drops.
    pub fn remap_to_vocabulary(&mut self, vocabulary: &ResourceVocabulary) {
        self.remap(vocabulary, true);
    }

    /// [`Self::remap_to_vocabulary`] for a carrier that holds only what its
    /// weapons spend: it gains no resource. An entry at zero would leave the
    /// weapon that comes to spend it empty, where it has to start full.
    pub fn remap_held_to_vocabulary(&mut self, vocabulary: &ResourceVocabulary) {
        self.remap(vocabulary, false);
    }

    fn remap(&mut self, vocabulary: &ResourceVocabulary, adds_new: bool) {
        let old = std::mem::take(&mut self.entries);
        self.entries = Vec::with_capacity(vocabulary.resources.len());
        for decl in &vocabulary.resources {
            let fresh = ResourceEntry::from_declaration(decl);
            if let Some(prev) = old.iter().find(|e| e.name == decl.name) {
                let max = match &decl.max {
                    NumberOrIr::Literal(_) => fresh.max,
                    NumberOrIr::Ir(_) => prev.max,
                };
                let (refill_per_second, refill_delay_ms) = match &decl.refill {
                    Some(refill) => (
                        match &refill.per_second {
                            NumberOrIr::Literal(_) => fresh.refill_per_second,
                            NumberOrIr::Ir(_) => prev.refill_per_second,
                        },
                        match &refill.delay_ms {
                            NumberOrIr::Literal(_) => fresh.refill_delay_ms,
                            NumberOrIr::Ir(_) => prev.refill_delay_ms,
                        },
                    ),
                    None => (0.0, 0.0),
                };
                self.entries.push(ResourceEntry {
                    name: decl.name.clone(),
                    // A `max` lowered in play takes nothing away.
                    count: prev.count,
                    max,
                    has_refill: fresh.has_refill,
                    refill_per_second,
                    refill_delay_ms,
                    idle_ms: prev.idle_ms,
                    refill_fraction: if fresh.has_refill {
                        prev.refill_fraction
                    } else {
                        0.0
                    },
                    has_ir_max: fresh.has_ir_max,
                    pending: prev.pending,
                });
            } else if adds_new {
                self.entries.push(fresh);
            }
        }
    }

    pub fn capture_checkpoint(&self, name: &str) -> Option<ResourceCheckpoint> {
        let (index, entry) = self
            .entries
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.name == name)?;
        Some(ResourceCheckpoint {
            index,
            count: entry.count,
            max: entry.max,
            idle_ms: entry.idle_ms,
            refill_fraction: entry.refill_fraction,
        })
    }

    pub fn restore_checkpoint(&mut self, checkpoint: ResourceCheckpoint) {
        if let Some(entry) = self.entries.get_mut(checkpoint.index) {
            entry.count = checkpoint.count;
            entry.max = checkpoint.max;
            entry.idle_ms = checkpoint.idle_ms;
            entry.refill_fraction = checkpoint.refill_fraction;
        }
    }

    /// Credit a reserve balance saturatingly (test fixtures and raw carry builders).
    pub fn credit(&mut self, name: &str, amount: u32) {
        let entry = self.entry_mut_or_insert_unconfigured(name);
        entry.count = entry.count.saturating_add(amount);
    }

    /// Replace one entry's exact balance (raw carried-loadout container construction
    /// and test fixtures).
    pub fn set_exact(&mut self, name: &str, amount: u32) {
        let entry = self.entry_mut_or_insert_unconfigured(name);
        entry.count = amount;
        entry.pending = ResourcePendingInit::None;
    }
}

/// The host's evaluator of expression resource parameters (`max`, `refill`),
/// installed on the registry by the simulation.
pub trait ResourceParameterSource {
    fn evaluate(&self, registry: &EntityRegistry, entity: EntityId, reserve: &mut AmmoReserve);

    fn evaluate_at_tick_start(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        reserve: &mut AmmoReserve,
    ) {
        self.evaluate(registry, entity, reserve);
    }

    /// `entity`'s limit of `resource` as its expression reads now. `in_force`
    /// stands for a literal and for a fault.
    fn max_now(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        resource: &str,
        in_force: u32,
    ) -> u32;
}

/// `id`'s reserve, to change in place: a count that moves while a player stands
/// on an item must not copy the whole table.
pub fn reserve_mut(registry: &mut EntityRegistry, id: EntityId) -> Option<&mut AmmoReserve> {
    match registry.get_component_value_mut(id, ComponentKind::AmmoReserve) {
        Ok(ComponentValue::AmmoReserve(reserve)) => Some(reserve),
        _ => None,
    }
}

/// `carrier`'s limit of `resource` in force: the declared literal where it has
/// none of its own yet.
pub fn resource_max_in_force(registry: &EntityRegistry, carrier: EntityId, resource: &str) -> u32 {
    registry
        .get_component::<AmmoReserve>(carrier)
        .ok()
        .and_then(|reserve| reserve.max_for(resource))
        .filter(|max| *max != u32::MAX)
        .unwrap_or_else(|| registry.resources().resolved_literal_max(resource))
}

/// Evaluate `id`'s resource parameters now and settle any pending spawn/carry
/// initialization.
pub fn settle_resources_now(
    registry: &mut EntityRegistry,
    id: EntityId,
    prepare: impl FnOnce(&mut AmmoReserve),
) {
    let Ok(reserve) = registry.get_component::<AmmoReserve>(id) else {
        return;
    };
    let mut reserve = reserve.clone();
    prepare(&mut reserve);
    reserve.resolve_pending_before_eval();
    if let Some(source) = registry.resource_parameters().cloned() {
        source.evaluate(registry, id, &mut reserve);
    }
    // Wait until a player pawn actually has a seat bound before clearing
    // pending per-player expression-max initialization (`EntityScope` keeps
    // `max` unchanged while unseated). Literal-max entries settle immediately.
    let is_unseated_player = matches!(
        registry.has_component_kind(id, ComponentKind::PlayerMovement),
        Ok(true)
    ) && registry.seat_for_pawn(id).is_none();
    reserve.settle_ready(id, is_unseated_player);
    let _ = registry.set_component(id, reserve);
}

/// A seat just bound `pawn`: its per-owner store values are now readable.
pub fn settle_resources_on_seat_bind(registry: &mut EntityRegistry, pawn: EntityId) {
    settle_resources_now(registry, pawn, |reserve| {
        reserve.mark_unmarked(ResourcePendingInit::IfFull);
    });
}

/// Bound `(resource, reads_max)` reads for an IR scope (`byPlayer(on.player)` /
/// `byPlayer(impact.source)`), snapshotted per fire with zero per-fire allocations.
#[derive(Debug, Default)]
pub struct ResourceReads {
    reads: std::cell::RefCell<Vec<(String, bool)>>,
    values: std::cell::RefCell<Vec<Option<f32>>>,
}

impl ResourceReads {
    pub fn bind(&self, resource: &str, max: bool) -> usize {
        let mut reads = self.reads.borrow_mut();
        if let Some(index) = reads
            .iter()
            .position(|(bound, is_max)| bound == resource && *is_max == max)
        {
            return index;
        }
        reads.push((resource.to_string(), max));
        self.values.borrow_mut().push(None);
        reads.len() - 1
    }

    pub fn seed(&self, registry: &EntityRegistry, entity: Option<EntityId>) {
        let reserve = entity.and_then(|entity| registry.get_component::<AmmoReserve>(entity).ok());
        let reads = self.reads.borrow();
        let mut values = self.values.borrow_mut();
        for (slot, (resource, is_max)) in values.iter_mut().zip(reads.iter()) {
            *slot = reserve.and_then(|r| r.entry(resource)).map(|entry| {
                if *is_max {
                    entry.max as f32
                } else {
                    entry.count as f32
                }
            });
        }
    }

    /// [`Self::seed`] with each limit as its expression reads now.
    pub fn seed_now(&self, registry: &EntityRegistry, entity: Option<EntityId>) {
        self.seed(registry, entity);
        let Some(entity) = entity else {
            return;
        };
        let reads = self.reads.borrow();
        let mut values = self.values.borrow_mut();
        for (value, (resource, is_max)) in values.iter_mut().zip(reads.iter()) {
            if *is_max && let Some(max) = resource_max_now(registry, entity, resource) {
                *value = Some(max as f32);
            }
        }
    }

    pub fn get(&self, index: usize) -> Option<f32> {
        self.values.borrow().get(index).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_defaults_to_zero_and_credit_is_type_local() {
        let mut reserve = AmmoReserve::new();
        assert_eq!(reserve.available("shells"), 0);
        reserve.credit("shells", 24);
        reserve.credit("cells", 60);
        assert_eq!(reserve.available("shells"), 24);
        assert_eq!(reserve.available("cells"), 60);
    }

    #[test]
    fn take_atomically_returns_the_amount_removed() {
        let mut reserve = AmmoReserve::new();
        reserve.credit("shells", 8);
        assert_eq!(reserve.take_without_spend("shells", 3), 3);
        assert_eq!(reserve.available("shells"), 5);
        assert_eq!(reserve.take_without_spend("shells", 9), 5);
        assert_eq!(reserve.available("shells"), 0);
        assert_eq!(reserve.take_without_spend("rockets", 1), 0);
    }

    #[test]
    fn repeated_credit_saturates_without_wrapping() {
        let mut reserve = AmmoReserve::new();
        reserve.credit("cells", u32::MAX);
        reserve.credit("cells", 1);
        assert_eq!(reserve.available("cells"), u32::MAX);
    }

    #[test]
    fn set_exact_replaces_one_balance_without_touching_others() {
        let mut reserve = AmmoReserve::new();
        reserve.credit("shells", 24);
        reserve.credit("cells", 60);

        reserve.set_exact("shells", 7);

        assert_eq!(reserve.available("shells"), 7);
        assert_eq!(reserve.available("cells"), 60);
    }

    #[test]
    fn balances_exposes_positive_and_zero_entries_read_only() {
        let mut reserve = AmmoReserve::new();
        reserve.set_exact("shells", 7);
        reserve.set_exact("rockets", 0);

        let mut balances = reserve.balances().collect::<Vec<_>>();
        balances.sort_unstable();

        assert_eq!(balances, vec![("rockets", 0), ("shells", 7)]);
    }

    #[test]
    fn component_value_round_trip_preserves_private_balances() {
        use crate::registry::Component;

        let mut reserve = AmmoReserve::new();
        reserve.credit("cells", 60);

        let value = reserve.clone().into_value();
        assert_eq!(value.kind(), ComponentKind::AmmoReserve);
        assert_eq!(
            AmmoReserve::from_value(&value).cloned().as_ref(),
            Some(&reserve)
        );
    }

    #[test]
    fn a_carrier_with_no_limit_of_its_own_reads_the_declared_literal() {
        use crate::registry::Transform;

        let vocabulary = ResourceVocabulary::from_manifest(Some(&serde_json::json!([
            { "kind": "resource", "name": "shells", "max": 50 }
        ])))
        .unwrap();
        let mut registry = EntityRegistry::new();
        registry.set_resource_vocabulary(vocabulary.clone().into());
        let carrier = registry.spawn(Transform::default());
        assert_eq!(resource_max_in_force(&registry, carrier, "shells"), 50);

        // Counted before any limit reached it, as a raw carry is built.
        let mut reserve = AmmoReserve::new();
        reserve.credit("shells", 3);
        registry.set_component(carrier, reserve).unwrap();
        assert_eq!(resource_max_in_force(&registry, carrier, "shells"), 50);

        let mut reserve = AmmoReserve::from_vocabulary(&vocabulary);
        reserve.entry_mut("shells").unwrap().max = 80;
        registry.set_component(carrier, reserve).unwrap();
        assert_eq!(resource_max_in_force(&registry, carrier, "shells"), 80);
    }

    #[test]
    fn refill_holds_during_delay_accumulates_whole_units_and_preserves_excess() {
        let vocab = ResourceVocabulary::from_manifest(Some(&serde_json::json!([
            { "kind": "resource", "name": "plasma", "max": 100, "refill": { "perSecond": 25, "delayMs": 600 } },
            { "kind": "resource", "name": "trickle", "max": 10, "refill": { "perSecond": 1, "delayMs": 0 } }
        ]))).unwrap();
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        assert_eq!(reserve.available("plasma"), 100);
        assert_eq!(reserve.spend("plasma", 100), 100);
        assert_eq!(reserve.spend("trickle", 10), 10);
        let dt_ms = 1000.0 / 60.0;

        // 35 ticks = 583.3 ms (< 600 ms): plasma still at 0.
        for _ in 0..35 {
            reserve.advance_refill(dt_ms);
        }
        assert_eq!(reserve.available("plasma"), 0);

        // Next 61 ticks reach 1600 ms (600 ms delay + 1000 ms refill): plasma = 25.
        for _ in 0..61 {
            reserve.advance_refill(dt_ms);
        }
        assert_eq!(reserve.available("plasma"), 25);

        // `take_without_spend` does NOT reset `idle_ms`.
        let idle_before = reserve.entry("plasma").unwrap().idle_ms();
        assert_eq!(reserve.take_without_spend("plasma", 5), 5);
        assert_eq!(reserve.entry("plasma").unwrap().idle_ms(), idle_before);

        // `trickle` at 1/s after 60 ticks (1.0 s) is >= 1, after 120 ticks is 2.
        let mut trickle = AmmoReserve::from_vocabulary(&vocab);
        trickle.spend("trickle", 10);
        for _ in 0..60 {
            trickle.advance_refill(dt_ms);
        }
        assert_eq!(trickle.available("trickle"), 1);

        // Lowering max below count preserves excess and adds nothing.
        trickle.entries_mut()[1].max = 1;
        trickle.credit("trickle", 4);
        assert_eq!(trickle.available("trickle"), 5);
        for _ in 0..120 {
            trickle.advance_refill(dt_ms);
        }
        assert_eq!(trickle.available("trickle"), 5);
    }
}
