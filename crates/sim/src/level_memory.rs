//! What a run remembers of a level: read off the level as it is saved or left,
//! and put back into it as it loads.
//! See: context/lib/items.md §6

use glam::{Quat, Vec3};
use postretro_entities::components::item_spawn::{ItemSpawnComponent, ItemTake, PointPrice};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    ComponentKind, ComponentValue, DataRegistry, DescriptorProvenance, EntityId, EntityRegistry,
    EntityTypeDescriptor, SlotTable, Taker, Transform,
};
use postretro_foundation::{
    DroppedKeep, DroppedRule, DroppedVisibility, GiveDescriptor, ItemSpawns, Seat,
};

use crate::item_spawner::hands_to_each;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting::builtins::descriptor_materializes_ai_enemy;
use crate::scripting::builtins::wieldable_inventory::spawn_given_weapon;
use crate::scripting::save_files::{
    DroppedWeaponRecord, EmptiedPointRecord, MapRecord, TakerRecord,
};
use crate::sim::touch::TouchSystem;

/// Metres a place may be off its record and still be the same one.
const SAME_PLACE: f32 = 1.0e-3;

/// The level `catalog_id` as a save remembers it now.
pub fn read_level(
    catalog_id: String,
    registry: &EntityRegistry,
    touch: &TouchSystem,
    data: &DataRegistry,
    slots: &SlotTable,
) -> MapRecord {
    let points = registry
        .iter_with_kind(ComponentKind::ItemSpawn)
        .filter_map(|(id, value)| match value {
            ComponentValue::ItemSpawn(point) => emptied_point(registry, id, point, data, slots),
            _ => None,
        });
    let enemies = touch
        .placed_enemies()
        .in_hand(registry)
        .map(|(item, position)| EmptiedPointRecord {
            item: item.to_owned(),
            position: position.to_array(),
            ..EmptiedPointRecord::default()
        });
    MapRecord {
        catalog_id,
        emptied_points: points.chain(enemies).collect(),
        dropped_weapons: dropped_weapons(registry, touch, |_| true).collect(),
    }
}

/// Add to `map` what players have dropped in its level while the level is held
/// still, when nothing else of it can have changed.
pub fn add_players_drops(map: &mut MapRecord, registry: &EntityRegistry, touch: &TouchSystem) {
    let theirs = dropped_weapons(registry, touch, |item| !registry.is_held(item));
    map.dropped_weapons.extend(theirs);
}

fn dropped_weapons(
    registry: &EntityRegistry,
    touch: &TouchSystem,
    counts: impl Fn(EntityId) -> bool,
) -> impl Iterator<Item = DroppedWeaponRecord> {
    touch
        .dropped_weapons()
        .filter(move |weapon| counts(weapon.item))
        .filter_map(move |weapon| {
            dropped_weapon(registry, weapon.item, weapon.dropper, weapon.rule)
        })
}

fn emptied_point(
    registry: &EntityRegistry,
    id: EntityId,
    point: &ItemSpawnComponent,
    data: &DataRegistry,
    slots: &SlotTable,
) -> Option<EmptiedPointRecord> {
    // One whose item only waits for room to return empties nothing.
    let takes = || point.takes.iter().filter(|take| !take.released);
    if takes().next().is_none() {
        return None;
    }
    let descriptor = find_descriptor(&data.entities, &point.item_name)?;
    let keep_taken = point.keys.over(data.item_spawns).keep_taken;
    let priced = matches!(point.price, PointPrice::Asks { .. });
    if !keep_taken && !priced && !gives_what_a_save_holds(descriptor, slots) {
        return None;
    }
    let mut takers = Vec::new();
    if hands_to_each(point, Some(descriptor), data.item_spawns) {
        takers.extend(takes().filter_map(|take| remembered(take.taker)));
        // Nobody the next level could tell from the rest.
        if takers.is_empty() {
            return None;
        }
    }
    let position = registry.get_component::<Transform>(id).ok()?.position;
    Some(EmptiedPointRecord {
        item: point.item_name.clone(),
        position: position.to_array(),
        takers,
        keep_taken,
    })
}

/// Whether `item` is, or lists, something a save holds. What it lists counts,
/// not what its taker had room for.
fn gives_what_a_save_holds(item: &EntityTypeDescriptor, slots: &SlotTable) -> bool {
    let gives = item
        .touchable
        .as_ref()
        .map_or(&[][..], |touchable| touchable.gives.as_slice());
    item.weapon.is_some()
        || gives.iter().any(|give| match give {
            GiveDescriptor::Health { .. }
            | GiveDescriptor::Resource { .. }
            | GiveDescriptor::Layer { .. }
            | GiveDescriptor::Weapon { .. } => true,
            GiveDescriptor::Slot { slot, .. } => {
                slots.get(slot).is_some_and(|slot| slot.schema.persist)
            }
        })
}

