// NPC attacks naming a weapon's attack mode: the start applies the attack's
// mode, a live execution keeps the mode it started in, and the reach gate and
// cooldown read the mode.
// See: context/lib/entity_model.md §7c, §Components (Attack modes)

use super::*;
use postretro_entities::components::projectile::ProjectileComponent;

const RIFLE: &str = "enemy.modal_rifle";

/// Indices of [`modal_rifle`]'s modes.
const NEAR: u8 = 0;

/// `enemy.modal_rifle`: a 2 m, 13-damage projectile weapon with 300 ms
/// recovery. Modes: `near` (the weapon's own lanes, the default), `long` (×2
/// reach, 750 ms recovery), `short` (×0.5 reach), `burst` (×2 reach, three
/// shots 20 ms apart, 400 ms recovery), `charged` (full charge at 48 ms, ×3
/// damage).
fn modal_rifle() -> [EntityTypeDescriptor; 1] {
    let mut descriptor = projectile_weapon_descriptor(RIFLE, 2.0, 13.0, 300.0);
    descriptor.weapon.as_mut().unwrap().modes = serde_json::from_value(serde_json::json!([
        {"name": "near"},
        {"name": "long", "rangeScale": 2.0,
         "primary": {"trigger": "press", "recoveryMs": 750.0, "steps": [{"kind": "shot"}]}},
        {"name": "short", "rangeScale": 0.5},
        {"name": "burst", "rangeScale": 2.0,
         "primary": {"trigger": "press", "recoveryMs": 400.0, "steps": [
            {"kind": "shot"}, {"kind": "wait", "durationMs": 20.0},
            {"kind": "shot"}, {"kind": "wait", "durationMs": 20.0}, {"kind": "shot"}]}},
        {"name": "charged",
         "primary": {"trigger": "press", "recoveryMs": 300.0,
                     "charge": {"minMs": 0.0, "fullMs": 48.0},
                     "steps": [{"kind": "shot", "scale": {"damage": 3.0}}]}},
    ]))
    .unwrap();
    [descriptor]
}

/// A standing graph: activity `strike` fires attack `attack` in `first`;
/// activity `strike_other` fires attack `other` in `second`. Both use the
/// modal rifle; `None` fires its default mode.
fn modal_graph(first: Option<&str>, second: Option<&str>) -> BehaviorGraphDescriptor {
    let mut graph = standing_projectile_attack_graph(RIFLE);
    let attack = graph.attacks.get_mut("attack").unwrap();
    attack.mode = first.map(str::to_string);
    let mut other = attack.clone();
    other.mode = second.map(str::to_string);
    graph.attacks.insert("other".to_string(), other);
    graph.envelope.activities.insert(
        "strike_other".to_string(),
        authored_state(
            "attack",
            MotionVerb::Hold,
            Some(ActionVerb::attack("other")),
        ),
    );
    graph
}

struct ModalWorld {
    registry: EntityRegistry,
    runtime: AiRuntime,
    enemy: EntityId,
    graph: BehaviorGraphDescriptor,
    descriptors: [EntityTypeDescriptor; 1],
}

impl ModalWorld {
    /// An enemy at the origin in `strike`, a player `distance` metres away.
    fn new(graph: BehaviorGraphDescriptor, distance: f32) -> Self {
        let mut registry = EntityRegistry::new();
        spawn_player(&mut registry, Vec3::new(distance, 0.0, 0.0));
        let enemy = spawn_enemy(
            &mut registry,
            Vec3::ZERO,
            authored_brain(&graph, "strike"),
            50.0,
        );
        Self {
            registry,
            runtime: AiRuntime::deciding_every_tick(),
            enemy,
            graph,
            descriptors: modal_rifle(),
        }
    }

    /// One 60 Hz tick: the projectiles it launched.
    fn tick(&mut self) -> Vec<EntityId> {
        tick_persistent_enemy_weapon(&mut self.registry, &mut self.runtime, &self.descriptors, 1)
            .projectile_spawns
            .into_iter()
            .map(|spawn| spawn.projectile)
            .collect()
    }

