// Blocking-volume diagnostic overlay: each volume's real edges as debug lines, coloured by whom it
// stops. Gated on `dev-tools`.
// See: context/lib/rendering_pipeline.md §12 · context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_physics::environment_volumes::convex_leaf;

use crate::render::{BLOCKS_EVERYONE_COLOR, BLOCKS_NPCS_COLOR, BLOCKS_PLAYERS_COLOR, Renderer};

/// How far inside each face the outline is drawn, in metres. A volume usually
/// lies flush with a drawn wall or floor, where an edge on the face itself
/// would flicker against it.
const INSET: f32 = 0.01;

/// Two corners closer than this, in metres, are one corner that its faces
/// rounded apart. Well above that rounding, well below an outline's width.
const SAME_CORNER: f32 = 0.001;

#[derive(Debug, Clone, Copy, PartialEq)]
struct OutlineSegment {
    start: Vec3,
    end: Vec3,
    color: [u8; 4],
}

/// The loaded level's outlines, built the first frame they show and kept until
/// [`Self::clear`]: clipping every brush is work for once a level, not a frame.
#[derive(Debug, Default)]
pub(crate) struct BlockingVolumeOutlines(Option<Vec<OutlineSegment>>);

impl BlockingVolumeOutlines {
    /// Forget the level they were built from.
    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    /// What to draw this frame. While the overlay is off, nothing is built.
    fn shown(&mut self, enabled: bool, volumes: &[BlockingVolumeRecord]) -> &[OutlineSegment] {
        if !enabled {
            return &[];
        }
        self.0.get_or_insert_with(|| outline(volumes))
    }
}

/// Emit one frame of blocking-volume outlines, depth-tested like the navmesh
/// overlay. A box is 12 segments, so 2,000 of them take a tenth of the
/// debug-line buffer, which drops and warns past its own cap.
pub(crate) fn emit(
    renderer: &mut Renderer,
    volumes: &[BlockingVolumeRecord],
    outlines: &mut BlockingVolumeOutlines,
) {
    let enabled = renderer.blocking_volume_overlay_enabled();
    for segment in outlines.shown(enabled, volumes) {
        renderer.push_debug_line(segment.start, segment.end, segment.color);
    }
}

fn outline(volumes: &[BlockingVolumeRecord]) -> Vec<OutlineSegment> {
    volumes
        .iter()
        .flat_map(|volume| {
            let color = color_of(volume.blocks);
            volume
                .brushes
                .iter()
                .flat_map(brush_edges)
                .map(move |(start, end)| OutlineSegment { start, end, color })
        })
        .collect()
}

fn color_of(blocks: BlockedBodies) -> [u8; 4] {
    match (blocks.stops_players(), blocks.stops_npcs()) {
        (true, false) => BLOCKS_PLAYERS_COLOR,
        (false, true) => BLOCKS_NPCS_COLOR,
        // The format refuses a volume that stops nobody.
        _ => BLOCKS_EVERYONE_COLOR,
    }
}

/// Each edge of the solid once, though two faces share it.
fn brush_edges(brush: &EnvironmentBrush) -> Vec<(Vec3, Vec3)> {
    let mut edges: Vec<(Vec3, Vec3)> = Vec::new();
    for face in inset_faces(brush) {
        for (corner, &start) in face.iter().enumerate() {
            let end = face[(corner + 1) % face.len()];
            let drawn = edges.iter().any(|&(a, b)| {
                (same_corner(a, start) && same_corner(b, end))
                    || (same_corner(a, end) && same_corner(b, start))
            });
            if !drawn && !same_corner(start, end) {
                edges.push((start, end));
            }
        }
    }
    edges
}

/// The brush's faces drawn in by [`INSET`], or where they stand when that
/// leaves nothing of a brush thinner than twice that.
fn inset_faces(brush: &EnvironmentBrush) -> Vec<Vec<Vec3>> {
    let whole = convex_leaf(brush);
    let mut inset = whole.clone();
    for plane in &mut inset.planes {
        plane.distance -= INSET;
    }
    let faces = inset.faces();
    if faces.len() < 4 {
        whole.faces()
    } else {
        faces
    }
}

