// Blocking volumes' share of the level content digest: the shapes that stop players.
// See: context/lib/networking.md §Level identity and level content digest

use postretro_level_format::blocking_volumes::BlockingVolumeRecord;

use super::hash_brushes;
use crate::content_hash::{hash_len, hash_str};

/// Clients predict against the volumes that stop players, so those shapes are
/// hashed, in map order. A level with none writes nothing and keeps the digest
/// it had before volumes existed; the tag keeps these bytes apart from any
/// other optional fold at the end of the recipe.
pub(super) fn hash_player_stopping_volumes(
    hasher: &mut blake3::Hasher,
    volumes: &[BlockingVolumeRecord],
) {
    let stopping = volumes
        .iter()
        .filter(|volume| volume.blocks.stops_players());
    let count = stopping.clone().count();
    if count == 0 {
        return;
    }
    hash_str(hasher, "blocking-volumes");
    hash_len(hasher, count);
    for volume in stopping {
        let BlockingVolumeRecord {
            // Skipped: every volume here stops players, and only the host moves
            // NPCs, so whether one stops them too changes no prediction.
            blocks: _,
            brushes,
        } = volume;
        hash_brushes(hasher, brushes);
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use postretro_level_format::blocking_volumes::BlockedBodies;
    use postretro_level_loader::KinematicGeometry;

    use super::super::level_content_digest;
    use super::super::tests::single_cell_world;
    use super::*;
    use crate::collision::test_volumes::{box_brush, volume, volume_box};

    fn digest(volumes: Vec<BlockingVolumeRecord>) -> [u8; 32] {
        let geometry = KinematicGeometry::default();
        let mut world = single_cell_world(geometry.clone());
        world.blocking_volumes = volumes;
        level_content_digest(&geometry, &world)
    }

    /// A unit cube with its low corner at `x`.
    fn cube(blocks: BlockedBodies, x: f32) -> BlockingVolumeRecord {
        volume_box(blocks, Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0))
    }

    const PLAYERS: BlockedBodies = BlockedBodies::PLAYERS;
    const NPCS: BlockedBodies = BlockedBodies::NPCS;
    const EVERYONE: BlockedBodies = BlockedBodies::EVERYONE;

    #[test]
    fn level_content_digest_is_unchanged_when_no_volume_stops_players() {
        let written = |volumes: &[BlockingVolumeRecord]| {
            let mut hasher = blake3::Hasher::new();
            hash_player_stopping_volumes(&mut hasher, volumes);
            hasher.finalize() != blake3::Hasher::new().finalize()
        };
        assert!(!written(&[]), "a level without volumes adds no byte");
        assert!(!written(&[cube(NPCS, 0.0), cube(NPCS, 4.0)]));
        assert!(written(&[cube(PLAYERS, 0.0)]));

        assert_eq!(digest(Vec::new()), digest(vec![cube(NPCS, 0.0)]));
        assert_eq!(
            digest(vec![cube(NPCS, 0.0)]),
            digest(vec![cube(NPCS, 4.0), cube(NPCS, 8.0)])
        );
    }

    #[test]
    fn level_content_digest_changes_with_the_shape_of_a_volume_that_stops_players() {
        let base = || vec![cube(PLAYERS, 0.0), cube(EVERYONE, 4.0)];
        let unchanged = digest(base());
        assert_eq!(unchanged, digest(base()));

        type Edit = fn(&mut Vec<BlockingVolumeRecord>);
        let edits: [(&str, Edit); 9] = [
            ("bounds min", |v| v[1].brushes[0].aabb_min[1] = -1.0),
            ("bounds max", |v| v[1].brushes[0].aabb_max[2] = 3.0),
            ("plane normal", |v| {
                v[1].brushes[0].planes[0].normal = [0.6, 0.8, 0.0]
            }),
            ("plane distance", |v| {
                v[1].brushes[0].planes[2].distance = 0.5
            }),
            ("plane count", |v| {
                let extra = v[1].brushes[0].planes[0];
                v[1].brushes[0].planes.push(extra);
            }),
            ("brush count", |v| {
                let extra = v[1].brushes[0].clone();
                v[1].brushes.push(extra);
            }),
            ("an added volume", |v| v.push(cube(PLAYERS, 8.0))),
            ("a removed volume", |v| {
                v.pop();
            }),
            ("map order", |v| v.swap(0, 1)),
        ];
        for (what, edit) in edits {
            let mut volumes = base();
            edit(&mut volumes);
            assert_ne!(unchanged, digest(volumes), "{what}");
        }
    }

    #[test]
    fn level_content_digest_follows_whether_a_volume_stops_players_and_nothing_else_it_stops() {
        assert_eq!(
            digest(vec![cube(EVERYONE, 0.0)]),
            digest(vec![cube(PLAYERS, 0.0)]),
            "only the host moves NPCs"
        );
        for blocks in [EVERYONE, PLAYERS] {
            assert_ne!(
                digest(vec![cube(blocks, 0.0)]),
                digest(vec![cube(NPCS, 0.0)]),
                "{blocks:?} against NPCs alone"
            );
        }
        assert_eq!(
            digest(vec![
                cube(PLAYERS, 0.0),
                cube(NPCS, 2.0),
                cube(PLAYERS, 4.0)
            ]),
            digest(vec![cube(PLAYERS, 0.0), cube(PLAYERS, 4.0)]),
            "an NPC volume among the others changes nothing"
        );
    }

    #[test]
    fn level_content_digest_tells_one_volume_of_two_brushes_from_two_volumes() {
        let brush = |x: f32| box_brush(Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0));
        assert_ne!(
            digest(vec![volume(PLAYERS, vec![brush(0.0), brush(4.0)])]),
            digest(vec![cube(PLAYERS, 0.0), cube(PLAYERS, 4.0)]),
        );
    }
}
