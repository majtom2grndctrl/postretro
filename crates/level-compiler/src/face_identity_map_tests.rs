// Stable face identity and canonical corner order from `.map` text, through
// the real parser: side, plane-point and brush reorders, an unrelated brush
// added earlier, and geometry and texture edits. Bin-only: the parser and
// the partition live in the `prl-build` target.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{BTreeMap, HashSet};

use crate::geometry::identity_tests::{emitted_corners, one_leaf};
use crate::geometry::{GeometryResult, StableFaceId, extract_geometry};
use crate::map_format::MapFormat;
use crate::pipeline::runtime_cells::{OccluderPartition, RuntimeCells, ShippedCells};

/// One brush side as `.map` text: three plane points and a texture. The
/// points are wound so the plane faces out of the brush.
#[derive(Clone)]
struct Side {
    points: [[i32; 3]; 3],
    texture: String,
}

impl Side {
    fn line(&self) -> String {
        let [a, b, c] = self.points.map(|[x, y, z]| format!("( {x} {y} {z} )"));
        format!("{a} {b} {c} {} 0 0 0 1 1", self.texture)
    }

    /// The same plane, its points rotated: the order an editor may re-save.
    fn rotated(&self) -> Self {
        let [a, b, c] = self.points;
        Self {
            points: [b, c, a],
            texture: self.texture.clone(),
        }
    }
}

/// An axis-aligned box brush over map units `min..max`, sides in the order
/// −x, +x, −y, +y, −z, +z.
fn box_sides(min: [i32; 3], max: [i32; 3], texture: &str) -> Vec<Side> {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let t = texture.to_string();
    let side = |points| Side {
        points,
        texture: t.clone(),
    };
    vec![
        side([[x0, 0, 0], [x0, 1, 0], [x0, 0, 1]]),
        side([[x1, 0, 0], [x1, 0, 1], [x1, 1, 0]]),
        side([[0, y0, 0], [0, y0, 1], [1, y0, 0]]),
        side([[0, y1, 0], [1, y1, 0], [0, y1, 1]]),
        side([[0, 0, z0], [1, 0, z0], [0, 1, z0]]),
        side([[0, 0, z1], [0, 1, z1], [1, 0, z1]]),
    ]
}

fn brush_text(sides: &[Side]) -> String {
    let lines: Vec<String> = sides.iter().map(Side::line).collect();
    format!("{{\n{}\n}}", lines.join("\n"))
}

/// A sealed room, interior map units −128..128 × −128..128 × 0..128, with a
/// pillar and a crate standing on its floor.
fn room() -> Vec<Vec<Side>> {
    vec![
        box_sides([-144, -144, -16], [144, 144, 0], "floor"),
        box_sides([-144, -144, 128], [144, 144, 144], "ceiling"),
        box_sides([-144, -144, 0], [-128, 144, 128], "wall"),
        box_sides([128, -144, 0], [144, 144, 128], "wall"),
        box_sides([-128, -144, 0], [128, -128, 128], "wall"),
        box_sides([-128, 128, 0], [128, 144, 128], "wall"),
        box_sides([-16, -16, 0], [16, 16, 96], "pillar"),
        box_sides([48, 48, 0], [80, 80, 32], "crate"),
    ]
}

fn map_text(brushes: &[Vec<Side>]) -> String {
    let brushes: Vec<String> = brushes.iter().map(|sides| brush_text(sides)).collect();
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{}\n}}\n",
        brushes.join("\n")
    )
}

fn parse(brushes: &[Vec<Side>]) -> crate::map_data::MapData {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "postretro-face-identity-{}-{id}.map",
        std::process::id()
    ));
    std::fs::write(&path, map_text(brushes)).expect("write fixture map");
    let map = crate::parse::parse_map_file(&path, MapFormat::IdTech2);
    let _ = std::fs::remove_file(&path);
    map.unwrap_or_else(|error| panic!("parse fixture map: {error:#}"))
}

/// The geometry the pipeline extracts from `brushes`, through the real
/// parser and partition.
fn extract(brushes: &[Vec<Side>]) -> GeometryResult {
    extract_with_splits(brushes).0
}

