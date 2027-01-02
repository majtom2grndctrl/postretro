//! What a player's own upgrades set is theirs again after a save: the limits of
//! their counts, their greatest health, and how many weapons they carry.

use postretro_entities::AmmoReserve;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_test_log_capture::LogCapture;

use super::super::item_level_fixture_tests::{health, set_health};
use super::*;

const LEVEL: &[Placed] = &[
    ("belt_upgrade", [-32, 0], &[]),
    ("slug_box", [32, 0], &[]),
    ("cash_stack", [96, 0], &[]),
];

/// A mod whose limits are its players' own, and 64 weapons to carry.
fn upgrades() -> Game {
    let ending = format!(
        r#"
        const own = defineStore("own", {{
          belt: {{ type: "number", default: 0, range: [0, 9], perOwner: true, persist: true, network: "ownerPrivate" }},
        }});
        const slugs = defineResource({{ max: read(own.belt).times(10).plus(50) }});
        const spark = defineResource({{ max: 30, refill: {{ perSecond: 4, delayMs: 500 }} }});
        const beltUpgrade = item("belt_upgrade", [own.belt.amount(1)]);
        const slugBox = item("slug_box", [slugs.amount(100)]);
        const rack = Array.from({{ length: 64 }}, (_, index) => defineEntity({{
          canonicalName: `gun_${{index}}`,
          components: {{
            weapon: {{
              damage: 1, range: 64, resolution: "hitscan", primary: shot,
              ...(index === 0 ? {{ ammo: {{ resource: spark, magazine: 1 }} }} : {{}}),
            }},
          }},
        }}));
        const {{ components, ...plain }} = body([...rack] as never);
        const strong = defineEntity({{
          ...plain,
          components: {{
            ...components,
            health: {{ max: read(own.belt).times(20).plus(100) }},
            inventory: {{ ...components!.inventory, slots: 64 }},
          }},
        }} as never);
        const game = saveMod({{
          {KEEP}, resources: [...resources, slugs, spark], stores: [progress, own],
        }}) as any;
        game.entities = [
          ...game.entities.filter((entity: any) => entity.canonicalName !== "player"),
          beltUpgrade, slugBox, ...rack, strong,
        ];
        export default game;
        "#
    );
    game_ending(&ending, LEVEL)
}

/// A count and its limit.
fn count(playing: &Playing<'_>, resource: &str) -> (u32, u32) {
    let registry = playing.level.ctx.registry.borrow();
    let reserve = registry
        .get_component::<AmmoReserve>(playing.level.pawn)
        .unwrap();
    (
        reserve.available(resource),
        reserve.max_for(resource).unwrap(),
    )
}

fn max_health(playing: &Playing<'_>) -> f32 {
    let registry = playing.level.ctx.registry.borrow();
    let health = registry.get_component::<HealthComponent>(playing.level.pawn);
    health.unwrap().max
}

/// How many weapons the player has, and the slot of the one in hand.
fn armed(playing: &Playing<'_>) -> (usize, usize) {
    let registry = playing.level.ctx.registry.borrow();
    let inventory = registry
        .get_component::<Inventory>(playing.level.pawn)
        .unwrap();
    (
        inventory.wieldables.iter().flatten().count(),
        inventory.active_slot,
    )
}

#[test]
fn raised_limits_unspent_cash_and_sixty_four_weapons_survive_a_save_and_a_level_change() {
    let game = upgrades();
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    assert_eq!(count(&playing, "spark"), (30, 30), "starts full");
    assert_eq!(count(&playing, "slugs"), (0, 50));
    playing.take_at([-32, 0]);
    playing.take_at([32, 0]);
    playing.take_at([96, 0]);
    set_health(&playing.level, 120.0);
    playing.level.select_slot = Some(63);
    playing.run(60);

    let log = LogCapture::start();
    for way_on in ["the same level", "another level", "Continue", "a crash"] {
        match way_on {
            "another level" => playing.go("hall"),
            "Continue" => {
                playing.quit_to_menu();
                playing.resume();
            }
            "a crash" => {
                playing.checkpoint("bridge");
                playing = playing.crash();
                playing.resume();
            }
            _ => {}
        }
        assert_eq!(count(&playing, "slugs"), (60, 60), "{way_on}");
        assert_eq!(playing.cash(), 100, "{way_on}");
        assert_eq!(max_health(&playing), 120.0, "{way_on}");
        assert_eq!(health(&playing.level), 120.0, "{way_on}");
        assert_eq!(armed(&playing), (64, 63), "{way_on}");
    }
    log.assert_not_logged(log::Level::Warn, "lowered");
}

// A mod that since gives less lowers what was saved to it, and says so.
#[test]
fn a_restored_count_over_its_limit_is_lowered_with_a_warning() {
    let source = |max: u32| {
        format!(
            r#"
            const slugs = defineResource({{ max: {max} }});
            const slugBox = item("slug_box", [slugs.amount(100)]);
            const game = saveMod({{ {KEEP}, resources: [...resources, slugs] }}) as any;
            game.entities = [...game.entities, slugBox];
            export default game;
            "#
        )
    };
    let boxes: &'static [Placed] = &[("slug_box", [32, 0], &[])];
    let dir = tempfile::tempdir().unwrap();
    let wide = game_ending(&source(80), boxes);
    let mut playing = wide.begin(dir.path());
    playing.take_at([32, 0]);
    assert_eq!(count(&playing, "slugs"), (80, 80));
    drop(playing.exit());

    let narrow = game_ending(&source(50), boxes);
    let mut playing = narrow.boot(dir.path());
    let log = LogCapture::start();
    playing.resume();
    assert_eq!(count(&playing, "slugs"), (50, 50));
    let lowered = log
        .records()
        .into_iter()
        .filter(|record| record.level == log::Level::Warn && record.message.contains("slugs"));
    assert_eq!(lowered.count(), 1);
}
