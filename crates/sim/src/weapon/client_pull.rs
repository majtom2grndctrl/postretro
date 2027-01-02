// Connected-client pull presentation: reads the slot-correlated owner-private
// weapon projection to choose what a predicted pull shows, and turns that
// choice into its emissions, projectile spawn and hit declaration. Presentation
// only: every pull the fire gate passes is predicted and declared as a fire.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use postretro_entities::components::inventory::QUICK_MELEE_SLOT;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::slot_table::{SlotTable, SlotValue};
use postretro_foundation::ReloadStyle;

/// One owner-private weapon value and the host wieldable slot it describes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotSample<T> {
    pub slot: usize,
    pub value: T,
}

/// The owner-private weapon projection as a connected client last received
/// it, each value beside the host wieldable slot it describes. The host
/// projects its own active weapon, which lags a local switch by a round trip,
/// and state records arrive per slot rather than atomically, so values may
/// briefly describe different slots. Presentation trusts a value only for the
/// slot it names.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ReplicatedWeaponProjection {
    /// `player.weaponCooldownMs`.
    pub cooldown: Option<SlotSample<f32>>,
    /// `player.ammo`. A sample whose value is `None` is the host naming a
    /// slot whose weapon has no magazine: an authoritative absence, which
    /// clears the store value as the host HUD does.
    pub magazine: Option<SlotSample<Option<f32>>>,
    /// `player.ammoReserve`, with the same absence as [`Self::magazine`].
    pub reserve: Option<SlotSample<Option<f32>>>,
    /// `player.ammoReserveMax`, with the same absence as [`Self::reserve`].
    pub reserve_max: Option<SlotSample<Option<f32>>>,
    /// `player.reloadProgress`.
    pub reload_progress: Option<SlotSample<f32>>,
    /// `player.reloadActive`.
    pub reload_active: Option<SlotSample<bool>>,
    /// `player.heat`, absent for a slot whose weapon runs no heat.
    pub heat: Option<SlotSample<Option<f32>>>,
    /// `player.overheatAt`, with the same absence as [`Self::heat`].
    pub overheat_at: Option<SlotSample<Option<f32>>>,
    /// `player.overheated`; a weapon without heat reads `false`.
    pub overheated: Option<SlotSample<bool>>,
    /// The quick-melee weapon for the hand its host sees, which every snapshot
    /// carries whole and apart from the active slot's values; `None` for a hand with
    /// none.
    pub quick_melee: Option<QuickMeleeProjection>,
}

/// The host's copy of one of this client's own quick-melee weapons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuickMeleeProjection {
    /// Which one: the host instance its tuning row names. Host and client switch
    /// guns a round trip apart, and one weapon's state is not another's.
    pub instance: u32,
    pub cooldown_ms: f32,
    pub overheated: bool,
}

impl ReplicatedWeaponProjection {
    /// The projection that `weapon`, a quick-melee weapon, reads for its own pulls: its
    /// values, under its firing slot. Empty when the host last spoke of another.
    pub fn of_quick_melee(&self, weapon: &WeaponComponent) -> Self {
        self.of_quick_melee_with_slots(weapon, None)
    }

    /// [`Self::of_quick_melee`] enriched with the carrier's replicated
    /// `player.resource.<name>` count when `weapon` spends direct ammo, so
    /// connected-client dry-fire prediction works regardless of which weapon is
    /// in hand (AC 33).
    pub fn of_quick_melee_with_slots(
        &self,
        weapon: &WeaponComponent,
        slots: Option<&SlotTable>,
    ) -> Self {
        let slot = QUICK_MELEE_SLOT;
        let direct_reserve = carrier_direct_reserve_sample(weapon, slot, slots);
        let Some(quick) = self.quick_melee_of(weapon) else {
            return Self {
                reserve: direct_reserve,
                ..Self::default()
            };
        };
        Self {
            cooldown: Some(SlotSample {
                slot,
                value: quick.cooldown_ms,
            }),
            overheated: Some(SlotSample {
                slot,
                value: quick.overheated,
            }),
            reserve: direct_reserve,
            ..Self::default()
        }
    }

