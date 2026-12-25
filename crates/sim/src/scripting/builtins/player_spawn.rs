// Player spawn points: first-player order, joinable spawns, standing position.
// See: context/lib/entity_model.md §7b (Player spawn points)

use glam::Vec3;
use postretro_entities::provenance::parse_bool;
use postretro_foundation::NavAgentParams;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

use super::MapEntity;
use super::data_archetype::{find_descriptor, spawn_origin_shift};
use crate::placement_occupancy::PlacementSite;

/// `player_spawn` key: `1` keeps the spawn for co-op joiners only, so the first
/// player (single player, or a co-op host) never starts there. Default `0`.
pub const COOP_ONLY_KEY: &str = "coop_only";

/// Whether this spawn point is reserved for co-op joiners. A value other than
/// `0`/`1` (or `false`/`true`) counts as `0`;
/// [`warn_malformed_coop_only`] reports it.
pub fn is_coop_only(spawn: &MapEntity) -> bool {
    coop_only_key(spawn).is_ok_and(|coop_only| coop_only)
}

/// The key's value, or the raw text of a malformed one.
fn coop_only_key(spawn: &MapEntity) -> Result<bool, &str> {
    match spawn.key_values.get(COOP_ONLY_KEY) {
        None => Ok(false),
        Some(raw) => parse_bool(raw).ok_or(raw),
    }
}

/// Warn once per spawn whose [`COOP_ONLY_KEY`] is malformed. The install calls
/// this; every reader of the key is silent, so a pose may resolve on any frame.
pub fn warn_malformed_coop_only(spawn_points: &[MapEntity]) {
    for spawn in spawn_points {
        if let Err(raw) = coop_only_key(spawn) {
            log::warn!(
                "[Loader] {origin}: `{COOP_ONLY_KEY}` value `{raw}` is not 0 or 1; treating as 0",
                origin = spawn.diagnostic_origin(),
            );
        }
    }
}

/// `player_spawn` key: the checkpoint whose arrival set this spawn joins.
/// Spawns without it form the level-start set.
pub const CHECKPOINT_KEY: &str = "checkpoint";

fn checkpoint_name(spawn: &MapEntity) -> Option<&str> {
    spawn
        .key_values
        .get(CHECKPOINT_KEY)
        .map(String::as_str)
        .filter(|name| !name.is_empty())
}

fn keys_any(spawn_points: &[MapEntity], checkpoint: &str) -> bool {
    spawn_points
        .iter()
        .any(|spawn| checkpoint_name(spawn) == Some(checkpoint))
}

/// The spawns arrival, respawn and late joiners use: a checkpoint's set when
/// `checkpoint` names one, a level seam's included, else the level-start set of
/// unkeyed spawns. A checkpoint naming no spawn falls back to the level-start
/// set, and a level whose spawns are all keyed starts from all of them.
/// Map order is kept, so the ordinary spawn rules choose within the set.
/// Silent: whoever installs the set reports a fallback once, through
/// [`warn_spawn_set_fallback`].
pub fn active_spawn_set(spawn_points: &[MapEntity], checkpoint: Option<&str>) -> Vec<MapEntity> {
    let named = checkpoint.filter(|name| keys_any(spawn_points, name));
    let set: Vec<MapEntity> = spawn_points
        .iter()
        .filter(|spawn| checkpoint_name(spawn) == named)
        .cloned()
        .collect();
    if set.is_empty() {
        return spawn_points.to_vec();
    }
    set
}

/// Warn for each fallback [`active_spawn_set`] takes for `checkpoint`. A level
/// seam's (`seam`) naming no spawn is no fallback: most seams key no set.
pub fn warn_spawn_set_fallback(spawn_points: &[MapEntity], checkpoint: Option<&str>, seam: bool) {
    let named = checkpoint.filter(|name| keys_any(spawn_points, name));
    if named.is_some() {
        return;
    }
    if let Some(name) = checkpoint
        && !seam
    {
        log::warn!(
            "[Loader] checkpoint `{name}` names no player_spawn; using the level-start spawns"
        );
    }
    if !spawn_points.is_empty()
        && spawn_points
            .iter()
            .all(|spawn| checkpoint_name(spawn).is_some())
    {
        log::warn!(
            "[Loader] every player_spawn carries a `{CHECKPOINT_KEY}` key; the level start uses all of them"
        );
    }
}