fn dropped_weapon(
    registry: &EntityRegistry,
    item: EntityId,
    dropper: Taker,
    rule: DroppedRule,
) -> Option<DroppedWeaponRecord> {
    let lies_there = registry.has_component_kind(item, ComponentKind::Touchable) == Ok(true)
        && registry.is_marked_for_end_of_frame_removal(item) == Ok(false);
    if !lies_there || rule.keep == DroppedKeep::Never {
        return None;
    }
    let dropper = match rule.visible_to {
        DroppedVisibility::Everyone => None,
        // Without a seat either, nobody could ever see it again.
        DroppedVisibility::Dropper => Some(remembered(dropper)?),
    };
    let weapon = registry.get_component::<WeaponComponent>(item).ok()?;
    let transform = registry.get_component::<Transform>(item).ok()?;
    let provenance = registry.get_component::<DescriptorProvenance>(item).ok()?;
    Some(DroppedWeaponRecord {
        item: provenance.canonical_name.clone(),
        position: transform.position.to_array(),
        facing: transform.rotation.to_array(),
        magazine: weapon.magazine,
        mode: weapon
            .attack_mode(weapon.applied_mode)
            .map(|(_, mode)| mode.name.to_string()),
        dropper,
    })
}

/// What the run remembers `taker` by. A pawn ends with its level.
fn remembered(taker: Taker) -> Option<TakerRecord> {
    match taker {
        Taker::Character(id) => Some(TakerRecord::Character(id)),
        Taker::Seat(seat) => Some(TakerRecord::Seat(seat)),
        Taker::Pawn(_) => None,
    }
}

fn taker(record: TakerRecord) -> Taker {
    match record {
        TakerRecord::Character(id) => Taker::Character(id),
        TakerRecord::Seat(seat) => Taker::Seat(seat),
    }
}

/// Forget of `map` what a fresh start of it does not keep.
pub fn forget_for_fresh_start(map: &mut MapRecord, data: &DataRegistry) {
    map.emptied_points.retain(|point| point.keep_taken);
    map.dropped_weapons
        .retain(|weapon| rule_of(&weapon.item, data).keep == DroppedKeep::Run);
}

/// The rule a dropped `item` falls under now.
fn rule_of(item: &str, data: &DataRegistry) -> DroppedRule {
    let over = find_descriptor(&data.entities, item)
        .and_then(|descriptor| descriptor.touchable.as_ref()?.dropped.as_ref());
    data.dropped_wieldables.rule.with(over)
}

/// What a record leaves of the item on its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gone {
    ForNobody,
    /// It stands there for everyone else.
    ForItsTakers,
    ForEveryone,
}

/// The emptied places of a loading level, each for the one place of the map that
/// is where its record says.
#[derive(Debug, Default)]
pub struct EmptiedPlaces {
    unclaimed: Vec<EmptiedPointRecord>,
    /// The selected character, who an unnamed taker counts as.
    owner: Option<[u8; 16]>,
    /// The mod's `itemSpawns`.
    game: ItemSpawns,
}

impl EmptiedPlaces {
    /// What `map` remembers, its enemies' places apart from its item points'.
    pub fn of(map: &MapRecord, owner: Option<[u8; 16]>, data: &DataRegistry) -> EmptiedByKind {
        let (enemies, points) = map.emptied_points.iter().cloned().partition(|point| {
            find_descriptor(&data.entities, &point.item)
                .is_some_and(descriptor_materializes_ai_enemy)
        });
        let places = |unclaimed| Self {
            unclaimed,
            owner,
            game: data.item_spawns,
        };
        EmptiedByKind {
            enemies: places(enemies),
            points: places(points),
        }
    }

    /// Whether the run remembers the `item` the map puts at `position` as gone.
    /// Each record answers once.
    pub fn claims(&mut self, item: &str, position: Vec3) -> bool {
        self.claim(item, position).is_some()
    }

    fn claim(&mut self, item: &str, position: Vec3) -> Option<EmptiedPointRecord> {
        let found = self.unclaimed.iter().position(|point| {
            let off = (Vec3::from_array(point.position) - position).abs();
            point.item == item && off.max_element() <= SAME_PLACE
        })?;
        Some(self.unclaimed.swap_remove(found))
    }