    /// Launched projectiles' flight ranges, one tick at a time, `ticks` ticks.
    fn ranges(&mut self, ticks: usize) -> Vec<(usize, f32)> {
        let mut ranges = Vec::new();
        for tick in 0..ticks {
            for projectile in self.tick() {
                ranges.push((tick, self.projectile(projectile).remaining_range));
            }
        }
        ranges
    }

    fn projectile(&self, id: EntityId) -> &ProjectileComponent {
        self.registry
            .get_component::<ProjectileComponent>(id)
            .unwrap()
    }

    fn enter(&mut self, activity: &str) {
        let mut brain = self
            .registry
            .get_component::<BrainComponent>(self.enemy)
            .unwrap()
            .clone();
        assert!(brain.enter_activity_at(0, graph_activity_index(&self.graph, activity).unwrap()));
        self.registry.set_component(self.enemy, brain).unwrap();
    }

    fn brain(&self) -> &BrainComponent {
        self.registry
            .get_component::<BrainComponent>(self.enemy)
            .unwrap()
    }

    fn rifle_mut(&mut self) -> &mut postretro_entities::components::weapon::WeaponComponent {
        self.runtime.weapons.weapon_mut(self.enemy, RIFLE).unwrap()
    }
}

fn flights(ranges: &[(usize, f32)]) -> Vec<f32> {
    ranges.iter().map(|(_, range)| *range).collect()
}

#[test]
fn npc_attack_fires_its_mode() {
    // An attack naming no mode fires the weapon's default: the weapon's 2 m.
    let mut world = ModalWorld::new(modal_graph(None, None), 1.5);
    assert_eq!(flights(&world.ranges(1)), [2.0]);
    // A named mode fires that mode's reach.
    let mut world = ModalWorld::new(modal_graph(Some("long"), None), 1.5);
    assert_eq!(flights(&world.ranges(1)), [4.0]);
    assert_eq!(world.rifle_mut().applied_mode, Some(1));
}

#[test]
fn npc_reach_gate_reads_the_mode_scale() {
    // Scaled up: at 3 m the default refuses and `long` (4 m) fires.
    for (mode, fires) in [(None, false), (Some("long"), true)] {
        let mut world = ModalWorld::new(modal_graph(mode, None), 3.0);
        assert_eq!(world.ranges(1).len(), usize::from(fires), "{mode:?} at 3 m");
    }
    // Scaled down: at 1.5 m the default fires and `short` (1 m) refuses.
    for (mode, fires) in [(None, true), (Some("short"), false)] {
        let mut world = ModalWorld::new(modal_graph(mode, None), 1.5);
        assert_eq!(
            world.ranges(1).len(),
            usize::from(fires),
            "{mode:?} at 1.5 m"
        );
    }
}

#[test]
fn npc_mode_shot_flies_the_scaled_range() {
    // Just inside the scaled reach the shot launches and flies the full 4 m;
    // just outside, nothing launches.
    let mut inside = ModalWorld::new(modal_graph(Some("long"), None), 3.9);
    assert_eq!(flights(&inside.ranges(1)), [4.0]);
    let mut outside = ModalWorld::new(modal_graph(Some("long"), None), 4.1);
    assert!(outside.ranges(1).is_empty());
}

#[test]
fn npc_burst_keeps_its_attacks_mode_to_the_last_shot() {
    let mut world = ModalWorld::new(modal_graph(Some("burst"), None), 3.0);
    assert_eq!(world.tick().len(), 1);
    // Whatever the instance applies next, the live burst keeps its capture.
    world.rifle_mut().applied_mode = Some(NEAR);
    let rest = world.ranges(6);
    assert_eq!(flights(&rest), [4.0, 4.0], "the burst's last two shots");
}

