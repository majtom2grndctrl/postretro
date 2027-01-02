//! What the host's world holds, and what each machine draws of it.

use super::*;

impl Coop {
    /// How much of `resource` `who` carries, and may: the host's count.
    pub(super) fn carries(&self, who: usize, resource: &str) -> (u32, u32) {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let reserve = registry
            .get_component::<AmmoReserve>(self.pawn(who))
            .expect("a player has counts");
        let max = reserve.max_for(resource).expect("a declared resource");
        (reserve.available(resource), max)
    }

    /// Put `who`'s count of `resource` at `count`.
    pub(super) fn give(&self, who: usize, resource: &str, count: u32) {
        let pawn = self.pawn(who);
        let ctx = script_ctx(&self.party.relay.app);
        let mut registry = ctx.registry.borrow_mut();
        let mut reserve = registry.get_component::<AmmoReserve>(pawn).unwrap().clone();
        reserve.set_exact(resource, count);
        registry.set_component(pawn, reserve).unwrap();
    }

    /// Everyone's own screen has the counts and limits the host has for them.
    #[track_caller]
    pub(super) fn assert_counts_agree(&self, when: &str) {
        for who in 0..=self.friends.len() {
            for resource in ["cash", "shells", "slugs", "cells", "buzzed"] {
                let (count, max) = self.carries(who, resource);
                let slot = format!("player.resource.{resource}");
                let shown = (
                    self.number(who, &slot),
                    self.number(who, &format!("{slot}.max")),
                );
                assert_eq!(
                    shown,
                    (count as f32, max as f32),
                    "{when}: {resource} of player {who}"
                );
            }
        }
    }

    pub(super) fn set_health(&self, who: usize, health: f32) {
        let pawn = self.pawn(who);
        let ctx = script_ctx(&self.party.relay.app);
        set_health_absolute(&mut ctx.registry.borrow_mut(), pawn, health);
    }

    /// Write `value` to `who`'s own `name`, as a script on the host does.
    pub(super) fn set_own(&self, who: usize, name: &str, value: f32) {
        let ctx = script_ctx(&self.party.relay.app);
        let mut table = ctx.slot_table.borrow_mut();
        let record = table.get_mut(name).expect("a declared slot");
        record.set_per_seat_value(self.seat(who), SlotValue::Number(value));
    }

    /// `who` enters the life state `state`.
    pub(super) fn enter(&self, who: usize, state: &str) {
        let pawn = self.pawn(who);
        let ctx = script_ctx(&self.party.relay.app);
        set_life_state(&ctx, &mut ctx.registry.borrow_mut(), &[pawn], state);
    }

    pub(super) fn health(&self, who: usize) -> f32 {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let health = registry.get_component::<HealthComponent>(self.pawn(who));
        health.unwrap().current
    }

    /// The weapons `who` carries, by name, in slot order.
    pub(super) fn arms(&self, who: usize) -> Vec<String> {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(self.pawn(who)).unwrap();
        let held = inventory.wieldables.iter().flatten();
        held.map(|&weapon| registry.descriptor_name(weapon).unwrap().to_owned())
            .collect()
    }

    /// The weapon in `who`'s hand: its name, and what is in its magazine.
    pub(super) fn in_hand(&self, who: usize) -> (String, u32) {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let inventory = registry.get_component::<Inventory>(self.pawn(who)).unwrap();
        let weapon = inventory.active_wieldable().expect("a weapon in hand");
        let name = registry.descriptor_name(weapon).unwrap().to_owned();
        let magazine = registry.get_component::<WeaponComponent>(weapon);
        (name, magazine.unwrap().magazine)
    }

    /// The slot in `who`'s hand: their own engine's, then the host's.
    pub(super) fn slots_in_hand(&self, who: usize) -> [usize; 2] {
        let own = script_ctx(self.app_ref(who));
        let own = own.registry.borrow();
        let host = script_ctx(&self.party.relay.app);
        let host = host.registry.borrow();
        let pawn = own
            .local_player_movement_pawn()
            .expect("a pawn of their own");
        [(&own, pawn), (&host, self.pawn(who))].map(|(registry, pawn)| {
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .active_slot
        })
    }

    /// The items named `item` that `who`'s machine draws, and where.
    pub(super) fn drawn(&self, who: usize, item: &str) -> Vec<Vec3> {
        let ctx = script_ctx(self.app_ref(who));
        let registry = ctx.registry.borrow();
        let screen = registry.presentation();
        registry
            .iter_with_kind(ComponentKind::Transform)
            .map(|(id, _)| id)
            .filter(|&id| registry.descriptor_name(id) == Some(item))
            .filter(|&id| !registry.is_inventory_owned(id))
            .filter_map(|id| Some(screen.transform(id).ok()?.position))
            .collect()
    }

    /// Who sees an `item` within arm's reach of `spot`.
    pub(super) fn who_sees(&self, item: &str, spot: Spot) -> Vec<usize> {
        let at = self.on_floor(spot);
        (0..=self.friends.len())
            .filter(|&who| {
                let near = |seen: &Vec3| (*seen - at).with_y(0.0).length() < 0.6;
                self.drawn(who, item).iter().any(near)
            })
            .collect()
    }

    /// The point that hands out `item`.
    pub(super) fn point(&self, item: &str) -> EntityId {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let found: Vec<EntityId> = registry
            .query_by_component_and_tag(ComponentKind::ItemSpawn, Some(item))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(found.len(), 1, "one point for `{item}`");
        found[0]
    }

    /// How many takes the point that hands out `item` remembers.
    pub(super) fn takes(&self, item: &str) -> usize {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let point = registry.get_component::<ItemSpawnComponent>(self.point(item));
        point.unwrap().takes.len()
    }

    /// `fire`, as a trigger or a script does it.
    pub(super) fn fire(&self, item: &str) {
        let point = self.point(item);
        let session = self.party.relay.app.session.as_ref().unwrap();
        postretro_sim::item_spawner::fire_item_spawn_member(
            &mut session.scripting.script_ctx.registry.borrow_mut(),
            point,
            &session.scripting.spawn_context,
        );
    }

    /// Where the one weapon a player let go of lies.
    #[track_caller]
    pub(super) fn dropped(&self) -> Vec3 {
        let session = self.party.relay.app.session.as_ref().unwrap();
        let items: Vec<EntityId> = session
            .touch_system
            .dropped_weapons()
            .map(|weapon| weapon.item)
            .collect();
        assert_eq!(items.len(), 1, "one weapon lies where it was let go of");
        let registry = session.scripting.script_ctx.registry.borrow();
        registry
            .get_component::<Transform>(items[0])
            .unwrap()
            .position
    }

    pub(super) fn dropped_count(&self) -> usize {
        let session = self.party.relay.app.session.as_ref().unwrap();
        session.touch_system.dropped_weapons().count()
    }

    /// The map place under `at`.
    pub(super) fn spot_of(&self, at: Vec3) -> Spot {
        let units = |metres: f32| (-metres / METRES_PER_MAP_UNIT).round() as i32;
        [units(at.z), units(at.x)]
    }
}