/// [`extract`], with the full tree's splits: every node's plane, children
/// and parent, then every leaf's bounds, solidity and defining planes, each
/// printed exactly (`Debug` round-trips an `f64` and keeps a zero's sign).
/// Leaves' face lists are left out: they index faces in emission order.
fn extract_with_splits(brushes: &[Vec<Side>]) -> (GeometryResult, Vec<String>) {
    let map = parse(brushes);
    let ShippedCells {
        partition: OccluderPartition { result, .. },
        runtime: RuntimeCells { cells, .. },
        ..
    } = ShippedCells::build(&map.brush_volumes, &map.kinematic_movers).expect("partition");
    let nodes = result.tree.nodes.iter().map(|node| {
        format!(
            "{:?}",
            (
                node.plane_normal.to_array(),
                node.plane_distance,
                &node.front,
                &node.back,
                node.parent
            )
        )
    });
    let leaves = result.tree.leaves.iter().map(|leaf| {
        format!(
            "{:?}",
            (
                leaf.bounds.min.to_array(),
                leaf.bounds.max.to_array(),
                leaf.is_solid,
                &leaf.defining_planes
            )
        )
    });
    let splits = nodes.chain(leaves).collect();
    (
        extract_geometry(&result.faces, &cells.tree, &cells.exterior_cells),
        splits,
    )
}

/// The geometry `brushes` extract to with every side whole in one open
/// leaf: the real parser and side projection, with no BSP to move a split,
/// so identity is tested apart from the partition.
fn extract_unsplit(brushes: &[Vec<Side>]) -> GeometryResult {
    let map = parse(brushes);
    let mut tree = one_leaf(Vec::new());
    let faces = crate::partition::extract_faces(&mut tree, &map.brush_volumes).faces;
    extract_geometry(&faces, &tree, &HashSet::new())
}

/// Every face by its id: its emitted corners and texture name.
fn faces_by_id(geo: &GeometryResult) -> BTreeMap<StableFaceId, (Vec<[f32; 3]>, String)> {
    let by_id: BTreeMap<_, _> = (0..geo.geometry.faces.len())
        .map(|face| {
            let texture = &geo.texture_names.names[geo.geometry.faces[face].texture_index as usize];
            (
                geo.face_id(face),
                (emitted_corners(geo, face), texture.clone()),
            )
        })
        .collect();
    assert_eq!(
        by_id.len(),
        geo.geometry.faces.len(),
        "every face has its own id"
    );
    by_id
}

fn ids_with_texture(geo: &GeometryResult, texture: &str) -> HashSet<StableFaceId> {
    faces_by_id(geo)
        .into_iter()
        .filter(|(_, (_, name))| name == texture)
        .map(|(id, _)| id)
        .collect()
}

// L6: a re-save that writes each brush's sides in another order and each
// plane's points rotated keeps every face's id and emits the same corners in
// the same order, where it moves no BSP split.
#[test]
fn face_ids_and_corners_survive_side_and_plane_point_reorder() {
    let original = room();
    let resaved: Vec<Vec<Side>> = original
        .iter()
        .map(|sides| sides.iter().rev().map(Side::rotated).collect())
        .collect();

    let before = faces_by_id(&extract_unsplit(&original));
    assert_eq!(before.len(), 6 * original.len());
    assert_eq!(faces_by_id(&extract_unsplit(&resaved)), before);
}

// Rotating every plane's points moves no split in the real partition, and
// a clip landing on −0.0 instead of 0.0 changes no corner: every face keeps
// its id and corners.
#[test]
fn face_ids_survive_plane_point_rotation_through_the_partition() {
    let original = room();
    let rotated: Vec<Vec<Side>> = original
        .iter()
        .map(|sides| sides.iter().map(Side::rotated).collect())
        .collect();
    assert_eq!(
        faces_by_id(&extract(&rotated)),
        faces_by_id(&extract(&original))
    );
}