#[test]
fn npc_attacks_in_two_modes_share_one_recovery() {
    // `attack` names no mode and fires the default; `other` fires `long`.
    let mut world = ModalWorld::new(modal_graph(None, Some("long")), 1.5);
    assert_eq!(flights(&world.ranges(1)), [2.0]);
    world.enter("strike_other");
    let mut fired = None;
    for tick in 0..40 {
        if let [projectile] = world.tick()[..] {
            fired = Some((tick, world.projectile(projectile).remaining_range));
            break;
        }
    }
    let (tick, range) = fired.expect("`other` fires within 40 ticks");
    assert_eq!(range, 4.0);
    // The weapon's 300 ms recovery from the first shot holds `other` back:
    // 18 ticks of 1/60 s is 300 ms.
    assert!(
        tick >= 17,
        "`other` waited out the shared recovery: tick {tick}"
    );
    // `other`'s own cooldown, set on its firing tick, is its mode's recovery.
    let cooldown = world.brain().attack_cooldown_remaining_ms["other"];
    assert!(cooldown > 700.0 && cooldown <= 750.0, "{cooldown}");
}

#[test]
fn npc_request_waits_for_the_same_weapons_burst() {
    // `attack` bursts (4 m); `other` fires the default (2 m).
    let mut world = ModalWorld::new(modal_graph(Some("burst"), None), 1.5);
    assert_eq!(world.tick().len(), 1);
    // `other` asks for the weapon mid-burst: it starts nothing, the burst
    // finishes, and `other` fires its own mode after the burst's recovery.
    world.enter("strike_other");
    let after = world.ranges(60);
    assert_eq!(flights(&after), [4.0, 4.0, 2.0], "{after:?}");
    let burst_end = after[1].0;
    let waited = after[2].0 - burst_end;
    assert!(
        waited >= 23,
        "400 ms recovery after the burst: {waited} ticks"
    );
}

#[test]
fn npc_charge_release_reads_the_modes_program() {
    let mut world = ModalWorld::new(modal_graph(Some("charged"), None), 1.5);
    let mut fired = None;
    for tick in 0..12 {
        if let [projectile] = world.tick()[..] {
            fired = Some((tick, projectile));
            break;
        }
    }
    let (tick, projectile) = fired.expect("the charged mode releases");
    // The weapon's own primary is uncharged and would fire on the first tick.
    assert!(tick >= 2, "released at the mode's full charge, tick {tick}");
    let projectile = world.projectile(projectile);
    assert!((projectile.damage - 39.0).abs() <= EPS);
    assert!(projectile.source_action.as_ref().unwrap().charge.is_some());
}

#[test]
fn npc_attack_cools_by_the_modes_recovery() {
    let mut world = ModalWorld::new(modal_graph(Some("long"), None), 1.5);
    assert_eq!(world.tick().len(), 1);
    let cooldown = world.brain().attack_cooldown_remaining_ms["attack"];
    assert!(
        cooldown > 700.0 && cooldown <= 750.0,
        "the `long` mode's 750 ms, not the weapon's 300: {cooldown}"
    );
}

#[test]
fn npc_start_plays_no_cue_and_skips_the_hold() {
    // A two-second switch delay never applies to an NPC: `other` in `long`
    // fires once the shared recovery ends, and no event is a selection cue.
    let mut world = ModalWorld::new(modal_graph(None, Some("long")), 1.5);
    world.descriptors[0].weapon.as_mut().unwrap().mode_switch_ms = 2000;
    assert_eq!(flights(&world.ranges(1)), [2.0]);
    world.enter("strike_other");
    let mut fired = None;
    for tick in 0..40 {
        let result = tick_persistent_enemy_weapon(
            &mut world.registry,
            &mut world.runtime,
            &world.descriptors,
            1,
        );
        assert!(
            result
                .events
                .iter()
                .all(|event| event.address.as_deref() != Some("mode_select")),
            "an NPC start plays no selection cue"
        );
        if !result.projectile_spawns.is_empty() {
            fired = Some(tick);
            break;
        }
    }
    let tick = fired.expect("`other` fires within the shared recovery, not the switch delay");
    assert!(tick < 25, "{tick}");
    assert_eq!(world.rifle_mut().mode_switch_hold_until, None);
}