/// The order the first player tries spawn points in, each paired with whether
/// it is [`COOP_ONLY_KEY`]: every open spawn in map order, then the co-op-only
/// ones as a fallback.
pub fn first_player_spawn_order(spawn_points: &[MapEntity]) -> Vec<(usize, bool)> {
    let mut order: Vec<(usize, bool)> = spawn_points
        .iter()
        .enumerate()
        .map(|(index, spawn)| (index, is_coop_only(spawn)))
        .collect();
    // Stable: map order holds within the open and the co-op-only spawns.
    order.sort_by_key(|&(_, coop_only)| coop_only);
    order
}

/// The spawn the first player takes, and whether it is co-op only: the first in
/// [`first_player_spawn_order`] whose `entity_class` is registered.
pub fn first_player_spawn(
    spawn_points: &[MapEntity],
    descriptors: &[EntityTypeDescriptor],
) -> Option<(usize, bool)> {
    first_player_spawn_order(spawn_points)
        .into_iter()
        .find(|&(index, _)| spawn_descriptor(&spawn_points[index], descriptors).is_some())
}

/// Where a pawn stands at the first player's spawn, and that spawn's angles:
/// `taken`, the one its pawn took, else the first the order names, so a map
/// whose pawn spawned nothing still has a pose. `None` with no spawn.
pub fn first_spawn_pose(
    spawn_points: &[MapEntity],
    taken: Option<usize>,
    descriptors: &[EntityTypeDescriptor],
    agent_params: Option<NavAgentParams>,
) -> Option<(Vec3, Vec3)> {
    let index = taken.or_else(|| {
        first_player_spawn_order(spawn_points)
            .first()
            .map(|&(index, _)| index)
    })?;
    let spawn = spawn_points.get(index)?;
    Some((
        standing_position(spawn, descriptors, agent_params),
        spawn.angles,
    ))
}

/// The descriptor a spawn's `entity_class` (default `"player"`) names, if it is
/// registered.
pub fn spawn_descriptor<'a>(
    spawn: &MapEntity,
    descriptors: &'a [EntityTypeDescriptor],
) -> Option<&'a EntityTypeDescriptor> {
    let entity_class = spawn
        .key_values
        .get("entity_class")
        .map(String::as_str)
        .unwrap_or("player");
    find_descriptor(descriptors, entity_class)
}

/// The spawns a co-op joiner may be given, in map order: every spawn whose
/// `entity_class` resolves. A spawn that cannot materialize a pawn is never
/// assigned, so a joiner is not closed for the map's authoring mistake.
pub fn joinable_spawns(
    spawn_points: &[MapEntity],
    descriptors: &[EntityTypeDescriptor],
) -> Vec<usize> {
    spawn_points
        .iter()
        .enumerate()
        .filter(|(_, spawn)| spawn_descriptor(spawn, descriptors).is_some())
        .map(|(index, _)| index)
        .collect()
}

/// [`joinable_spawns`] with each spawn's foot anchor and the standing capsule
/// its class arrives with, for the shared placement occupancy rule.
pub fn joinable_sites(
    spawn_points: &[MapEntity],
    descriptors: &[EntityTypeDescriptor],
) -> Vec<PlacementSite> {
    spawn_points
        .iter()
        .enumerate()
        .filter_map(|(map_index, spawn)| {
            let descriptor = spawn_descriptor(spawn, descriptors)?;
            Some(PlacementSite {
                map_index,
                foot_anchor: spawn.origin,
                capsule: descriptor
                    .movement
                    .as_ref()
                    .map(|movement| movement.capsule.clone()),
            })
        })
        .collect()
}

