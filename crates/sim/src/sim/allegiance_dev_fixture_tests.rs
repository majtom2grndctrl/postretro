// The allegiance Scripting surface example (content/dev/scripts/
// mend-weapon.{ts,luau}) run as mod manifests through the production script
// runtime, then driven through real host hitscan: a player's mend sidearm
// heals a drone through the `mending` policy and damages a raider, in both
// runtimes. The co-op teammate case is netcode's.
// See: docs/scripting-reference.md (Friendly fire) · context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::sync::Arc;

use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_entities::components::defense_layers::{DefenseLayer, DefenseLayersComponent};
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    EntityId, EntityRegistry, EntityStateComponent, FactionRegistry, ImpactEventDescriptor,
    LiveFriendlyFire, PLAYER_FACTION_INDEX, ScriptCtx, Transform,
};
use postretro_foundation::WeaponDescriptor;
use postretro_scripting_core::runtime::ModManifestResult;
use serde_json::json;

use super::allegiance_tests::set_faction;
use super::status_dev_fixture_tests::{dev_scripts, run_manifest};
use super::tests::idle_brain;
use super::weapon_stage::run_local_weapon_command_with_content;
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::impact_policy::ImpactPolicyRuntime;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::{FireButtonState, WeaponFireCommand};

const MEND_DAMAGE: f32 = 12.0;

/// The example in each runtime: the TS twin bundled as a debug launch
/// compiles a start script, and the Luau twin as written.
fn manifests() -> Vec<(&'static str, ModManifestResult)> {
    let ts = postretro_script_compiler::bundle_entry(&dev_scripts().join("mend-weapon.ts"))
        .expect("mend-weapon.ts bundles");
    let luau = std::fs::read_to_string(dev_scripts().join("mend-weapon.luau"))
        .expect("mend-weapon.luau reads");
    vec![
        ("TypeScript", run_manifest("start-script.js", &ts)),
        ("Luau", run_manifest("start-script.luau", &luau)),
    ]
}

/// Writes each hit's `impact.damageScale` to the target's `scale` state.
fn scale_probe() -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: "probe.scale".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: None,
        policy: vec![json!({
            "primitive": "setState",
            "target": "@impact.target",
            "args": { "name": "scale", "value": { "op": "input", "name": "@impact.damageScale" } },
        })],
    }
}

/// The example's vocabulary, table and policies over a host registry, with a
/// `shield` layer kind so a drone can carry one.
struct Demo {
    ctx: ScriptCtx,
    factions: FactionRegistry,
    policies: RefCell<ImpactPolicyRuntime>,
    pistol: WeaponDescriptor,
    drones: f32,
    raiders: f32,
}