// N5: an attack in a mode with its own projectile launches that projectile
// with its mode, and surfaces it to the host mirror under the mode's class, so
// observers resolve that mode's projectile, not the weapon's.
#[test]
fn npc_mode_projectile_presents_under_its_modes_class() {
    let mut world = ModalWorld::new(modal_graph(Some("lob"), None), 1.0);
    let weapon = world.descriptors[0].weapon.as_mut().unwrap();
    let mut lob: postretro_foundation::AttackModeDescriptor =
        serde_json::from_value(serde_json::json!({ "name": "lob" })).unwrap();
    let mut projectile = weapon.projectile.clone().unwrap();
    projectile.speed *= 0.5;
    lob.projectile = Some(projectile);
    weapon.modes.push(lob);

    let spawn = (0..40)
        .find_map(|_| {
            tick_persistent_enemy_weapon(
                &mut world.registry,
                &mut world.runtime,
                &world.descriptors,
                1,
            )
            .projectile_spawns
            .pop()
        })
        .expect("the lob attack fires");
    assert_eq!(spawn.descriptor_class, format!("{RIFLE}#lob"));
    assert_eq!(
        world.projectile(spawn.projectile).source_mode.as_deref(),
        Some("lob")
    );

    // The default mode flies the weapon's own projectile, under its own name.
    let mut world = ModalWorld::new(modal_graph(None, None), 1.0);
    let spawn = (0..40)
        .find_map(|_| {
            tick_persistent_enemy_weapon(
                &mut world.registry,
                &mut world.runtime,
                &world.descriptors,
                1,
            )
            .projectile_spawns
            .pop()
        })
        .expect("the default attack fires");
    assert_eq!(spawn.descriptor_class, RIFLE);
    assert_eq!(world.projectile(spawn.projectile).source_mode, None);
}

/// What one of the retired weapon pairs' guns fired, now one modal gun's mode:
/// damage, reach, shot count, spacing between shots and recovery.
struct Today {
    damage: f32,
    reach: f32,
    shots: usize,
    spacing_ms: f32,
    recovery_ms: f32,
}

/// Scaled shots land within f32 rounding of the retired guns' numbers.
const F32_TOLERANCE: f32 = 1.0e-4;

const RIFLE_BURST: Today = Today {
    damage: 6.0,
    reach: 12.0,
    shots: 3,
    spacing_ms: 120.0,
    recovery_ms: 1000.0,
};
const RIFLE_LONG: Today = Today {
    damage: 10.0,
    reach: 20.0,
    shots: 1,
    spacing_ms: 0.0,
    recovery_ms: 750.0,
};
const CANNON_BURST: Today = Today {
    damage: 8.0,
    reach: 14.0,
    shots: 3,
    spacing_ms: 150.0,
    recovery_ms: 1200.0,
};
const CANNON_SHOT: Today = Today {
    damage: 14.0,
    reach: 20.0,
    shots: 1,
    spacing_ms: 0.0,
    recovery_ms: 1500.0,
};