fn same_corner(a: Vec3, b: Vec3) -> bool {
    a.distance_squared(b) < SAME_CORNER * SAME_CORNER
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::test_volumes::{box_brush, volume, volume_box};
    use crate::startup::lifecycle::tests::test_app;
    use postretro_level_format::environment_volumes::EnvironmentPlane;

    /// A 2 m cube cut corner to corner: a triangle's prism along Z.
    fn wedge_brush() -> EnvironmentBrush {
        let mut wedge = box_brush(Vec3::ZERO, Vec3::splat(2.0));
        let slope = Vec3::new(1.0, 1.0, 0.0).normalize();
        wedge.planes.push(EnvironmentPlane {
            normal: slope.to_array(),
            distance: slope.dot(Vec3::X * 2.0),
        });
        wedge
    }

    fn corners(edges: &[(Vec3, Vec3)]) -> Vec<Vec3> {
        let mut corners: Vec<Vec3> = Vec::new();
        for corner in edges.iter().flat_map(|&(start, end)| [start, end]) {
            if !corners.iter().any(|&seen| same_corner(seen, corner)) {
                corners.push(corner);
            }
        }
        corners
    }

    #[test]
    fn a_box_is_outlined_by_its_twelve_edges_just_inside_its_faces() {
        let (min, max) = (Vec3::new(-1.0, 0.0, 3.0), Vec3::new(4.0, 2.5, 3.5));

        let edges = brush_edges(&box_brush(min, max));

        assert_eq!(edges.len(), 12);
        let corners = corners(&edges);
        assert_eq!(corners.len(), 8);
        for corner in corners {
            let to_face = (corner - min).min(max - corner);
            assert!(
                (to_face - Vec3::splat(INSET)).abs().max_element() < SAME_CORNER,
                "{corner} should sit {INSET} m inside three faces, is {to_face} from them"
            );
        }
    }

    #[test]
    fn a_wedge_is_outlined_along_its_slope_and_not_along_its_bounds() {
        let wedge = wedge_brush();

        let edges = brush_edges(&wedge);

        assert_eq!(edges.len(), 9, "a triangle's prism has nine edges");
        assert_eq!(corners(&edges).len(), 6);
        assert!(
            corners(&edges)
                .iter()
                .all(|corner| corner.x + corner.y < 2.0),
            "no corner of the cube it was cut from is left past the slope"
        );
        assert_eq!(
            brush_edges(&box_brush(Vec3::ZERO, Vec3::splat(2.0))).len(),
            12,
            "the uncut cube is the control"
        );
    }

    #[test]
    fn a_brush_too_thin_to_draw_inside_is_outlined_on_its_faces() {
        let edges = brush_edges(&box_brush(Vec3::ZERO, Vec3::new(2.0, 2.0, INSET)));

        assert_eq!(edges.len(), 12);
        assert_eq!(corners(&edges).len(), 8);
    }

    #[test]
    fn a_volume_of_two_brushes_outlines_both() {
        let near = box_brush(Vec3::ZERO, Vec3::ONE);
        let far = box_brush(Vec3::X, Vec3::new(2.0, 1.0, 1.0));

        let one = outline(&[volume(BlockedBodies::EVERYONE, vec![near.clone()])]);
        let both = outline(&[volume(BlockedBodies::EVERYONE, vec![near, far])]);

        assert_eq!(one.len(), 12);
        assert_eq!(both.len(), 24);
    }

    #[test]
    fn each_kind_of_volume_has_a_colour_of_its_own() {
        let colors = [
            (BlockedBodies::EVERYONE, BLOCKS_EVERYONE_COLOR),
            (BlockedBodies::PLAYERS, BLOCKS_PLAYERS_COLOR),
            (BlockedBodies::NPCS, BLOCKS_NPCS_COLOR),
        ];
        for (blocks, color) in colors {
            let segments = outline(&[volume_box(blocks, Vec3::ZERO, Vec3::ONE)]);
            assert_eq!(segments.len(), 12);
            assert!(
                segments.iter().all(|segment| segment.color == color),
                "{blocks:?} should be drawn in {color:?}"
            );
        }
        assert_ne!(BLOCKS_EVERYONE_COLOR, BLOCKS_PLAYERS_COLOR);
        assert_ne!(BLOCKS_PLAYERS_COLOR, BLOCKS_NPCS_COLOR);
        assert_ne!(BLOCKS_NPCS_COLOR, BLOCKS_EVERYONE_COLOR);
    }

    #[test]
    fn nothing_is_built_or_drawn_while_the_overlay_is_off() {
        let volumes = [volume_box(BlockedBodies::NPCS, Vec3::ZERO, Vec3::ONE)];
        let mut outlines = BlockingVolumeOutlines::default();

        assert!(outlines.shown(false, &volumes).is_empty());
        assert!(outlines.0.is_none(), "off costs no clipping");

        assert_eq!(outlines.shown(true, &volumes).len(), 12);
        assert!(outlines.shown(false, &volumes).is_empty());
    }

    #[test]
    fn unloading_a_level_forgets_its_outlines() {
        let first = [volume_box(BlockedBodies::NPCS, Vec3::ZERO, Vec3::ONE)];
        let next = [volume(
            BlockedBodies::PLAYERS,
            vec![
                box_brush(Vec3::ZERO, Vec3::ONE),
                box_brush(Vec3::X * 4.0, Vec3::X * 5.0 + Vec3::Y + Vec3::Z),
            ],
        )];
        let mut app = test_app();
        assert_eq!(app.blocking_volume_outlines.shown(true, &first).len(), 12);
        assert_eq!(
            app.blocking_volume_outlines.shown(true, &next).len(),
            12,
            "kept, not rebuilt, within a level"
        );

        app.unload_level();

        assert_eq!(app.blocking_volume_outlines.shown(true, &next).len(), 24);
    }
}
