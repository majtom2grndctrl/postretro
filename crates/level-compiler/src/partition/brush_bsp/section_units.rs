// The units the occluder tier's score counts: each brush that occludes alone,
// and each occluding cluster section, one unit each.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::DVec3;

use super::{
    AabbSide, CANDIDATE_ROUTING_EPSILON, aabb_plane_distance_range,
    classify_aabb_for_candidate_routing, count_partition,
};
use crate::map_data::BrushVolume;
use crate::partition::types::Aabb;

/// The occluding sections, indexed for the tier's score. A section counts as
/// one unit, as a wall built from one brush counts, so a plane that cuts a
/// wall built from many brushes pays what it pays to cut that one brush.
pub(super) struct SectionUnits<'a> {
    /// Per section, its in-slab members (`Section::members`).
    members: &'a [&'a [usize]],
    /// Per section, the box holding every member.
    bounds: Vec<Aabb>,
    /// Per brush, the sections it is a member of; most brushes are in none,
    /// and a brush in two sections counts in each.
    of_brush: Vec<Vec<usize>>,
}

impl<'a> SectionUnits<'a> {
    pub(super) fn new(brushes: &[BrushVolume], members: &'a [&'a [usize]]) -> Self {
        let mut of_brush = vec![Vec::new(); brushes.len()];
        let bounds = members
            .iter()
            .enumerate()
            .map(|(section, members)| {
                let mut bounds = Aabb::empty();
                for &brush in *members {
                    of_brush[brush].push(section);
                    bounds.expand_aabb(&brushes[brush].aabb);
                }
                bounds
            })
            .collect();
        Self {
            members,
            bounds,
            of_brush,
        }
    }

    /// The sections with a member among `candidates`, ascending: each counts
    /// in that region, judged on all its members.
    pub(super) fn in_region(&self, candidates: &[usize]) -> Vec<usize> {
        let mut sections: Vec<usize> = candidates
            .iter()
            .flat_map(|&brush| self.of_brush[brush].iter().copied())
            .collect();
        sections.sort_unstable();
        sections.dedup();
        sections
    }

    /// `count_partition` over `alone`, each brush one unit, and over
    /// `sections`, each section one unit: a section spans the plane when a
    /// member spans it or its members lie on both sides, and otherwise counts
    /// on its members' side.
    pub(super) fn count_partition(
        &self,
        brushes: &[BrushVolume],
        alone: &[usize],
        sections: &[usize],
        normal: DVec3,
        distance: f64,
    ) -> (i32, i32, i32) {
        let (mut front, mut back, mut spanning) = count_partition(brushes, alone, normal, distance);
        for &section in sections {
            match self.side(brushes, section, normal, distance) {
                AabbSide::Front => front += 1,
                AabbSide::Back => back += 1,
                AabbSide::Spanning => {
                    front += 1;
                    back += 1;
                    spanning += 1;
                }
            }
        }
        (front, back, spanning)
    }

    /// The side `section` counts on, its members routed as candidate routing
    /// routes a brush.
    fn side(
        &self,
        brushes: &[BrushVolume],
        section: usize,
        normal: DVec3,
        distance: f64,
    ) -> AabbSide {
        // Exact shortcut: a box strictly clear of the routing band on one
        // side routes every member it holds to that side.
        let (min, max) = aabb_plane_distance_range(&self.bounds[section], normal, distance);
        if min > CANDIDATE_ROUTING_EPSILON {
            return AabbSide::Front;
        }
        if max < -CANDIDATE_ROUTING_EPSILON {
            return AabbSide::Back;
        }
        let (mut any_front, mut any_back) = (false, false);
        for &brush in self.members[section] {
            match classify_aabb_for_candidate_routing(&brushes[brush].aabb, normal, distance) {
                AabbSide::Front => any_front = true,
                AabbSide::Back => any_back = true,
                AabbSide::Spanning => return AabbSide::Spanning,
            }
            if any_front && any_back {
                return AabbSide::Spanning;
            }
        }
        if any_back {
            AabbSide::Back
        } else {
            AabbSide::Front
        }
    }
}