// F1: the limitator, both rifle squads and the arm-cannon mutant each fire one
// modal gun, and each shipped attack, through its mode, fires what the retired
// weapon pair fired: `shoot` and `spray` the burst gun's damage, reach, three
// shots and their spacing, `longshot` the long gun's one shot, each cooling
// down by that gun's recovery. A target 5 m off is inside every mode's reach;
// 40 ticks hold a whole burst and end short of every recovery.
#[test]
fn modal_npc_guns_keep_todays_numbers() {
    use super::attack_turn_ticks::shipped_content::{descriptor, dev_manifest};

    let manifest = dev_manifest();
    let rifle = [
        ("shoot", &RIFLE_BURST),
        ("spray", &RIFLE_BURST),
        ("longshot", &RIFLE_LONG),
    ];
    let cannon = [
        ("shoot", &CANNON_BURST),
        ("spray", &CANNON_BURST),
        ("longshot", &CANNON_SHOT),
    ];
    for (enemy, gun, attacks) in [
        ("limitator", "squad_rifle", rifle),
        ("rifle_trooper", "squad_rifle", rifle),
        ("rifle_warrior", "squad_rifle", rifle),
        ("cannon_brute", "arm_cannon", cannon),
    ] {
        let shipped = descriptor(&manifest, enemy).behavior.as_ref().unwrap();
        assert_eq!(shipped.attack_weapons(), [gun], "{enemy} fires one gun");
        let descriptors = [descriptor(&manifest, gun).clone()];
        for (attack, today) in attacks {
            let label = format!("{enemy} `{attack}`");
            let mode = shipped.attacks[attack].mode.clone();
            assert!(mode.is_some(), "{label} names its mode");
            let mut graph = standing_projectile_attack_graph(gun);
            graph.attacks.get_mut("attack").unwrap().mode = mode;

            let mut registry = EntityRegistry::new();
            let mut runtime = AiRuntime::deciding_every_tick();
            spawn_player(&mut registry, Vec3::new(5.0, 0.0, 0.0));
            let npc = spawn_enemy(
                &mut registry,
                Vec3::ZERO,
                authored_brain(&graph, "strike"),
                50.0,
            );
            let mut shots = Vec::new();
            let mut cooldown = None;
            for tick in 0..40 {
                let result =
                    tick_persistent_enemy_weapon(&mut registry, &mut runtime, &descriptors, 1);
                for spawn in result.projectile_spawns {
                    assert_eq!(spawn.descriptor_class, gun, "{label}");
                    let projectile = registry
                        .get_component::<ProjectileComponent>(spawn.projectile)
                        .unwrap();
                    shots.push((tick, projectile.damage, projectile.remaining_range));
                }
                if cooldown.is_none() && !shots.is_empty() {
                    cooldown = Some(
                        registry
                            .get_component::<BrainComponent>(npc)
                            .unwrap()
                            .attack_cooldown_remaining_ms["attack"],
                    );
                }
            }

            assert_eq!(shots.len(), today.shots, "{label}: {shots:?}");
            assert_eq!(shots[0].0, 0, "{label} fires on its first tick");
            for (_, damage, reach) in &shots {
                assert!(
                    (damage - today.damage).abs() <= F32_TOLERANCE,
                    "{label} deals {}: {damage}",
                    today.damage
                );
                assert!(
                    (reach - today.reach).abs() <= F32_TOLERANCE,
                    "{label} reaches {} m: {reach}",
                    today.reach
                );
            }
            // A wait rounds up to whole 60 Hz ticks.
            let spacing = (today.spacing_ms * 60.0 / 1000.0).ceil() as usize;
            for pair in shots.windows(2) {
                assert_eq!(
                    pair[1].0 - pair[0].0,
                    spacing,
                    "{label}: shots {} ms apart",
                    today.spacing_ms
                );
            }
            let cooldown = cooldown.unwrap();
            assert!(
                cooldown > today.recovery_ms - 20.0 && cooldown <= today.recovery_ms,
                "{label} cools by {} ms: {cooldown}",
                today.recovery_ms
            );
        }
    }
}

// A4: an NPC attack in a mode that sets a damage type deals that type; the
// weapon's own mode deals none.
#[test]
fn npc_attack_mode_deals_its_damage_type() {
    let shock_world = |mode: Option<&str>| {
        let mut world = ModalWorld::new(modal_graph(mode, None), 1.0);
        world.registry.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: Vec::new(),
                damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                    name: "shock".to_string(),
                    matrix: std::collections::BTreeMap::from([(
                        "health".to_string(),
                        postretro_foundation::defense::PoolMultiplier::Scale(1.0),
                    )]),
                }],
                default_damage_type: None,
                statuses: Vec::new(),
            },
        ));
        let weapon = world.descriptors[0].weapon.as_mut().unwrap();
        weapon.modes.push(
            serde_json::from_value(serde_json::json!({
                "name": "zap",
                "damageType": {"kind": "damageType", "name": "shock"},
            }))
            .unwrap(),
        );
        world
    };
    for (mode, expected) in [(Some("zap"), Some(0u16)), (None, None)] {
        let mut world = shock_world(mode);
        let projectile = (0..40)
            .find_map(|_| world.tick().pop())
            .expect("the attack fires");
        assert_eq!(
            world.projectile(projectile).damage_type,
            expected,
            "attack in {mode:?}"
        );
    }
}