    /// Give `point`, whose item is `descriptor`, the takes the run remembers of
    /// it. Their `respawn_ms` wait starts over.
    pub(crate) fn take_from(
        &mut self,
        point: &mut ItemSpawnComponent,
        descriptor: &EntityTypeDescriptor,
        position: Vec3,
    ) -> Gone {
        let Some(record) = self.claim(&point.item_name, position) else {
            return Gone::ForNobody;
        };
        let take = |taker| ItemTake {
            taker,
            waited_ticks: 0,
            released: false,
        };
        if hands_to_each(point, Some(descriptor), self.game) {
            // A point that handed out one item until the map or the mod changed
            // keeps nobody in particular from theirs.
            point.takes = record.takers.iter().map(|&by| take(taker(by))).collect();
            Gone::ForItsTakers
        } else {
            point.takes = vec![take(owner_taker(self.owner))];
            Gone::ForEveryone
        }
    }

    /// Say how many records the map has no place for any more.
    pub fn report_unplaced(&self) {
        if !self.unclaimed.is_empty() {
            log::info!(
                "[Loader] the run remembers {} taken item(s) this map no longer places; forgetting them",
                self.unclaimed.len()
            );
        }
    }
}

#[derive(Debug, Default)]
pub struct EmptiedByKind {
    pub enemies: EmptiedPlaces,
    pub points: EmptiedPlaces,
}

fn owner_taker(owner: Option<[u8; 16]>) -> Taker {
    owner.map_or(Taker::Seat(Seat(0)), Taker::Character)
}

/// Put `weapons` back on the floor, the one dropped longest ago first. One whose
/// weapon the mod no longer has is forgotten, and so are the oldest over the
/// mod's `max`. `placed` meets each as it stands there.
pub fn put_back_weapons(
    registry: &mut EntityRegistry,
    touch: &mut TouchSystem,
    data: &DataRegistry,
    weapons: &[DroppedWeaponRecord],
    owner: Option<[u8; 16]>,
    mut placed: impl FnMut(&EntityRegistry, EntityId),
) {
    let usable: Vec<(&DroppedWeaponRecord, &EntityTypeDescriptor)> = weapons
        .iter()
        .filter_map(|weapon| {
            let descriptor = droppable(weapon, data);
            if descriptor.is_none() {
                log::info!(
                    "[Loader] the run remembers a dropped `{}`, which is no weapon a player can take; forgetting it",
                    weapon.item
                );
            }
            Some((weapon, descriptor?))
        })
        .filter(|(weapon, _)| rule_of(&weapon.item, data).keep != DroppedKeep::Never)
        .collect();
    let over = usable
        .len()
        .saturating_sub(usize::from(data.dropped_wieldables.max));
    for (weapon, descriptor) in usable.into_iter().skip(over) {
        let position = Vec3::from_array(weapon.position);
        let Some(item) = spawn_given_weapon(registry, &data.entities, &weapon.item, position)
        else {
            continue;
        };
        if let Ok(transform) = registry.get_component::<Transform>(item).copied() {
            let rotation = Quat::from_array(weapon.facing);
            let rotation = Some(rotation)
                .filter(|rotation| rotation.is_finite() && rotation.length_squared() > 0.5)
                .map_or(transform.rotation, Quat::normalize);
            let _ = registry.set_presentation_transform(
                item,
                Transform {
                    rotation,
                    ..transform
                },
            );
        }
        if let Ok(mut component) = registry.get_component::<WeaponComponent>(item).cloned() {
            component.magazine = weapon.magazine;
            component.restore_carried_mode(weapon.mode.as_deref(), &weapon.item);
            let _ = registry.set_component(item, component);
        }
        let dropper = weapon.dropper.map_or(owner_taker(owner), taker);
        let rule = data.dropped_wieldables.rule;
        touch.restore_dropped(registry, item, descriptor, dropper, rule);
        placed(registry, item);
    }
}

/// The weapon of `record`, where a player could drop one like it.
fn droppable<'d>(
    record: &DroppedWeaponRecord,
    data: &'d DataRegistry,
) -> Option<&'d EntityTypeDescriptor> {
    let descriptor = find_descriptor(&data.entities, &record.item)?;
    let droppable = descriptor.weapon.is_some()
        && descriptor.touchable.is_some()
        && !descriptor_materializes_ai_enemy(descriptor)
        && Vec3::from_array(record.position).is_finite();
    droppable.then_some(descriptor)
}
