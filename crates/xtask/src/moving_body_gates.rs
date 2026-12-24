// Repository grep gate for blocking volumes: the code in `BODY_SOURCES`, which
// moves a body or tests where one may stand, asks only queries that name the body
// (`CollisionWorld::walls`, `CombinedCollisionWorld`), because the shared shot
// and sight queries see no volume. Run by preflight's `cargo test`, beside the
// other surface gates.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/movement.md §1

use crate::mover_shot_gates::{production_text, sources};
use crate::surface_gates::{line_of, relative, workspace_root};

const BODY_SOURCES: &[&str] = &[
    "crates/physics/src/collision/carry.rs",
    "crates/physics/src/movement",
    "crates/physics/src/kinematic_mover",
    "crates/physics/src/kinematic_mover.rs",
    "crates/sim/src/agent_steering",
    "crates/sim/src/agent_steering.rs",
    "crates/netcode/src/prediction.rs",
    "crates/netcode/src/reconcile.rs",
];

/// Shared queries that meet drawn walls and movers alone, and the parts of a
/// `CollisionWorld` a query could be rebuilt from.
const DRAWN_ONLY: &[&str] = &[
    "cast_ray",
    "cast_ray_parry",
    "cast_ray_combined",
    "cast_ray_combined_parry",
    "cast_sphere_exact",
    "cast_sphere_exact_parry",
    "cast_sphere_exact_combined",
    "line_of_sight",
    "line_of_sight_combined",
    "static_world.mesh",
    "solid_cells",
];

/// Byte offsets where `text` names `query` other than as a method call:
/// `collision.cast_ray(` is the body-aware one.
fn uses(text: &str, query: &str) -> Vec<usize> {
    text.match_indices(query)
        .filter(|(at, _)| {
            let before = text[..*at].chars().next_back();
            let after = text[at + query.len()..].chars().next();
            let in_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            !in_word(before) && !in_word(after) && (before != Some('.') || query == "solid_cells")
        })
        .map(|(at, _)| at)
        .collect()
}

fn without_comments(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn code_that_moves_a_body_asks_only_queries_that_name_it() {
    let root = workspace_root();
    let mut hits = Vec::new();
    let mut read = 0;
    for path in sources(&root, BODY_SOURCES) {
        let Some(text) = production_text(&path) else {
            continue;
        };
        read += 1;
        let text = without_comments(&text);
        for query in DRAWN_ONLY {
            for at in uses(&text, query) {
                hits.push(format!(
                    "{}:{}: {query}",
                    relative(&root, &path),
                    line_of(&text, at)
                ));
            }
        }
    }
    assert!(read > 20, "the gate read only {read} files");
    assert!(
        hits.is_empty(),
        "these queries let a body through a blocking volume:\n{}",
        hits.join("\n")
    );
}

#[test]
fn the_gate_tells_a_shared_query_from_a_body_aware_one() {
    let shared = "use crate::collision::cast_ray;\nlet hit = cast_ray(world, at, dir, 1.0);";
    assert_eq!(uses(shared, "cast_ray").len(), 2);
    let aware = "collision.cast_ray(at, dir, 1.0);\ncollision\n    .cast_ray(at, dir, 1.0);";
    assert!(uses(aware, "cast_ray").is_empty());
    assert_eq!(
        uses("world.solid_cells.contains(at)", "solid_cells").len(),
        1
    );
}
