//! Which live entities have a volume near a region. A write to a component that
//! shapes a volume marks its slot, and the next query re-reads the marked slots
//! first, so an answer is what a walk would give at that moment. The volume
//! itself is the caller's to derive.
//! See: context/lib/entity_model.md §7

use std::cell::RefCell;

use glam::{DVec2, Vec3};

use super::{ComponentKind, EntityId, EntityRegistry};

/// Cell size of the finest level, metres; each level up doubles it.
const FINEST_CELL: f64 = 4.0;
/// Levels of cells. A volume wider than the coarsest cell goes to [`OVERSIZE`].
const LEVELS: usize = 12;
/// The one cell of volumes too wide for any level, which every query reads.
const OVERSIZE: usize = LEVELS;
const MIN_BUCKETS: usize = 64;
const NONE: u32 = u32::MAX;

/// Whether a write to `kind` can move, grow, add or remove an entity's volume.
const fn shapes_volume(kind: ComponentKind) -> bool {
    matches!(
        kind,
        ComponentKind::Transform | ComponentKind::Health | ComponentKind::Mesh
    )
}

/// A ground-plane cell. Every level is a grid of its own, and a volume sits in
/// the one cell its centre falls in, at the finest level whose cells hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    level: usize,
    x: i32,
    z: i32,
}

impl Cell {
    fn of(min: Vec3, max: Vec3) -> Self {
        let (min, max) = (ground(min), ground(max));
        let width = (max - min).max_element();
        let Some(level) = (0..LEVELS).find(|level| width <= cell_size(*level)) else {
            return Self {
                level: OVERSIZE,
                x: 0,
                z: 0,
            };
        };
        let centre = (min + max) * 0.5;
        Self {
            level,
            x: coordinate(centre.x, level),
            z: coordinate(centre.y, level),
        }
    }