// L6 through the real partition: a re-save that writes each brush's sides
// in reverse, rotates each plane's points, writes the brushes in reverse, or
// does all three, moves no split, bit for bit, and keeps every face's id and
// corners. The splitter breaks score ties on the plane itself, never on
// brush or side order; this room's symmetric brushes tie on balance, and
// side order alone once re-cut 29 of its 38 faces.
#[test]
fn a_resave_reordering_sides_plane_points_and_brushes_moves_no_split() {
    let original = room();
    let sides_reversed = |brushes: &[Vec<Side>]| -> Vec<Vec<Side>> {
        brushes
            .iter()
            .map(|sides| sides.iter().rev().cloned().collect())
            .collect()
    };
    let points_rotated = |brushes: &[Vec<Side>]| -> Vec<Vec<Side>> {
        brushes
            .iter()
            .map(|sides| sides.iter().map(Side::rotated).collect())
            .collect()
    };
    let brushes_reversed =
        |brushes: &[Vec<Side>]| -> Vec<Vec<Side>> { brushes.iter().rev().cloned().collect() };

    let (before, before_splits) = extract_with_splits(&original);
    let before = faces_by_id(&before);
    assert!(before_splits.len() > 1, "the room splits");
    for (case, resaved) in [
        ("sides reversed", sides_reversed(&original)),
        ("plane points rotated", points_rotated(&original)),
        ("brushes reversed", brushes_reversed(&original)),
        (
            "all three",
            brushes_reversed(&points_rotated(&sides_reversed(&original))),
        ),
    ] {
        let (after, after_splits) = extract_with_splits(&resaved);
        assert_eq!(after_splits, before_splits, "{case}: every split kept");
        assert_eq!(faces_by_id(&after), before, "{case}: every face kept");
    }
}

// W2: brushes written in another order, or an unrelated brush added earlier
// in file order, renumber faces; every face keeps its id and corners.
#[test]
fn face_ids_survive_brush_reorder_and_an_unrelated_brush_added_earlier() {
    let original = room();
    let before = faces_by_id(&extract_unsplit(&original));

    let mut reversed = original.clone();
    reversed.reverse();
    assert_eq!(faces_by_id(&extract_unsplit(&reversed)), before);

    let mut added = original.clone();
    added.insert(0, box_sides([-112, 96, 0], [-96, 112, 16], "stool"));
    let after = extract_unsplit(&added);
    let after_faces = faces_by_id(&after);
    assert_eq!(after_faces.len(), before.len() + 6);
    for (id, face) in &before {
        assert_eq!(after_faces.get(id), Some(face), "{} face kept", face.1);
    }
}

// A real geometric change, and a texture change, give the faces they touch
// new ids and leave every other face's.
#[test]
fn face_ids_change_with_geometry_and_with_texture() {
    let original = room();
    let before = extract_unsplit(&original);
    let pillar_before = ids_with_texture(&before, "pillar");

    let mut moved = original.clone();
    moved[6] = box_sides([-16, -16, 0], [16, 16, 97], "pillar");
    let after_move = extract_unsplit(&moved);
    // Raising the top moves the top and the four sides; the bottom, its own
    // side's polygon and corners unchanged, keeps its id.
    let pillar_after = ids_with_texture(&after_move, "pillar");
    assert_eq!(pillar_after.len(), 6);
    assert_eq!(pillar_after.intersection(&pillar_before).count(), 1);
    assert_eq!(
        ids_with_texture(&after_move, "crate"),
        ids_with_texture(&before, "crate")
    );

    let mut retextured = original.clone();
    retextured[6] = box_sides([-16, -16, 0], [16, 16, 96], "pillar_rusty");
    let after_texture = extract_unsplit(&retextured);
    let rusty = ids_with_texture(&after_texture, "pillar_rusty");
    assert_eq!(rusty.len(), pillar_before.len());
    assert!(rusty.is_disjoint(&pillar_before));
    // Only the texture part moved: seeds, which read the geometry part,
    // stay.
    let geometry = |ids: &HashSet<StableFaceId>| -> HashSet<u128> {
        ids.iter().map(|id| id.geometry).collect()
    };
    assert_eq!(geometry(&rusty), geometry(&pillar_before));
    assert_eq!(
        ids_with_texture(&after_texture, "crate"),
        ids_with_texture(&before, "crate")
    );
}