impl Demo {
    fn new(manifest: &ModManifestResult) -> Self {
        let ctx = ScriptCtx::new();
        let mut vocabulary = manifest.defense.clone();
        vocabulary.layers = vec!["shield".to_string()];
        {
            let mut registry = ctx.registry.borrow_mut();
            registry.set_defense_vocabulary(Arc::new(vocabulary));
            registry.advance_host_tick();
        }
        let mut policies = ImpactPolicyRuntime::new(ctx.clone());
        let mut events = manifest.events.clone();
        events.push(scale_probe());
        policies.replace_global_events(events);
        let pistol = manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some("mend_pistol"))
            .and_then(|entity| entity.weapon.clone())
            .expect("the example declares the mend sidearm");
        let faction = |name: &str| manifest.factions.index_for_name(name).unwrap();
        Self {
            drones: faction("drones"),
            raiders: faction("raiders"),
            factions: manifest.factions.clone(),
            policies: RefCell::new(policies),
            pistol,
            ctx,
        }
    }

    fn registry(&self) -> std::cell::RefMut<'_, EntityRegistry> {
        self.ctx.registry.borrow_mut()
    }

    /// A brain-bearing NPC of `faction` at `x`, 5 m down -Z, at `health` of
    /// 100, with an empty `shield` layer.
    fn spawn_npc(&self, faction: f32, x: f32, health: f32) -> EntityId {
        let mut registry = self.registry();
        let npc = registry.spawn(Transform {
            position: Vec3::new(x, 0.0, -5.0),
            ..Transform::default()
        });
        registry
            .set_component(
                npc,
                HealthComponent {
                    max: 100.0,
                    current: health,
                    hitbox: Some(Hitbox {
                        half_extents: Vec3::splat(0.5),
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .unwrap();
        registry.set_component(npc, idle_brain()).unwrap();
        registry
            .set_component(
                npc,
                DefenseLayersComponent {
                    layers: vec![DefenseLayer {
                        name: "shield".to_string(),
                        value: 0.0,
                        capacity: 20.0,
                        recharge_delay_ms: 3_000.0,
                        recharge_rate: 10.0,
                        resist: Vec::new(),
                        refill: Default::default(),
                    }],
                    ..DefenseLayersComponent::default()
                },
            )
            .unwrap();
        set_faction(&mut registry, npc, faction);
        // A sentinel the scale probe overwrites when a hit registers.
        registry.entity_state_mut(npc).unwrap().set("scale", -1.0);
        npc
    }

    /// One mend sidearm shot from a `shooter_faction` pawn at the origin at
    /// `target`, through the host's hitscan, its policies evaluated as each
    /// impact lands.
    fn shoot(&self, shooter_faction: f32, target: EntityId) {
        let aim = {
            let mut registry = self.registry();
            let position = registry
                .get_component::<Transform>(target)
                .unwrap()
                .position;
            let shooter = registry.spawn(Transform::default());
            set_faction(&mut registry, shooter, shooter_faction);
            let weapon = registry.spawn(Transform::default());
            registry
                .set_component(weapon, WeaponComponent::from_descriptor(&self.pistol))
                .unwrap();
            let mut inventory = Inventory::default();
            inventory.wieldables[0] = Some(weapon);
            registry.set_component(shooter, inventory).unwrap();
            (shooter, position.normalize())
        };
        let world = CollisionWorld::new();
        run_local_weapon_command_with_content(
            &self.ctx.registry,
            Some(aim.0),
            false,
            &[],
            None,
            None,
            &WeaponFireCommand {
                button: FireButtonState {
                    pressed: true,
                    active: true,
                },
                aim_origin: Vec3::ZERO,
                aim_direction: aim.1,
                can_fire: true,
            },
            false,
            &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
            EnvironmentView::level_only(0.0),
            &HitZoneStore::new(),
            LiveFriendlyFire::with_empty_overlay(&self.factions),
            0.0,
            0.0,
            &mut |registry| {
                self.policies
                    .borrow_mut()
                    .evaluate_pending_in_registry(registry)
            },
            Some(Default::default()),
            None,
            false,
        );
    }

    fn health(&self, entity: EntityId) -> HealthComponent {
        self.registry()
            .get_component::<HealthComponent>(entity)
            .unwrap()
            .clone()
    }

    fn set_health(&self, entity: EntityId, current: f32, death_handled: bool) {
        let mut health = self.health(entity);
        health.current = current;
        health.death_handled = death_handled;
        self.registry().set_component(entity, health).unwrap();
    }

    fn layers(&self, entity: EntityId) -> DefenseLayersComponent {
        self.registry()
            .get_component::<DefenseLayersComponent>(entity)
            .unwrap()
            .clone()
    }

    fn scale(&self, entity: EntityId) -> f32 {
        self.registry()
            .get_component::<EntityStateComponent>(entity)
            .unwrap()
            .get("scale")
    }
}

// A player's mend hit on a drone heals it by the sidearm's damage
// (`impact.raw`) and clamps at max health; on a raider it damages; the hits
// read `impact.damageScale` 0 and 1; a settled stateless drone stays down;
// and a stream of mend hits leaves a shielded drone's recharge stamp alone,
// where one raider's landing hit would move it.
#[test]
fn mend_sidearm_heals_drones_and_damages_raiders() {
    for (runtime, manifest) in manifests() {
        let demo = Demo::new(&manifest);
        let drone = demo.spawn_npc(demo.drones, 0.0, 50.0);
        let raider = demo.spawn_npc(demo.raiders, 4.0, 100.0);

        demo.shoot(PLAYER_FACTION_INDEX, drone);
        assert_eq!(
            demo.health(drone).current,
            50.0 + MEND_DAMAGE,
            "{runtime}: heals by raw"
        );
        assert_eq!(demo.scale(drone), 0.0, "{runtime}");
        demo.set_health(drone, 95.0, false);
        demo.shoot(PLAYER_FACTION_INDEX, drone);
        assert_eq!(demo.health(drone).current, 100.0, "{runtime}: clamps");

        demo.shoot(PLAYER_FACTION_INDEX, raider);
        assert_eq!(
            demo.health(raider).current,
            100.0 - MEND_DAMAGE,
            "{runtime}: damages a raider"
        );
        assert_eq!(demo.scale(raider), 1.0, "{runtime}");

        let settled = demo.spawn_npc(demo.drones, -4.0, 0.0);
        demo.set_health(settled, 0.0, true);
        demo.shoot(PLAYER_FACTION_INDEX, settled);
        let health = demo.health(settled);
        assert_eq!(demo.scale(settled), 0.0, "{runtime}: the hit registers");
        assert_eq!(
            (health.current, health.death_handled),
            (0.0, true),
            "{runtime}: no stateless revive"
        );

        let shielded = demo.spawn_npc(demo.drones, -2.0, 50.0);
        let stamp = demo.layers(shielded);
        assert_eq!(stamp.last_hit_tick, None);
        for _ in 0..5 {
            demo.shoot(PLAYER_FACTION_INDEX, shielded);
        }
        assert_eq!(demo.layers(shielded), stamp, "{runtime}: recharge runs on");
        assert_eq!(demo.health(shielded).current, 100.0, "{runtime}");
        demo.shoot(demo.raiders, shielded);
        assert_ne!(
            demo.layers(shielded).last_hit_tick,
            None,
            "{runtime}: a landing hit stamps the layer"
        );
    }
}
