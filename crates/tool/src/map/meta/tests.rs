//! Region membership by positive volume, locks, and regions as objects.
//!
//! See: context/lib/testing_guide.md

use crate::map::index::Index;
use crate::map::test_maps::{entity, map, parse, plain, planes_brush, worldspawn};
use crate::map::view::ObjectId;

fn region(
    number: usize,
    name: Option<&str>,
    extra: &[(&str, &str)],
    min: [f64; 3],
    max: [f64; 3],
) -> String {
    let mut keys = vec![("classname", "map_region")];
    if let Some(name) = name {
        keys.push(("name", name));
    }
    keys.extend_from_slice(extra);
    entity(number, &keys, &[plain(min, max)])
}

fn light(number: usize, origin: &str, extra: &[(&str, &str)]) -> String {
    let mut keys = vec![("classname", "light"), ("origin", origin)];
    keys.extend_from_slice(extra);
    entity(number, &keys, &[])
}

/// Everything in region `region`, in object order.
fn members(index: &Index<'_>, region: usize) -> Vec<ObjectId> {
    index
        .objects()
        .filter(|&object| index.meta.regions_of(&index.view, object).contains(&region))
        .collect()
}

fn entity_of(index: &Index<'_>, source: usize) -> ObjectId {
    ObjectId::Entity(
        index
            .view
            .entities
            .iter()
            .position(|entity| entity.source == source)
            .expect("an entity"),
    )
}

fn brushes_of(index: &Index<'_>, source: usize) -> Vec<ObjectId> {
    (0..index.view.brushes.len())
        .filter(|&brush| index.view.brushes[brush].source.0 == source)
        .map(ObjectId::Brush)
        .collect()
}

#[test]
fn region_membership_uses_solids_not_bounds() {
    // A prism whose solid lies where x + y >= 160, inside a 40..120 box.
    let diagonal = planes_brush(
        &[
            ([1.0, 0.0, 0.0], [120.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 120.0, 0.0]),
            ([-1.0, -1.0, 0.0], [120.0, 40.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 64.0]),
        ],
        "wall",
    );
    let document = parse(&map(&[
        worldspawn(&[diagonal]),
        region(1, Some("hall"), &[], [0.0; 3], [64.0; 3]),
        light(2, "64 32 32", &[]),
    ]));
    let index = Index::build(&document);
    let brush = &index.view.brushes[0];
    assert!(
        brush.bounds.min.x < 64.0 && brush.bounds.min.y < 64.0,
        "its bounds reach the region"
    );
    assert_eq!(members(&index, 0), [entity_of(&index, 2)]);
}

#[test]
fn object_in_overlapping_and_nested_regions_lists_both() {
    let document = parse(&map(&[
        worldspawn(&[plain([40.0; 3], [56.0; 3])]),
        region(1, Some("a"), &[], [0.0; 3], [64.0; 3]),
        region(2, Some("b"), &[], [32.0; 3], [96.0; 3]),
        region(3, Some("outer"), &[], [300.0; 3], [500.0; 3]),
        region(4, Some("inner"), &[], [350.0; 3], [450.0; 3]),
        light(5, "400 400 400", &[]),
    ]));
    let index = Index::build(&document);
    assert_eq!(
        index.meta.regions_of(&index.view, ObjectId::Brush(0)),
        [0, 1]
    );
    assert_eq!(
        index.meta.regions_of(&index.view, entity_of(&index, 5)),
        [2, 3]
    );
    // Regions nest and overlap, but none is in itself.
    assert_eq!(
        index.meta.regions_of(&index.view, entity_of(&index, 1)),
        [1]
    );
    assert_eq!(
        index.meta.regions_of(&index.view, entity_of(&index, 4)),
        [2]
    );
    for (region, object) in [(0, 1), (1, 2), (2, 3), (3, 4)] {
        assert!(!members(&index, region).contains(&entity_of(&index, object)));
    }
}