/// Where a pawn spawned at `spawn` stands: its origin plus the
/// [`spawn_origin_shift`] of the descriptor its `entity_class` names. An
/// unregistered class stands at the origin.
pub fn standing_position(
    spawn: &MapEntity,
    descriptors: &[EntityTypeDescriptor],
    agent_params: Option<NavAgentParams>,
) -> Vec3 {
    spawn.origin
        + spawn_descriptor(spawn, descriptors).map_or(Vec3::ZERO, |descriptor| {
            spawn_origin_shift(descriptor, agent_params)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(keys: &[(&str, &str)]) -> MapEntity {
        let mut entity = MapEntity {
            map_ordinal: None,
            classname: "player_spawn".to_string(),
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            key_values: Default::default(),
            tags: Vec::new(),
        };
        for (key, value) in keys {
            entity
                .key_values
                .insert((*key).to_string(), (*value).to_string());
        }
        entity
    }

    #[test]
    fn first_player_skips_coop_only_spawns() {
        let points = [
            spawn(&[(COOP_ONLY_KEY, "1")]),
            spawn(&[]),
            spawn(&[(COOP_ONLY_KEY, "0")]),
        ];
        assert_eq!(
            first_player_spawn_order(&points),
            vec![(1, false), (2, false), (0, true)]
        );
    }

    #[test]
    fn every_spawn_coop_only_falls_back_to_map_order() {
        let points = [
            spawn(&[(COOP_ONLY_KEY, "1")]),
            spawn(&[(COOP_ONLY_KEY, "1")]),
        ];
        assert_eq!(
            first_player_spawn_order(&points),
            vec![(0, true), (1, true)]
        );
    }

    fn names(points: &[MapEntity]) -> Vec<Option<String>> {
        points
            .iter()
            .map(|spawn| spawn.key_values.get(CHECKPOINT_KEY).cloned())
            .collect()
    }

    #[test]
    fn level_start_skips_keyed_spawns_unless_all_keyed() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let points = [
            spawn(&[(CHECKPOINT_KEY, "bridge")]),
            spawn(&[]),
            spawn(&[(CHECKPOINT_KEY, "bridge")]),
            spawn(&[(CHECKPOINT_KEY, "")]),
        ];
        assert_eq!(
            names(&active_spawn_set(&points, None)),
            [None, Some(String::new())]
        );
        assert_eq!(
            names(&active_spawn_set(&points, Some("bridge"))),
            [Some("bridge".into()), Some("bridge".into())]
        );
        warn_spawn_set_fallback(&points, None, false);
        warn_spawn_set_fallback(&points, Some("bridge"), false);
        capture.assert_not_logged(log::Level::Warn, "player_spawn");

        let keyed = [
            spawn(&[(CHECKPOINT_KEY, "a")]),
            spawn(&[(CHECKPOINT_KEY, "b")]),
        ];
        assert_eq!(active_spawn_set(&keyed, None).len(), 2);
        capture.assert_not_logged(log::Level::Warn, "player_spawn");
        warn_spawn_set_fallback(&keyed, None, false);
        capture.assert_logged(
            log::Level::Warn,
            "every player_spawn carries a `checkpoint` key",
        );
    }

    #[test]
    fn fgd_declares_the_checkpoint_key_on_player_spawn() {
        let fgd = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../sdk/TrenchBroom/postretro.fgd"),
        )
        .unwrap();
        let block = fgd
            .split("= player_spawn :")
            .nth(1)
            .and_then(|rest| rest.split("\n]").next())
            .expect("the FGD declares player_spawn");
        assert!(
            block.contains(&format!("{CHECKPOINT_KEY}(string)")),
            "player_spawn lacks `{CHECKPOINT_KEY}`: {block}"
        );
    }

    #[test]
    fn unknown_checkpoint_falls_back_to_level_start_set() {
        let capture = postretro_test_log_capture::LogCapture::start();
        let points = [spawn(&[(CHECKPOINT_KEY, "bridge")]), spawn(&[])];
        assert_eq!(names(&active_spawn_set(&points, Some("vault"))), [None]);
        warn_spawn_set_fallback(&points, Some("vault"), true);
        capture.assert_not_logged(log::Level::Warn, "player_spawn");
        warn_spawn_set_fallback(&points, Some("vault"), false);
        capture.assert_logged(log::Level::Warn, "checkpoint `vault` names no player_spawn");
    }

    #[test]
    fn malformed_coop_only_counts_as_open() {
        assert!(!is_coop_only(&spawn(&[(COOP_ONLY_KEY, "yes")])));
        assert!(is_coop_only(&spawn(&[(COOP_ONLY_KEY, " true ")])));
    }
}