    /// Overlay the carrier's replicated `player.resource.<name>` count onto
    /// `reserve` for `active_slot` when `weapon` spends direct ammo and
    /// `slots` carries that count. Falls back to `self` when `slots` is absent
    /// or unpopulated.
    pub fn with_carrier_resource_from_slots(
        &self,
        weapon: &WeaponComponent,
        active_slot: usize,
        slots: Option<&SlotTable>,
    ) -> Self {
        let mut out = *self;
        if let Some(sample) = carrier_direct_reserve_sample(weapon, active_slot, slots) {
            out.reserve = Some(sample);
        }
        out
    }

    /// What the host last said of `weapon`, a quick-melee weapon, if it was the one
    /// spoken of.
    pub fn quick_melee_of(&self, weapon: &WeaponComponent) -> Option<QuickMeleeProjection> {
        self.quick_melee
            .filter(|quick| weapon.host_instance == Some(quick.instance))
    }

    /// Whether the host runs a reload of the weapon in `slot`, as far as this
    /// client has heard. A flag held at full progress is a reload just done.
    pub fn reloads(&self, slot: usize) -> bool {
        sample_for_slot(self.reload_active, slot) == Some(true)
            && sample_for_slot(self.reload_progress, slot).is_some_and(|progress| progress < 1.0)
    }

    /// Take every value `fresh` carries and keep the rest. A fresh absence is
    /// carried: it replaces the held count.
    pub fn merge(&mut self, fresh: &Self) {
        fn take<T: Copy>(held: &mut Option<SlotSample<T>>, fresh: Option<SlotSample<T>>) {
            if fresh.is_some() {
                *held = fresh;
            }
        }
        take(&mut self.cooldown, fresh.cooldown);
        take(&mut self.magazine, fresh.magazine);
        take(&mut self.reserve, fresh.reserve);
        take(&mut self.reserve_max, fresh.reserve_max);
        take(&mut self.reload_progress, fresh.reload_progress);
        take(&mut self.reload_active, fresh.reload_active);
        take(&mut self.heat, fresh.heat);
        take(&mut self.overheat_at, fresh.overheat_at);
        take(&mut self.overheated, fresh.overheated);
    }

    /// The host wieldable slot every held sample names, or `None` when there
    /// are none or they disagree. Every sample carries the host's active slot,
    /// so agreement reads as the slot the host holds; records arriving per
    /// slot make a disagreement transient, never evidence.
    pub fn agreed_slot(&self) -> Option<usize> {
        let slots = [
            self.cooldown.map(|sample| sample.slot),
            self.magazine.map(|sample| sample.slot),
            self.reserve.map(|sample| sample.slot),
            self.reserve_max.map(|sample| sample.slot),
            self.reload_progress.map(|sample| sample.slot),
            self.reload_active.map(|sample| sample.slot),
            self.heat.map(|sample| sample.slot),
            self.overheat_at.map(|sample| sample.slot),
            self.overheated.map(|sample| sample.slot),
        ];
        let mut named = slots.into_iter().flatten();
        let first = named.next()?;
        named.all(|slot| slot == first).then_some(first)
    }
}

fn carrier_direct_reserve_sample(
    weapon: &WeaponComponent,
    slot: usize,
    slots: Option<&SlotTable>,
) -> Option<SlotSample<Option<f32>>> {
    let ammo = weapon
        .ammo
        .as_ref()
        .filter(|ammo| ammo.capacity.is_none())?;
    match slots?.player_resource(&ammo.ammo_type)?.value {
        Some(SlotValue::Number(count)) if count.is_finite() => Some(SlotSample {
            slot,
            value: Some(count),
        }),
        _ => None,
    }
}

/// A sample's value when it describes `slot`.
fn sample_for_slot<T: Copy>(sample: Option<SlotSample<T>>, slot: usize) -> Option<T> {
    sample
        .filter(|sample| sample.slot == slot)
        .map(|sample| sample.value)
}

/// What a connected client shows for a trigger pull. Presentation only: every
/// pull the fire gate passes is predicted and declared the same way, so the
/// host applies damage whenever it fires, and a wrong guess costs a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientPullPresentation {
    /// Fire sound, muzzle FX, predicted impact and any predicted projectile.
    Fire,
    /// The host's `Empty`: the dry-fire sound only.
    DryFire,
    /// The host's silent `Rejected`: a reload the pull cannot cancel is
    /// running, or the weapon is overheated. Nothing is heard or seen.
    Silent,
}

