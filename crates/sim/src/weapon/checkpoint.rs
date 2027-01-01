// What one activation tick changes on a weapon, kept to undo it.
// See: context/lib/entity_model.md §4

use postretro_entities::AmmoReserve;
use postretro_entities::components::ammo_reserve::ResourceCheckpoint;
use postretro_entities::components::weapon::{ShownSwing, WeaponComponent};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::ActivationToken;

/// Mutable state checkpoint for an effect that can fail to materialize. Installed
/// tuning is shared and unchanged; passive updates precede this transaction.
#[derive(Debug, Clone, Copy)]
pub struct WeaponActivationCheckpoint {
    state: WieldableState,
    swing: Option<ShownSwing>,
    finished_strike: Option<ActivationToken>,
    activation_clock: u32,
    last_activation_tick: Option<u32>,
    shoot_press_consumed: bool,
    secondary_press_consumed: bool,
    reload_press_consumed: bool,
    cooldown_remaining_ms: f32,
    magazine: u32,
    heat: Option<postretro_entities::components::weapon_resource::WeaponHeat>,
    resource: Option<ResourceCheckpoint>,
    shells_fired: u32,
    bloom_accumulator_degrees: f32,
    bloom_idle_ms: f32,
}
impl WeaponActivationCheckpoint {
    pub fn capture(weapon: &WeaponComponent, carrier_reserve: Option<&AmmoReserve>) -> Self {
        let resource = weapon
            .ammo
            .as_ref()
            .filter(|ammo| ammo.capacity.is_none())
            .and_then(|ammo| carrier_reserve?.capture_checkpoint(&ammo.ammo_type));
        Self {
            state: weapon.state,
            swing: weapon.swing,
            finished_strike: weapon.finished_strike,
            activation_clock: weapon.activation_clock,
            last_activation_tick: weapon.last_activation_tick,
            shoot_press_consumed: weapon.shoot_press_consumed,
            secondary_press_consumed: weapon.secondary_press_consumed,
            reload_press_consumed: weapon.reload_press_consumed,
            cooldown_remaining_ms: weapon.cooldown_remaining_ms,
            magazine: weapon.magazine,
            heat: weapon.heat,
            resource,
            shells_fired: weapon.shells_fired,
            bloom_accumulator_degrees: weapon.bloom_accumulator_degrees,
            bloom_idle_ms: weapon.bloom_idle_ms,
        }
    }
    pub fn restore(self, weapon: &mut WeaponComponent, carrier_reserve: Option<&mut AmmoReserve>) {
        weapon.state = self.state;
        weapon.swing = self.swing;
        weapon.finished_strike = self.finished_strike;
        weapon.activation_clock = self.activation_clock;
        weapon.last_activation_tick = self.last_activation_tick;
        weapon.shoot_press_consumed = self.shoot_press_consumed;
        weapon.secondary_press_consumed = self.secondary_press_consumed;
        weapon.reload_press_consumed = self.reload_press_consumed;
        weapon.cooldown_remaining_ms = self.cooldown_remaining_ms;
        weapon.magazine = self.magazine;
        weapon.heat = self.heat;
        if let (Some(checkpoint), Some(reserve)) = (self.resource, carrier_reserve) {
            reserve.restore_checkpoint(checkpoint);
        }
        weapon.shells_fired = self.shells_fired;
        weapon.bloom_accumulator_degrees = self.bloom_accumulator_degrees;
        weapon.bloom_idle_ms = self.bloom_idle_ms;
    }
}