#[test]
fn region_faces_and_no_solid_brush() {
    let flat = planes_brush(
        &[
            ([0.0, 0.0, 1.0], [0.0, 0.0, 8.0]),
            ([0.0, 0.0, -1.0], [0.0, 0.0, 8.0]),
            ([1.0, 0.0, 0.0], [32.0, 0.0, 8.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 8.0]),
            ([0.0, 1.0, 0.0], [0.0, 32.0, 8.0]),
            ([0.0, -1.0, 0.0], [0.0, 0.0, 8.0]),
        ],
        "wall",
    );
    let document = parse(&map(&[
        worldspawn(&[plain([8.0; 3], [24.0; 3]), flat]),
        region(1, Some("hall"), &[], [0.0; 3], [64.0; 3]),
    ]));
    let index = Index::build(&document);
    let inside = members(&index, 0);
    assert!(inside.contains(&ObjectId::Brush(0)));
    for face in index.view.brushes[0].faces.clone() {
        assert!(inside.contains(&ObjectId::Face(face)));
    }
    assert!(index.view.brushes[1].hull.is_none());
    assert!(!inside.contains(&ObjectId::Brush(1)));
}

#[test]
fn unnamed_region_counts_and_prints_geometric() {
    let document = parse(&map(&[
        worldspawn(&[plain([8.0; 3], [24.0; 3])]),
        region(1, None, &[("locked", "1")], [0.0; 3], [64.0; 3]),
    ]));
    let index = Index::build(&document);
    assert_eq!(index.meta.regions[0].name, None);
    assert_eq!(
        members(&index, 0),
        [
            ObjectId::Brush(0),
            ObjectId::Face(0),
            ObjectId::Face(1),
            ObjectId::Face(2),
            ObjectId::Face(3),
            ObjectId::Face(4),
            ObjectId::Face(5)
        ]
    );
    assert_eq!(
        index.descriptor(ObjectId::Entity(0)),
        "map_region[0,0,0..64,64,64]"
    );
}

#[test]
fn region_lock_reported() {
    let document = parse(&map(&[
        worldspawn(&[]),
        region(1, Some("mine"), &[("locked", "1")], [0.0; 3], [64.0; 3]),
        region(2, Some("open"), &[("locked", "0")], [100.0; 3], [164.0; 3]),
        region(3, Some("plain"), &[], [200.0; 3], [264.0; 3]),
        region(4, Some("yard"), &[], [300.0; 3], [364.0; 3]),
        region(5, Some("yard"), &[("locked", "1")], [400.0; 3], [464.0; 3]),
    ]));
    let index = Index::build(&document);
    let locked: Vec<bool> = index
        .meta
        .regions
        .iter()
        .map(|region| region.locked)
        .collect();
    assert_eq!(locked, [true, false, false, true]);
    assert_eq!(index.meta.regions[3].object, ObjectId::Region(3));
}

/// Research pin R-8 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn region_membership_excludes_partial_and_edge_contact_brushes() {
    let document = parse(&map(&[
        worldspawn(&[
            plain([64.0, 64.0, 0.0], [128.0, 128.0, 64.0]),
            plain([64.0; 3], [128.0; 3]),
            plain([64.0, 0.0, 0.0], [128.0, 64.0, 64.0]),
        ]),
        region(1, Some("hall"), &[], [0.0; 3], [64.0; 3]),
        entity(
            2,
            &[("classname", "trigger_volume")],
            &[plain([8.0; 3], [24.0; 3]), plain([200.0; 3], [216.0; 3])],
        ),
    ]));
    let index = Index::build(&document);
    let inside = members(&index, 0);
    // Edge, vertex and face contact are not overlap.
    for brush in 0..3 {
        assert!(!inside.contains(&ObjectId::Brush(brush)), "brush {brush}");
    }
    let trigger = brushes_of(&index, 2);
    assert!(inside.contains(&entity_of(&index, 2)));
    assert!(inside.contains(&trigger[0]));
    assert!(!inside.contains(&trigger[1]));
}