/// Choose a pull's presentation from the replicated resource and reload
/// state, mirroring what the host authorizes:
///
/// - An overheated heat weapon is refused silently. The crossing shot itself
///   fires: the latch it sets arrives a round trip later.
/// - A weapon without a magazine dry fires when the carried count cannot pay
///   for a shot.
/// - An idle weapon whose magazine cannot pay for a shot dry fires; with ammo
///   it fires.
/// - During a magazine reload the host refuses every pull. During a per-shell
///   reload a pull the magazine covers cancels the reload and fires; one it
///   does not cover is refused.
/// - A reload flag held at full progress is the Completed endpoint the owner
///   projection replays; live progress stays below 1 while a reload runs, so
///   the weapon is idle.
///
/// A resourceless weapon presents a fire, as does any value used that is
/// absent or describes a slot other than `active_slot`. So does a magazine or
/// charge the host names absent for this slot: the host holds a weapon of
/// another kind there, which this rule cannot judge.
pub fn client_pull_presentation(
    weapon: &WeaponComponent,
    active_slot: usize,
    projection: &ReplicatedWeaponProjection,
) -> ClientPullPresentation {
    let effective = weapon.effective();
    if effective.heat.is_some() {
        return match sample_for_slot(projection.overheated, active_slot) {
            Some(true) => ClientPullPresentation::Silent,
            _ => ClientPullPresentation::Fire,
        };
    }
    let Some(ammo) = effective.ammo else {
        return ClientPullPresentation::Fire;
    };
    if ammo.capacity.is_none() {
        return match sample_for_slot(projection.reserve, active_slot) {
            Some(Some(reserve)) if reserve < ammo.cost_per_shot as f32 => {
                ClientPullPresentation::DryFire
            }
            _ => ClientPullPresentation::Fire,
        };
    }
    let (Some(Some(magazine)), Some(reload_active)) = (
        sample_for_slot(projection.magazine, active_slot),
        sample_for_slot(projection.reload_active, active_slot),
    ) else {
        return ClientPullPresentation::Fire;
    };
    let reloading = if reload_active {
        let Some(progress) = sample_for_slot(projection.reload_progress, active_slot) else {
            return ClientPullPresentation::Fire;
        };
        progress < 1.0
    } else {
        false
    };
    let covers_shot = magazine >= ammo.cost_per_shot as f32;
    match (reloading, ammo.reload_style) {
        (false, _) if covers_shot => ClientPullPresentation::Fire,
        (false, _) => ClientPullPresentation::DryFire,
        (true, ReloadStyle::PerShell) if covers_shot => ClientPullPresentation::Fire,
        (true, _) => ClientPullPresentation::Silent,
    }
}

/// When a predicted pull declares its hits to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientShotDeclaration {
    /// Declare the resolved hitscan hits and world contacts now.
    ResolvedNow,
    /// Declare the shot with no hits now. An actual materialization failure or expiry has no later contact to declare.
    EmptyNow,
    /// The predicted projectile declares its contact or expiry later. If it
    /// fails to materialize, the caller declares [`Self::EmptyNow`] instead.
    OnProjectileResolution,
}

/// What a predicted pull does once it has a resolution, by presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientPullEffects {
    /// Weapon event addresses to raise, in order. `impact` carries the
    /// resolution's contacts; the others carry the shooter.
    pub addresses: Vec<&'static str>,
    /// Spawn the predicted projectile from the resolution's launch.
    pub spawn_projectile: bool,
    pub declaration: ClientShotDeclaration,
}

/// Turn a predicted pull's presentation into its effects. `has_projectile_launch`
/// is whether the resolution carries a projectile launch; `has_contacts` is
/// whether it resolved any hitscan contact.
///
/// Only a [`ClientPullPresentation::Fire`] raises `activate` (muzzle FX), an
/// `impact` at its contacts, or projectile cosmetics. A dry fire raises
/// `dry_fire` alone; a silent pull raises nothing. Every presentation still
/// declares: a hitscan shot declares its resolved hits at once whatever it
/// presents, and every projectile simulates and declares contact regardless of cosmetics.
pub fn client_pull_effects(
    presentation: ClientPullPresentation,
    has_projectile_launch: bool,
    has_contacts: bool,
) -> ClientPullEffects {
    let addresses = match presentation {
        ClientPullPresentation::Fire if has_contacts => vec!["activate", "impact"],
        ClientPullPresentation::Fire => vec!["activate"],
        ClientPullPresentation::DryFire => vec!["dry_fire"],
        ClientPullPresentation::Silent => Vec::new(),
    };
    let spawn_projectile = has_projectile_launch;
    let declaration = if !has_projectile_launch {
        ClientShotDeclaration::ResolvedNow
    } else {
        ClientShotDeclaration::OnProjectileResolution
    };
    ClientPullEffects {
        addresses,
        spawn_projectile,
        declaration,
    }
}