    /// Spreads neighbouring cells across `buckets`, a power of two.
    fn bucket(self, buckets: usize) -> usize {
        let mixed = (self.x as u32 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (self.z as u32 as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ (self.level as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
        (mixed ^ (mixed >> 32)) as usize & (buckets - 1)
    }
}

/// `f64`, so a centre and a half width are exact and no edge rounds away.
fn ground(point: Vec3) -> DVec2 {
    DVec2::new(f64::from(point.x), f64::from(point.z))
}

fn cell_size(level: usize) -> f64 {
    FINEST_CELL * f64::from(1u32 << level)
}

fn coordinate(value: f64, level: usize) -> i32 {
    // The cast saturates, on a stored volume and on a query alike.
    (value / cell_size(level)).floor() as i32
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    id: EntityId,
    min: Vec3,
    max: Vec3,
    cell: Cell,
    /// Neighbours in the bucket's list, by slot.
    next: u32,
    previous: u32,
}

impl Entry {
    fn overlaps(&self, min: Vec3, max: Vec3) -> bool {
        self.min.cmple(max).all() && self.max.cmpge(min).all()
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct VolumeIndex {
    /// Slots written since the last query, each once.
    changed: Vec<u16>,
    is_changed: Vec<bool>,
    /// By slot; `None` where the entity has no volume.
    entries: Vec<Option<Entry>>,
    /// First slot of each bucket's list.
    buckets: Vec<u32>,
    /// Volumes held, in all and by level.
    held: usize,
    held_by_level: [usize; LEVELS + 1],
    /// The caller's stamp on whatever else its volumes derive from.
    basis: Option<u64>,
}

impl VolumeIndex {
    /// Room for one more slot, so that marking and holding it never allocates.
    pub(super) fn add_slot(&mut self) {
        self.is_changed.push(false);
        self.entries.push(None);
        self.changed
            .reserve(self.is_changed.len() - self.changed.len());
    }

    pub(super) fn mark(&mut self, slot: usize) {
        if !std::mem::replace(&mut self.is_changed[slot], true) {
            self.changed.push(slot as u16);
        }
    }

    pub(super) fn mark_written(&mut self, kind: ComponentKind, slot: usize) {
        if shapes_volume(kind) {
            self.mark(slot);
        }
    }

    fn is_current(&self, basis: u64) -> bool {
        self.changed.is_empty() && self.basis == Some(basis)
    }

    fn settle(
        &mut self,
        registry: &EntityRegistry,
        basis: u64,
        volume_of: impl Fn(EntityId) -> Option<(Vec3, Vec3)>,
    ) {
        if self.basis != Some(basis) {
            self.basis = Some(basis);
            for slot in 0..self.entries.len() {
                self.mark(slot);
            }
        }
        while let Some(slot) = self.changed.pop() {
            let slot = usize::from(slot);
            self.is_changed[slot] = false;
            let volume = registry
                .live_id(slot)
                .and_then(|id| volume_of(id).map(|(min, max)| (id, min, max)))
                .filter(|(_, min, max)| min.is_finite() && max.is_finite());
            match volume {
                Some((id, min, max)) => self.hold(slot, id, min, max),
                None => self.release(slot),
            }
        }
    }

    fn hold(&mut self, slot: usize, id: EntityId, min: Vec3, max: Vec3) {
        let cell = Cell::of(min, max);
        if let Some(entry) = self.entries[slot].as_mut()
            && entry.cell == cell
        {
            (entry.id, entry.min, entry.max) = (id, min, max);
            return;
        }
        self.release(slot);
        self.entries[slot] = Some(Entry {
            id,
            min,
            max,
            cell,
            next: NONE,
            previous: NONE,
        });
        self.held += 1;
        self.held_by_level[cell.level] += 1;
        if self.held > self.buckets.len() {
            self.grow();
        } else {
            self.link(slot);
        }
    }

    fn release(&mut self, slot: usize) {
        let Some(entry) = self.entries[slot].take() else {
            return;
        };
        self.held -= 1;
        self.held_by_level[entry.cell.level] -= 1;
        match entry.previous {
            NONE => {
                let bucket = entry.cell.bucket(self.buckets.len());
                self.buckets[bucket] = entry.next;
            }
            previous => self.linked(previous).next = entry.next,
        }
        if entry.next != NONE {
            self.linked(entry.next).previous = entry.previous;
        }
    }

    fn grow(&mut self) {
        let buckets = (self.held * 2).next_power_of_two().max(MIN_BUCKETS);
        self.buckets.clear();
        self.buckets.resize(buckets, NONE);
        for slot in 0..self.entries.len() {
            if self.entries[slot].is_some() {
                self.link(slot);
            }
        }
    }

    /// Put a held slot at the head of its bucket's list.
    fn link(&mut self, slot: usize) {
        let bucket = self.linked(slot as u32).cell.bucket(self.buckets.len());
        let first = std::mem::replace(&mut self.buckets[bucket], slot as u32);
        let entry = self.linked(slot as u32);
        (entry.previous, entry.next) = (NONE, first);
        if first != NONE {
            self.linked(first).previous = slot as u32;
        }
    }

    fn linked(&mut self, slot: u32) -> &mut Entry {
        self.entries[slot as usize]
            .as_mut()
            .expect("a linked slot holds a volume")
    }

    fn visit(&self, min: Vec3, max: Vec3, visit: &mut impl FnMut(EntityId)) {
        for level in (0..=OVERSIZE).filter(|level| self.held_by_level[*level] > 0) {
            if level == OVERSIZE {
                let cell = Cell { level, x: 0, z: 0 };
                self.visit_cell(cell, min, max, visit);
                continue;
            }
            // A volume reaches at most half a cell past the cell of its centre.
            let half = DVec2::splat(cell_size(level) * 0.5);
            let (low, high) = (ground(min) - half, ground(max) + half);
            let xs = coordinate(low.x, level)..=coordinate(high.x, level);
            let zs = coordinate(low.y, level)..=coordinate(high.y, level);
            let across = |range: &std::ops::RangeInclusive<i32>| {
                (i64::from(*range.end()) - i64::from(*range.start()) + 1).max(0) as u64
            };
            // A region of more cells than there are buckets reads every list once.
            if across(&xs).saturating_mul(across(&zs)) > self.buckets.len() as u64 {
                self.entries
                    .iter()
                    .flatten()
                    .filter(|entry| entry.cell.level == level && entry.overlaps(min, max))
                    .for_each(|entry| visit(entry.id));
                continue;
            }
            for x in xs {
                for z in zs.clone() {
                    self.visit_cell(Cell { level, x, z }, min, max, visit);
                }
            }
        }
    }

    fn visit_cell(&self, cell: Cell, min: Vec3, max: Vec3, visit: &mut impl FnMut(EntityId)) {
        let mut slot = self.buckets[cell.bucket(self.buckets.len())];
        while let Some(entry) = self.entries.get(slot as usize).and_then(Option::as_ref) {
            #[cfg(test)]
            tests::record_read();
            // Cells share buckets, so a list holds other cells' volumes too.
            if entry.cell == cell && entry.overlaps(min, max) {
                visit(entry.id);
            }
            slot = entry.next;
        }
    }
}

impl EntityRegistry {
    /// Visit every live entity whose volume overlaps the box, in no set order.
    ///
    /// `volume_of` derives an entity's volume from its `Transform`, `Health` and
    /// `Mesh` components and from whatever `basis` stamps: a new `basis` re-reads
    /// every entity. One registry holds one kind of volume, so every caller
    /// passes the same `volume_of`.
    pub fn for_each_volume_overlapping(
        &self,
        basis: u64,
        volume_of: impl Fn(EntityId) -> Option<(Vec3, Vec3)>,
        min: Vec3,
        max: Vec3,
        mut visit: impl FnMut(EntityId),
    ) {
        if !min.is_finite() || !max.is_finite() {
            return;
        }
        // Checked under a shared borrow, so a visitor may query again.
        if !self.volume_index.borrow().is_current(basis) {
            self.volume_index
                .borrow_mut()
                .settle(self, basis, volume_of);
        }
        self.volume_index.borrow().visit(min, max, &mut visit);
    }

    fn live_id(&self, slot: usize) -> Option<EntityId> {
        self.slots
            .get(slot)
            .filter(|state| state.live && !state.retired)
            .map(|state| EntityId::new(slot as u16, state.generation))
    }
}

pub(super) type SharedVolumeIndex = RefCell<VolumeIndex>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Transform;

    thread_local! {
        static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(super) fn record_read() {
        READ.set(READ.get() + 1);
    }

    #[test]
    fn a_query_reads_as_few_volumes_in_a_large_crowd_as_in_a_small_one() {
        for crowd in [500, 8_000] {
            let mut registry = EntityRegistry::new();
            for index in 0..crowd {
                let place = Vec3::new((index % 25) as f32, 0.0, (index / 25) as f32) * 10.0;
                registry.spawn(cube(place, 1.0));
            }
            let reach = Vec3::splat(11.0);
            found(&registry, -reach, reach);
            READ.set(0);
            assert_eq!(found(&registry, -reach, reach).len(), 4);
            // The region covers 64 cells, and a bucket holds under one volume
            // on average, whoever shares it.
            assert!(READ.get() < 80, "{} read of {crowd}", READ.get());
        }
    }

    /// A cube as wide as its entity's scale; none at scale zero.
    fn volume(registry: &EntityRegistry, id: EntityId) -> Option<(Vec3, Vec3)> {
        let transform = registry.get_component::<Transform>(id).ok()?;
        let half = transform.scale * 0.5;
        (half.x > 0.0).then_some((transform.position - half, transform.position + half))
    }

    fn found(registry: &EntityRegistry, min: Vec3, max: Vec3) -> Vec<EntityId> {
        let mut found = Vec::new();
        registry.for_each_volume_overlapping(
            1,
            |id| volume(registry, id),
            min,
            max,
            |id| found.push(id),
        );
        found.sort_by_key(|id| id.slot_index());
        found
    }

    fn cube(position: Vec3, width: f32) -> Transform {
        Transform {
            position,
            scale: Vec3::splat(width),
            ..Transform::default()
        }
    }

    #[test]
    fn a_query_sees_every_write_made_before_it() {
        let mut registry = EntityRegistry::new();
        let near = registry.spawn(cube(Vec3::ZERO, 1.0));
        let far = registry.spawn(cube(Vec3::X * 40.0, 1.0));
        let (min, max) = (Vec3::splat(-2.0), Vec3::splat(2.0));
        assert_eq!(found(&registry, min, max), [near]);

        registry.set_component(far, cube(Vec3::X, 1.0)).unwrap();
        assert_eq!(found(&registry, min, max), [near, far]);
        registry
            .set_presentation_transform(near, cube(Vec3::Z * 9.0, 1.0))
            .unwrap();
        assert_eq!(found(&registry, min, max), [far]);
        registry
            .correct_transform(near, cube(Vec3::Z, 1.0), true)
            .unwrap();
        assert_eq!(found(&registry, min, max), [near, far]);
        registry.for_each_with_kind_mut(ComponentKind::Transform, |id, value| {
            if id == far
                && let crate::registry::ComponentValue::Transform(transform) = value
            {
                transform.position.x = 30.0;
            }
        });
        assert_eq!(found(&registry, min, max), [near]);

        registry.despawn(near).unwrap();
        assert!(found(&registry, min, max).is_empty());
        let reused = registry.spawn(cube(Vec3::ZERO, 1.0));
        assert_ne!(reused, near);
        assert_eq!(found(&registry, min, max), [reused]);
        registry.clear_for_level_unload();
        assert!(found(&registry, min, max).is_empty());
    }

    // A slowed video poses a copy of the world between two ticks of the real one.
    #[test]
    fn a_copy_answers_for_its_own_bodies() {
        let mut registry = EntityRegistry::new();
        let body = registry.spawn(cube(Vec3::ZERO, 1.0));
        let (min, max) = (Vec3::splat(-2.0), Vec3::splat(2.0));
        assert_eq!(found(&registry, min, max), [body]);

        let mut copy = registry.clone();
        copy.set_component(body, cube(Vec3::X * 40.0, 1.0)).unwrap();
        assert!(found(&copy, min, max).is_empty());
        assert_eq!(found(&registry, min, max), [body]);
    }

    #[test]
    fn volumes_of_every_width_are_found_by_their_edge() {
        let mut registry = EntityRegistry::new();
        let widths = [0.5, 4.0, 4.1, 60.0, 9_000.0, 100_000.0];
        let bodies = widths
            .map(|width| registry.spawn(cube(Vec3::new(-7.0 - width * 0.5, 0.0, 3.0), width)));
        let edge = Vec3::new(-7.0, 0.0, 3.0);
        assert_eq!(found(&registry, edge, edge), bodies);
        assert!(found(&registry, edge + Vec3::X * 0.01, edge + Vec3::X).is_empty());
        let everywhere = Vec3::splat(1.0e9);
        assert_eq!(found(&registry, -everywhere, everywhere), bodies);
    }

    #[test]
    fn a_new_basis_reads_every_volume_again() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(cube(Vec3::ZERO, 1.0));
        let count = |basis, width: f32| {
            let mut count = 0;
            let half = Vec3::splat(width * 0.5);
            registry.for_each_volume_overlapping(
                basis,
                |_| Some((-half, half)),
                Vec3::splat(3.0),
                Vec3::splat(4.0),
                |found| {
                    assert_eq!(found, id);
                    count += 1;
                },
            );
            count
        };
        assert_eq!(count(1, 1.0), 0);
        assert_eq!(count(1, 8.0), 0, "nothing wrote, and the basis stands");
        assert_eq!(count(2, 8.0), 1);
    }
}