/// A room 0..256 square, 128 high, walls 16 thick; a pillar inside; far
/// walls outside. `wall_keys` places the room's walls.
fn room(wall_keys: &[(&str, &str)], extra: Vec<String>) -> String {
    let walls = vec![
        plain([0.0, 0.0, 0.0], [16.0, 256.0, 128.0]),
        plain([240.0, 0.0, 0.0], [256.0, 256.0, 128.0]),
        plain([16.0, 0.0, 0.0], [240.0, 16.0, 128.0]),
        plain([16.0, 240.0, 0.0], [240.0, 256.0, 128.0]),
    ];
    let mut entities = Vec::new();
    if wall_keys.is_empty() {
        let mut world = walls;
        world.push(plain([120.0, 120.0, 0.0], [136.0, 136.0, 128.0]));
        world.push(plain([1000.0, 0.0, 0.0], [1016.0, 256.0, 128.0]));
        entities.push(worldspawn(&world));
    } else {
        entities.push(worldspawn(&[
            plain([120.0, 120.0, 0.0], [136.0, 136.0, 128.0]),
            plain([2000.0, 0.0, 0.0], [2016.0, 256.0, 128.0]),
        ]));
        let mut keys = vec![("classname", "func_group")];
        keys.extend_from_slice(wall_keys);
        let mut layer_walls = walls;
        layer_walls.push(plain([1000.0, 0.0, 0.0], [1016.0, 256.0, 128.0]));
        entities.push(entity(1, &keys, &layer_walls));
    }
    entities.push(region(
        5,
        Some("hall"),
        &[],
        [-8.0, -8.0, -8.0],
        [264.0, 264.0, 136.0],
    ));
    entities.extend(extra);
    map(&entities)
}

/// Research pin R-21 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn region_members_include_group_contents_and_exclude_worldspawn_and_group() {
    let group = entity(
        2,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "lamps"),
            ("_tb_id", "9"),
        ],
        &[],
    );
    let document = parse(&room(
        &[],
        vec![
            group,
            light(3, "64 64 64", &[("_tb_group", "9")]),
            light(4, "192 64 64", &[("_tb_group", "9")]),
        ],
    ));
    let index = Index::build(&document);
    let inside = members(&index, 0);
    for brush in 0..5 {
        assert!(inside.contains(&ObjectId::Brush(brush)), "brush {brush}");
    }
    assert!(!inside.contains(&ObjectId::Brush(5)));
    assert!(inside.contains(&entity_of(&index, 3)) && inside.contains(&entity_of(&index, 4)));
    assert!(!inside.contains(&ObjectId::Worldspawn));
    assert!(!inside.contains(&ObjectId::Group(0)));
}

/// Research pin R-36 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn region_members_include_brushes_owned_by_layers_and_groups() {
    let group = entity(
        2,
        &[
            ("classname", "func_group"),
            ("_tb_type", "_tb_group"),
            ("_tb_name", "crates"),
            ("_tb_id", "9"),
        ],
        &[plain([32.0; 3], [48.0; 3]), plain([64.0; 3], [80.0; 3])],
    );
    let document = parse(&room(
        &[
            ("_tb_type", "_tb_layer"),
            ("_tb_name", "walls"),
            ("_tb_id", "3"),
        ],
        vec![group],
    ));
    let index = Index::build(&document);
    let inside = members(&index, 0);
    let layer_walls = brushes_of(&index, 1);
    for wall in &layer_walls[..4] {
        assert!(inside.contains(wall));
    }
    assert!(!inside.contains(&layer_walls[4]));
    let crates = brushes_of(&index, 3);
    assert_eq!(crates.len(), 2);
    for crate_brush in crates {
        assert!(inside.contains(&crate_brush));
    }
    for container in [
        ObjectId::Layer(1),
        ObjectId::Group(0),
        ObjectId::Layer(0),
        ObjectId::Worldspawn,
    ] {
        assert!(!inside.contains(&container), "{container:?}");
    }
}