/// A stale owner projection chooses cosmetics using the frozen shot's actual cost.
pub fn client_shot_presentation(
    weapon: &WeaponComponent,
    active_slot: usize,
    projection: &ReplicatedWeaponProjection,
    shot: &super::ResolvedWeaponShot,
) -> ClientPullPresentation {
    use postretro_foundation::ShotResourceCost;
    match shot.activation.values.resource_cost {
        ShotResourceCost::Heat(_) => {
            if sample_for_slot(projection.overheated, active_slot) == Some(true) {
                ClientPullPresentation::Silent
            } else {
                ClientPullPresentation::Fire
            }
        }
        ShotResourceCost::Ammo(cost) => {
            if weapon.has_direct_ammo() {
                if matches!(
                    sample_for_slot(projection.reserve, active_slot),
                    Some(Some(reserve)) if reserve < cost as f32
                ) {
                    ClientPullPresentation::DryFire
                } else {
                    ClientPullPresentation::Fire
                }
            } else {
                let (Some(Some(magazine)), Some(reload_active)) = (
                    sample_for_slot(projection.magazine, active_slot),
                    sample_for_slot(projection.reload_active, active_slot),
                ) else {
                    return ClientPullPresentation::Fire;
                };
                let reloading = if reload_active {
                    let Some(progress) = sample_for_slot(projection.reload_progress, active_slot)
                    else {
                        return ClientPullPresentation::Fire;
                    };
                    progress < 1.0
                } else {
                    false
                };
                let per_shell = weapon
                    .effective()
                    .ammo
                    .is_some_and(|ammo| ammo.reload_style == ReloadStyle::PerShell);
                if reloading && !(per_shell && magazine >= cost as f32) {
                    ClientPullPresentation::Silent
                } else if magazine >= cost as f32 {
                    ClientPullPresentation::Fire
                } else {
                    ClientPullPresentation::DryFire
                }
            }
        }
        ShotResourceCost::None => ClientPullPresentation::Fire,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc_probe::AllocSnapshot;

    /// Regression: each predicted tick built the slot's name for every weapon that
    /// spends straight from the carried count.
    #[test]
    fn a_predicted_tick_reads_the_carried_count_without_allocating() {
        let descriptor: postretro_entities::data_descriptors::WeaponDescriptor =
            serde_json::from_value(serde_json::json!({
                "damage": 10.0,
                "range": 64.0,
                "resolution": "hitscan",
                "primary": {
                    "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }]
                },
                "ammo": { "resource": { "kind": "resource", "name": "plasma" } },
            }))
            .unwrap();
        let gun = WeaponComponent::from_descriptor(&descriptor.validate().unwrap());
        let mut slots = SlotTable::new();
        slots.replace_player_resource_slots(&["shells".to_string(), "plasma".to_string()]);
        slots.get_mut("player.resource.plasma").unwrap().value = Some(SlotValue::Number(3.0));

        let held = ReplicatedWeaponProjection::default();
        let probe = AllocSnapshot::arm();
        let read = held.with_carrier_resource_from_slots(&gun, 1, Some(&slots));
        assert_eq!(probe.allocs_since(), 0);
        let expected = SlotSample {
            slot: 1,
            value: Some(3.0),
        };
        assert_eq!(read.reserve, Some(expected));
    }

    #[test]
    fn agreed_slot_requires_every_held_sample_to_name_one_slot() {
        assert_eq!(ReplicatedWeaponProjection::default().agreed_slot(), None);
        let mut projection = ReplicatedWeaponProjection {
            cooldown: Some(SlotSample {
                slot: 2,
                value: 0.0,
            }),
            magazine: Some(SlotSample {
                slot: 2,
                value: None,
            }),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(projection.agreed_slot(), Some(2));
        projection.reload_active = Some(SlotSample {
            slot: 0,
            value: false,
        });
        assert_eq!(projection.agreed_slot(), None, "mid-transition records");
    }

    fn effects(
        addresses: &[&'static str],
        spawn_projectile: bool,
        declaration: ClientShotDeclaration,
    ) -> ClientPullEffects {
        ClientPullEffects {
            addresses: addresses.to_vec(),
            spawn_projectile,
            declaration,
        }
    }

    #[test]
    fn client_pull_effects_cover_every_presentation_and_resolution() {
        use ClientPullPresentation::{DryFire, Fire, Silent};
        use ClientShotDeclaration::{OnProjectileResolution, ResolvedNow};
        // ((presentation, projectile launch, contacts), effects)
        let table = [
            // Hitscan: every presentation declares its resolved hits now.
            (
                (Fire, false, true),
                effects(&["activate", "impact"], false, ResolvedNow),
            ),
            (
                (Fire, false, false),
                effects(&["activate"], false, ResolvedNow),
            ),
            (
                (DryFire, false, true),
                effects(&["dry_fire"], false, ResolvedNow),
            ),
            (
                (DryFire, false, false),
                effects(&["dry_fire"], false, ResolvedNow),
            ),
            ((Silent, false, true), effects(&[], false, ResolvedNow)),
            ((Silent, false, false), effects(&[], false, ResolvedNow)),
            // Every semantic projectile declares its later resolution. Cosmetic
            // dry/silent feedback never skips the flight or creates a placeholder.
            (
                (Fire, true, false),
                effects(&["activate"], true, OnProjectileResolution),
            ),
            (
                (Fire, true, true),
                effects(&["activate", "impact"], true, OnProjectileResolution),
            ),
            (
                (DryFire, true, false),
                effects(&["dry_fire"], true, OnProjectileResolution),
            ),
            (
                (DryFire, true, true),
                effects(&["dry_fire"], true, OnProjectileResolution),
            ),
            (
                (Silent, true, false),
                effects(&[], true, OnProjectileResolution),
            ),
            (
                (Silent, true, true),
                effects(&[], true, OnProjectileResolution),
            ),
        ];
        for ((presentation, launch, contacts), expected) in table {
            assert_eq!(
                client_pull_effects(presentation, launch, contacts),
                expected,
                "{presentation:?}, projectile launch {launch}, contacts {contacts}",
            );
        }
    }

    fn heat_weapon() -> WeaponComponent {
        let descriptor: postretro_entities::data_descriptors::WeaponDescriptor =
            serde_json::from_value(serde_json::json!({
                "damage": 10.0,
                "range": 64.0,
                "primary": { "trigger": "hold", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
                "resolution": "hitscan",
                "heat": { "perShot": 10.0, "overheatAt": 80.0, "coolPerSecond": 20.0 },
            }))
            .unwrap();
        WeaponComponent::from_descriptor(&descriptor)
    }

    fn direct_ammo_weapon() -> WeaponComponent {
        let descriptor: postretro_entities::data_descriptors::WeaponDescriptor =
            serde_json::from_value(serde_json::json!({
                "damage": 10.0,
                "range": 64.0,
                "primary": { "trigger": "hold", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
                "resolution": "hitscan",
                "ammo": {
                    "resource": { "kind": "resource", "name": "plasma" },
                    "costPerShot": 4,
                },
            }))
            .unwrap();
        WeaponComponent::from_descriptor(&descriptor)
    }

    fn on_slot<T>(slot: usize, value: T) -> Option<SlotSample<T>> {
        Some(SlotSample { slot, value })
    }

    #[test]
    fn client_pull_an_overheated_heat_weapon_presents_silent_only_for_its_own_slot() {
        use ClientPullPresentation::{Fire, Silent};
        let weapon = heat_weapon();
        let overheated = |slot, value| ReplicatedWeaponProjection {
            overheated: on_slot(slot, value),
            heat: on_slot(slot, Some(80.0)),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(
            client_pull_presentation(&weapon, 1, &overheated(1, true)),
            Silent
        );
        assert_eq!(
            client_pull_presentation(&weapon, 1, &overheated(1, false)),
            Fire,
            "a hot but unlatched weapon fires, including the crossing shot"
        );
        assert_eq!(
            client_pull_presentation(&weapon, 1, &overheated(0, true)),
            Fire,
            "a latch that names another slot describes another weapon"
        );
        assert_eq!(
            client_pull_presentation(&weapon, 1, &ReplicatedWeaponProjection::default()),
            Fire,
            "nothing replicated yet"
        );
    }

    #[test]
    fn client_pull_direct_ammo_below_cost_presents_dry_fire_only_for_its_own_slot() {
        use ClientPullPresentation::{DryFire, Fire};
        let weapon = direct_ammo_weapon();
        let reserve = |slot, value| ReplicatedWeaponProjection {
            reserve: on_slot(slot, value),
            reserve_max: on_slot(slot, value.map(|_| 40.0)),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(
            client_pull_presentation(&weapon, 2, &reserve(2, Some(3.0))),
            DryFire
        );
        assert_eq!(
            client_pull_presentation(&weapon, 2, &reserve(2, Some(4.0))),
            Fire,
            "a count that exactly pays the cost fires"
        );
        assert_eq!(
            client_pull_presentation(&weapon, 2, &reserve(1, Some(0.0))),
            Fire,
            "an empty count that names another slot describes another weapon"
        );
        assert_eq!(
            client_pull_presentation(&weapon, 2, &reserve(2, None)),
            Fire,
            "the host names this slot's weapon resourceless"
        );
        assert_eq!(
            client_pull_presentation(&weapon, 2, &ReplicatedWeaponProjection::default()),
            Fire,
            "nothing replicated yet"
        );
    }

    #[test]
    fn client_pull_a_resource_rule_reads_only_its_own_kind() {
        use ClientPullPresentation::Fire;
        // An empty magazine or reserve never silences a heat weapon, and a latch
        // never dry-fires a direct-ammo weapon: each rule reads its own kind's value.
        let everything_empty = ReplicatedWeaponProjection {
            magazine: on_slot(0, Some(0.0)),
            reserve: on_slot(0, Some(0.0)),
            reload_active: on_slot(0, false),
            overheated: on_slot(0, false),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(
            client_pull_presentation(&heat_weapon(), 0, &everything_empty),
            Fire
        );
        let latched = ReplicatedWeaponProjection {
            overheated: on_slot(0, true),
            ..ReplicatedWeaponProjection::default()
        };
        assert_eq!(
            client_pull_presentation(&direct_ammo_weapon(), 0, &latched),
            Fire
        );
    }

    #[test]
    fn client_pull_merge_carries_heat_and_reserve_max_samples_and_absences() {
        let mut held = ReplicatedWeaponProjection {
            heat: on_slot(0, Some(30.0)),
            overheat_at: on_slot(0, Some(80.0)),
            overheated: on_slot(0, true),
            reserve: on_slot(0, None),
            reserve_max: on_slot(0, None),
            ..ReplicatedWeaponProjection::default()
        };
        held.merge(&ReplicatedWeaponProjection {
            heat: on_slot(1, None),
            overheated: on_slot(1, false),
            reserve: on_slot(1, Some(12.0)),
            ..ReplicatedWeaponProjection::default()
        });
        assert_eq!(held.heat, on_slot(1, None), "a fresh absence replaces heat");
        assert_eq!(held.overheat_at, on_slot(0, Some(80.0)), "not carried");
        assert_eq!(held.overheated, on_slot(1, false));
        assert_eq!(held.reserve, on_slot(1, Some(12.0)));
        assert_eq!(held.reserve_max, on_slot(0, None), "not carried");
    }

    fn predicted_due(weapon: &mut WeaponComponent, button: crate::weapon::FireButtonState) -> bool {
        crate::weapon::activation_prediction::advance_predicted_weapon_tick(
            weapon,
            crate::weapon::execution::ActivationCommand {
                quick: Default::default(),
                tick: 1,
                pawn: 0,
                real_command: true,
                input: postretro_foundation::ActivationInput::default(),
                controller_starts: true,
                primary: button,
                secondary: crate::weapon::FireButtonState {
                    pressed: false,
                    active: false,
                },
            },
            false,
            1000.0 / 60.0,
            true,
        )
        .shot
        .is_some()
    }
    #[test]
    fn client_pull_fire_gate_never_simulates_heat_or_direct_ammo() {
        // Connected clients read replicated heat and carrier resources; the
        // local fire gate neither consults nor advances them.
        let pull = crate::weapon::FireButtonState {
            pressed: true,
            active: true,
        };
        let mut hot = heat_weapon();
        let latched = {
            let heat = hot.heat.as_mut().unwrap();
            heat.heat = 80.0;
            heat.overheated = true;
            *heat
        };
        assert!(predicted_due(&mut hot, pull));
        assert_eq!(hot.heat, Some(latched), "no cooling, no latch clear");

        let mut direct = direct_ammo_weapon();
        assert!(predicted_due(&mut direct, pull));
        assert_eq!(direct.magazine, 0, "no local resource simulation");
    }
}