/// A side through `a`, `b` and `c`, its points wound so the plane faces
/// away from `inside`.
fn side_facing_out([a, b, c]: [[i32; 3]; 3], inside: [i32; 3], texture: &str) -> Side {
    let sub = |p: [i32; 3], q: [i32; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let (u, v) = (sub(c, a), sub(b, a));
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let w = sub(inside, a);
    let points = if n[0] * w[0] + n[1] * w[1] + n[2] * w[2] < 0 {
        [a, b, c]
    } else {
        [a, c, b]
    };
    Side {
        points,
        texture: texture.to_string(),
    }
}

/// A pyramid on the room floor over `base` (four corners, wound either
/// way), apex `apex`: four planes meet at the apex.
fn pyramid(base: [[i32; 2]; 4], apex: [i32; 3]) -> Vec<Side> {
    let corner = |[x, y]: [i32; 2]| [x, y, 0];
    let inside = [
        (base.iter().map(|p| p[0]).sum::<i32>() + apex[0]) / 5,
        (base.iter().map(|p| p[1]).sum::<i32>() + apex[1]) / 5,
        apex[2] / 5,
    ];
    let mut sides = vec![side_facing_out(
        [corner(base[0]), corner(base[1]), corner(base[2])],
        inside,
        "pyramid",
    )];
    for i in 0..4 {
        sides.push(side_facing_out(
            [corner(base[i]), corner(base[(i + 1) % 4]), apex],
            inside,
            "pyramid",
        ));
    }
    sides
}

/// An eight-sided cone on the room floor about `(cx, cy)`, radius about
/// 40 u, apex at height `h`: eight planes meet at the apex.
fn cone(cx: i32, cy: i32, h: i32) -> Vec<Side> {
    let rim: Vec<[i32; 3]> = [
        (40, 0),
        (28, 28),
        (0, 40),
        (-28, 28),
        (-40, 0),
        (-28, -28),
        (0, -40),
        (28, -28),
    ]
    .iter()
    .map(|&(x, y)| [cx + x, cy + y, 0])
    .collect();
    let inside = [cx, cy, h / 4];
    let mut sides = vec![side_facing_out([rim[0], rim[2], rim[4]], inside, "cone")];
    for i in 0..8 {
        sides.push(side_facing_out(
            [rim[i], rim[(i + 1) % 8], [cx, cy, h]],
            inside,
            "cone",
        ));
    }
    sides
}

/// A hip roof on the room floor over x `x0..x1`, y `y0..y1`, its ridge at
/// height `h` from `x0 + inset` to `x1 - inset` along the middle of y.
fn hip_roof([x0, y0]: [i32; 2], [x1, y1]: [i32; 2], inset: i32, h: i32) -> Vec<Side> {
    let ym = (y0 + y1) / 2;
    let (r0, r1) = ([x0 + inset, ym, h], [x1 - inset, ym, h]);
    let b = [[x0, y0, 0], [x1, y0, 0], [x1, y1, 0], [x0, y1, 0]];
    let inside = [(x0 + x1) / 2, ym, h / 4];
    vec![
        side_facing_out([b[0], b[1], b[2]], inside, "roof"),
        side_facing_out([b[0], b[1], r1], inside, "roof"),
        side_facing_out([b[2], b[3], r0], inside, "roof"),
        side_facing_out([b[1], b[2], r1], inside, "roof"),
        side_facing_out([b[3], b[0], r0], inside, "roof"),
    ]
}

/// A box on the room floor at `origin`, turned about z so its edges run
/// along (29, 17) and (-17, 29): every side non-axial but top and bottom,
/// every corner meeting three planes.
fn turned_box(origin: [i32; 2], h: i32) -> Vec<Side> {
    let [ox, oy] = origin;
    let at = |s: i32, t: i32, z: i32| [ox + 29 * s - 17 * t, oy + 17 * s + 29 * t, z];
    let inside = [ox + 6, oy + 23, h / 2];
    let texture = "turned";
    vec![
        side_facing_out([at(0, 0, 0), at(0, 1, 0), at(0, 0, 1)], inside, texture),
        side_facing_out([at(1, 0, 0), at(1, 1, 0), at(1, 0, 1)], inside, texture),
        side_facing_out([at(0, 0, 0), at(1, 0, 0), at(0, 0, 1)], inside, texture),
        side_facing_out([at(0, 1, 0), at(1, 1, 0), at(0, 1, 1)], inside, texture),
        side_facing_out([[0, 0, 0], [1, 0, 0], [0, 1, 0]], inside, texture),
        side_facing_out([[0, 0, h], [1, 0, h], [0, 1, h]], inside, texture),
    ]
}

/// The sealed room with a pyramid, a cone, a hip roof and a turned box on
/// its floor, clear of the pillar and the crate. Off-centre, uneven
/// coordinates put the apexes' parser corners off the `f32` grid.
fn room_with_slopes() -> Vec<Vec<Side>> {
    let mut brushes = room();
    brushes.push(pyramid(
        [[-101, -99], [-53, -101], [-51, -52], [-99, -51]],
        [-73, -77, 71],
    ));
    brushes.push(cone(71, -69, 97));
    brushes.push(hip_roof([-111, 41], [-31, 89], 21, 33));
    brushes.push(turned_box([61, -9], 41));
    brushes
}

fn sides_reversed(brushes: &[Vec<Side>]) -> Vec<Vec<Side>> {
    brushes
        .iter()
        .map(|sides| sides.iter().rev().cloned().collect())
        .collect()
}

fn plane_points_rotated(brushes: &[Vec<Side>]) -> Vec<Vec<Side>> {
    brushes
        .iter()
        .map(|sides| sides.iter().map(Side::rotated).collect())
        .collect()
}

/// Every brush's side polygons as identity reads them, each brush's as a
/// sorted set, in brush order.
fn side_digests(brushes: &[Vec<Side>]) -> Vec<Vec<u128>> {
    parse(brushes)
        .brush_volumes
        .iter()
        .map(|brush| {
            let mut digests: Vec<u128> = brush
                .sides
                .iter()
                .map(|side| crate::geometry::SourceSideDigest::of_polygon(&side.vertices).0)
                .collect();
            digests.sort_unstable();
            digests
        })
        .collect()
}

// L6 for sloped brushes: a pyramid and a cone, whose apexes meet four and
// eight planes, and a hip roof and a turned box, whose sides are
// non-axial. A re-save writing their sides in reverse, rotating their plane
// points, or both, keeps every side polygon's digest, every split bit for
// bit, and every face's id and corners.
#[test]
fn sloped_brushes_keep_their_side_polygons_splits_and_faces_across_resaves() {
    let original = room_with_slopes();
    let digests = side_digests(&original);
    let (before, before_splits) = extract_with_splits(&original);
    let before = faces_by_id(&before);
    for (case, resaved) in [
        ("sides reversed", sides_reversed(&original)),
        ("plane points rotated", plane_points_rotated(&original)),
        ("both", plane_points_rotated(&sides_reversed(&original))),
        (
            "points rotated twice",
            plane_points_rotated(&plane_points_rotated(&original)),
        ),
    ] {
        assert_eq!(
            side_digests(&resaved),
            digests,
            "{case}: every side polygon kept"
        );
        let (after, after_splits) = extract_with_splits(&resaved);
        assert_eq!(after_splits, before_splits, "{case}: every split kept");
        assert_eq!(faces_by_id(&after), before, "{case}: every face kept");
    }
}

// The parser emits an apex where n planes meet once per pair of the other
// planes. After the weld each apex is one corner: every slope of the
// pyramid and the cone is a triangle.
#[test]
fn an_apex_where_many_planes_meet_is_one_corner_of_each_side() {
    let map = parse(&room_with_slopes());
    let corner_counts = |first_side_texture: &str| -> Vec<usize> {
        map.brush_volumes
            .iter()
            .find(|brush| {
                brush
                    .sides
                    .iter()
                    .all(|side| side.texture == first_side_texture)
            })
            .unwrap_or_else(|| panic!("a {first_side_texture} brush"))
            .sides
            .iter()
            .map(|side| side.vertices.len())
            .collect()
    };
    let mut pyramid = corner_counts("pyramid");
    pyramid.sort_unstable();
    assert_eq!(pyramid, [3, 3, 3, 3, 4]);
    let mut cone = corner_counts("cone");
    cone.sort_unstable();
    assert_eq!(cone, [3, 3, 3, 3, 3, 3, 3, 3, 8]);
}
