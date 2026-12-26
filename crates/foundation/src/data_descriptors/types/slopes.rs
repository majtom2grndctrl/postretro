//! How steep a character climbs, and what happens past that: the `slopes`
//! block that players and NPCs share.
//! See: context/lib/movement.md §2 (Slopes).

use serde::{Deserialize, Serialize};

use crate::data_descriptors::DescriptorError;

/// Slack on every slope comparison, degrees, so a face built at exactly a limit
/// counts as within it on every heading. A contact normal is an f32 vector,
/// scaled to unit length, so its `y` can read a few representable steps low.
/// That is worth under 0.001° on a steep face, and up to 0.04° near level,
/// where the cosine is flat: a `climbAngle` of 0 must still stand on a floor.
/// No author can see an angle this small.
pub const SLOPE_TOLERANCE_DEG: f32 = 0.05;

/// The angle from level, degrees, of a surface whose unit normal has this `y`:
/// 0 for a floor, 90 for a wall.
pub fn slope_deg(normal_y: f32) -> f32 {
    normal_y.clamp(-1.0, 1.0).acos().to_degrees()
}

/// One point of a [`SlopeParams::falloff`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SlopeFalloffPoint {
    /// Degrees steeper than the climb angle.
    pub degrees_past: f32,
    /// Share of full speed kept uphill there, in `[-1, 1]`. `0` stands but
    /// cannot climb; below `0` the character slips downhill at that share of
    /// its walk speed.
    pub speed_scale: f32,
}

/// A character's climbing: full speed up to `climb_angle`, then `falloff`,
/// linear between its points. Past the last point a surface is not floor and
/// gravity slides the character down it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlopeParams {
    /// Steepest slope, degrees, climbed at full speed.
    pub climb_angle: f32,
    /// What happens past `climb_angle`. Never empty once validated; the first
    /// point is `0` degrees past at full speed, and degrees strictly increase.
    pub falloff: Vec<SlopeFalloffPoint>,
}

impl Default for SlopeParams {
    /// Full speed to 50°, standing still at 69°, slipping by 70°.
    fn default() -> Self {
        Self {
            climb_angle: Self::DEFAULT_CLIMB_ANGLE,
            falloff: [(0.0, 1.0), (19.0, 0.0), (20.0, -0.1)]
                .map(|(degrees_past, speed_scale)| SlopeFalloffPoint {
                    degrees_past,
                    speed_scale,
                })
                .to_vec(),
        }
    }
}

impl SlopeParams {
    pub const DEFAULT_CLIMB_ANGLE: f32 = 50.0;
    /// Steepest angle, degrees, at which footing may end.
    pub const MAX_FOOTING_DEG: f32 = 80.0;

    /// Full speed up to `degrees`, and no footing past it.
    pub fn footing_only(degrees: f32) -> Self {
        Self {
            climb_angle: degrees,
            falloff: vec![SlopeFalloffPoint {
                degrees_past: 0.0,
                speed_scale: 1.0,
            }],
        }
    }

    /// Steepest angle, degrees, that is still floor for this character.
    pub fn footing_deg(&self) -> f32 {
        self.climb_angle + self.falloff.last().map_or(0.0, |point| point.degrees_past)
    }

    /// The least upward `y` a unit surface normal may have for the surface to
    /// be floor. A face built at exactly [`Self::footing_deg`] passes on every
    /// heading ([`SLOPE_TOLERANCE_DEG`]).
    pub fn cos_footing(&self) -> f32 {
        (self.footing_deg() + SLOPE_TOLERANCE_DEG)
            .to_radians()
            .cos()
    }

    /// Share of full speed kept uphill on a slope of `angle_deg`: 1 up to and
    /// at the climb angle ([`SLOPE_TOLERANCE_DEG`]), then linear between the
    /// falloff's points. The last point's scale holds from there on, where only
    /// a face within the tolerance of the footing is still floor.
    pub fn speed_scale(&self, angle_deg: f32) -> f32 {
        let past = angle_deg - self.climb_angle;
        if past <= SLOPE_TOLERANCE_DEG {
            return 1.0;
        }
        for pair in self.falloff.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            if past < to.degrees_past {
                let along = (past - from.degrees_past) / (to.degrees_past - from.degrees_past);
                return from.speed_scale + (to.speed_scale - from.speed_scale) * along;
            }
        }
        self.falloff.last().map_or(1.0, |point| point.speed_scale)
    }

    /// [`Self::speed_scale`] where this character gains ground uphill, and
    /// `None` where it cannot: no footing, or a scale of 0 or less, within
    /// [`SLOPE_TOLERANCE_DEG`]. A slope that only rounding makes climbable keeps
    /// a share of speed no body gets anywhere on.
    pub fn climbing_scale(&self, angle_deg: f32) -> Option<f32> {
        if angle_deg > self.footing_deg() + SLOPE_TOLERANCE_DEG {
            return None;
        }
        let scale = self.speed_scale(angle_deg);
        let climbs = scale >= 1.0
            || (scale > 0.0 && self.speed_scale(angle_deg + SLOPE_TOLERANCE_DEG) > 0.0);
        climbs.then_some(scale)
    }

    /// Whether this character gains ground up everything from level to
    /// `angle_deg`: a falloff may dip to 0 and recover, so the steepest alone
    /// does not say.
    pub fn climbs_all_to(&self, angle_deg: f32) -> bool {
        let past = angle_deg + SLOPE_TOLERANCE_DEG - self.climb_angle;
        self.climbing_scale(angle_deg).is_some()
            && self
                .falloff
                .iter()
                .filter(|point| {
                    point.degrees_past > SLOPE_TOLERANCE_DEG && point.degrees_past < past
                })
                .all(|point| point.speed_scale > 0.0)
    }

    /// Steepest angle, degrees, this character gains any ground up.
    /// [`Self::climbing_scale`] is `None` for everything steeper, and for a
    /// falloff that dips to 0 and recovers, for some of what is not.
    pub fn steepest_climb_deg(&self) -> f32 {
        let climbs = |point: &SlopeFalloffPoint| point.speed_scale > 0.0;
        let Some(last) = self.falloff.iter().rposition(climbs) else {
            return self.climb_angle + SLOPE_TOLERANCE_DEG;
        };
        let from = self.falloff[last];
        let Some(to) = self.falloff.get(last + 1) else {
            return self.footing_deg() + SLOPE_TOLERANCE_DEG;
        };
        let drop = from.speed_scale - to.speed_scale;
        let zero =
            from.degrees_past + (to.degrees_past - from.degrees_past) * from.speed_scale / drop;
        self.climb_angle + zero.max(SLOPE_TOLERANCE_DEG)
    }

    /// Steepest angle, degrees, below which nothing slows this character: the
    /// climb angle, or further while the falloff's points stay at full speed.
    pub fn full_speed_deg(&self) -> f32 {
        let past = self
            .falloff
            .iter()
            .take_while(|point| point.speed_scale >= 1.0)
            .last()
            .map_or(0.0, |point| point.degrees_past);
        self.climb_angle + past
    }

    /// The fastest slip, as a share of walk speed: 0 for a character that never
    /// slips.
    pub fn steepest_slip(&self) -> f32 {
        self.falloff
            .iter()
            .fold(0.0, |slip, point| slip.max(-point.speed_scale))
    }

    /// Build from what a script authored, an omitted entry taking its default.
    /// Every rejection names the entry, and the falloff point counted from 0,
    /// as `movement.slopes.falloff[2].degreesPast`. Shared by the QuickJS and
    /// Luau parsers.
    pub fn validated(
        climb_angle: Option<f32>,
        falloff: Option<Vec<SlopeFalloffPoint>>,
    ) -> Result<Self, DescriptorError> {
        const CLIMB_ANGLE: &str = "movement.slopes.climbAngle";
        let default_falloff = falloff.is_none();
        let default = Self::default();
        let slopes = Self {
            climb_angle: climb_angle.unwrap_or(default.climb_angle),
            falloff: falloff.unwrap_or(default.falloff),
        };
        crate::data_descriptors::validate_non_negative_finite(slopes.climb_angle, CLIMB_ANGLE)?;
        validate_falloff(&slopes.falloff)?;

        let footing = slopes.footing_deg();
        let limit = Self::MAX_FOOTING_DEG;
        if footing > limit + SLOPE_TOLERANCE_DEG {
            let climb = slopes.climb_angle;
            let last = slopes.falloff.len() - 1;
            let past = slopes.falloff[last].degrees_past;
            return Err(invalid(if default_falloff {
                format!(
                    "`{CLIMB_ANGLE}` {climb} ends footing at {footing}°, and it must end at {limit}° or less: the default `falloff` ends {past}° past `climbAngle`; lower it, or author a `falloff` that ends sooner"
                )
            } else {
                format!(
                    "`{FALLOFF}[{last}].degreesPast` {past} past `{CLIMB_ANGLE}` {climb} ends footing at {footing}°, and it must end at {limit}° or less"
                )
            }));
        }
        Ok(slopes)
    }
}

const FALLOFF: &str = "movement.slopes.falloff";

fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

fn validate_falloff(falloff: &[SlopeFalloffPoint]) -> Result<(), DescriptorError> {
    if falloff.is_empty() {
        return Err(invalid(format!(
            "`{FALLOFF}` must have at least one point; the first is `degreesPast` 0 at `speedScale` 1"
        )));
    }
    let mut previous: Option<f32> = None;
    for (index, point) in falloff.iter().enumerate() {
        let SlopeFalloffPoint {
            degrees_past,
            speed_scale,
        } = *point;
        let degrees_path = format!("{FALLOFF}[{index}].degreesPast");
        let scale_path = format!("{FALLOFF}[{index}].speedScale");
        if !degrees_past.is_finite() {
            return Err(invalid(format!(
                "`{degrees_path}` must be finite, got {degrees_past}"
            )));
        }
        crate::data_descriptors::validate_in_range_finite(speed_scale, -1.0, 1.0, &scale_path)?;
        match previous {
            None if degrees_past != 0.0 => {
                return Err(invalid(format!(
                    "`{degrees_path}` must be 0, got {degrees_past}: the first point is the climb angle itself"
                )));
            }
            None if speed_scale != 1.0 => {
                return Err(invalid(format!(
                    "`{scale_path}` must be 1, got {speed_scale}: the climb angle is climbed at full speed"
                )));
            }
            Some(previous) if degrees_past <= previous => {
                return Err(invalid(format!(
                    "`{degrees_path}` must be more than the point before it, got {degrees_past} after {previous}"
                )));
            }
            _ => {}
        }
        previous = Some(degrees_past);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};

    const EPSILON: f32 = 1.0e-4;

    fn points(list: &[(f32, f32)]) -> Vec<SlopeFalloffPoint> {
        list.iter()
            .map(|&(degrees_past, speed_scale)| SlopeFalloffPoint {
                degrees_past,
                speed_scale,
            })
            .collect()
    }

    fn assert_near(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() < EPSILON,
            "{what}: {actual}, expected {expected}"
        );
    }

    /// The normal of a ramp face at `degrees`, turned to `heading`, from corners
    /// rounded to f32 far from the world origin.
    fn ramp_normal(degrees: f32, heading: f32) -> Vec3 {
        let turn = Quat::from_rotation_y(heading.to_radians());
        let origin = Vec3::new(213.7, 5.0, -148.3);
        let rise = degrees.to_radians().tan();
        let corner = |x: f32, along: f32| origin + turn * Vec3::new(x, along * rise, -along);
        let (a, b, c) = (corner(0.0, 0.0), corner(3.0, 0.0), corner(0.0, 2.0));
        (b - a).cross(c - a).normalize()
    }

    // Routes ask these once in place of the whole curve, so the first must never
    // fall short of what the curve allows, nor the second pass what it refuses.
    #[test]
    fn the_steepest_climb_and_what_lies_under_it_follow_the_curve() {
        let curves: [(f32, &[(f32, f32)]); 6] = [
            (50.0, &[(0.0, 1.0), (19.0, 0.0), (20.0, -0.1)]),
            (50.0, &[(0.0, 1.0)]),
            (35.0, &[(0.0, 1.0), (10.0, 0.4)]),
            (50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]),
            (40.0, &[(0.0, 1.0), (10.0, 0.5), (20.0, -0.5)]),
            // Slips, then grips again.
            (30.0, &[(0.0, 1.0), (5.0, -0.2), (10.0, 0.3), (15.0, 0.0)]),
        ];
        for (climb_angle, falloff) in curves {
            let slopes = SlopeParams::validated(Some(climb_angle), Some(points(falloff))).unwrap();
            let limit = slopes.steepest_climb_deg();
            let steepest = (0..9000)
                .map(|hundredths| hundredths as f32 / 100.0)
                .filter(|&deg| slopes.climbing_scale(deg).is_some())
                .fold(0.0, f32::max);
            assert!(
                steepest <= limit && limit < steepest + 0.1,
                "{falloff:?} past {climb_angle}: climbs {steepest}, limit {limit}"
            );
            let mut all = true;
            for deg in (0..90).map(|deg| deg as f32) {
                all &= slopes.climbing_scale(deg).is_some();
                assert_eq!(slopes.climbs_all_to(deg), all, "{falloff:?} to {deg}");
            }
        }
    }

    // Regression: a ramp a hair gentler than the angle climbing ends at was
    // climbable, at a thousandth of a run.
    #[test]
    fn a_slope_within_the_tolerance_of_standing_still_is_not_climbed() {
        let slopes = SlopeParams::default();
        let ramp = 216.0_f32.atan2(83.0).to_degrees();
        assert!(ramp < 69.0 && slopes.speed_scale(ramp) > 0.0, "{ramp} deg");
        assert_eq!(slopes.climbing_scale(ramp), None);
        assert!(!slopes.climbs_all_to(ramp));
        assert!(slopes.climbing_scale(68.5).is_some());

        // Neither a full-speed limit nor the last footing is cut short.
        let sheer = SlopeParams::validated(Some(40.0), Some(points(&[(0.0, 1.0), (0.1, -1.0)])));
        assert_eq!(sheer.unwrap().climbing_scale(40.0), Some(1.0));
        let slowed = SlopeParams::validated(Some(35.0), Some(points(&[(0.0, 1.0), (10.0, 0.4)])));
        assert!(slowed.unwrap().climbing_scale(45.0).is_some());
    }

    #[test]
    fn the_default_curve_is_full_speed_to_50_stands_at_69_and_slips_by_70() {
        let slopes = SlopeParams::default();
        for (angle, scale) in [
            (0.0, 1.0),
            (50.0, 1.0),
            (59.5, 0.5),
            (69.0, 0.0),
            (69.5, -0.05),
            (70.0, -0.1),
        ] {
            assert_near(slopes.speed_scale(angle), scale, &format!("{angle} deg"));
        }
        assert_near(slopes.footing_deg(), 70.0, "footing");
        assert_near(slopes.full_speed_deg(), 50.0, "full speed");
        assert_eq!(SlopeParams::validated(None, None).unwrap(), slopes);
    }

    #[test]
    fn a_face_built_at_a_limit_is_within_it_on_every_heading() {
        for degrees in [35.0, 50.0, 70.0, 80.0] {
            let slopes = SlopeParams::footing_only(degrees);
            for heading in 0..360 {
                let at = ramp_normal(degrees, heading as f32).y;
                assert!(
                    at >= slopes.cos_footing() && slopes.speed_scale(slope_deg(at)) == 1.0,
                    "{degrees} deg ramp at heading {heading}: y {at}"
                );
                let past = ramp_normal(degrees + 0.1, heading as f32).y;
                assert!(past < slopes.cos_footing(), "{degrees} deg, {heading}");
            }
        }
    }

    // Near level the cosine is so flat that a floor's normal, a few steps short
    // of 1, reads as a slope.
    #[test]
    fn a_character_that_climbs_nothing_still_stands_on_a_level_floor() {
        let slopes = SlopeParams::footing_only(0.0);
        let floor = 1.0 - 4.0 * (f32::EPSILON / 2.0);
        assert!(floor >= slopes.cos_footing());
        assert!(slopes.speed_scale(slope_deg(floor)) == 1.0);
        assert!(ramp_normal(1.0, 30.0).y < slopes.cos_footing());
    }

    #[test]
    fn an_authored_curve_interpolates_and_full_speed_reaches_its_last_full_point() {
        let slopes = SlopeParams::validated(
            Some(0.0),
            Some(points(&[
                (0.0, 1.0),
                (45.0, 0.6),
                (69.0, 0.0),
                (70.0, -0.1),
            ])),
        )
        .unwrap();
        assert_near(slopes.speed_scale(22.5), 0.8, "22.5 deg");
        assert_near(slopes.full_speed_deg(), 0.0, "slows from level");

        let plateau = SlopeParams::validated(
            Some(40.0),
            Some(points(&[(0.0, 1.0), (10.0, 1.0), (20.0, 0.5), (30.0, 1.0)])),
        )
        .unwrap();
        assert_near(plateau.speed_scale(45.0), 1.0, "on the plateau");
        assert_near(plateau.full_speed_deg(), 50.0, "end of the plateau");
        assert_near(plateau.footing_deg(), 70.0, "footing");
    }

    #[test]
    fn a_lower_climb_angle_moves_the_whole_default_curve() {
        let slopes = SlopeParams::validated(Some(35.0), None).unwrap();
        assert_near(slopes.speed_scale(35.0), 1.0, "35 deg");
        assert_near(slopes.speed_scale(54.0), 0.0, "54 deg");
        assert_near(slopes.footing_deg(), 55.0, "footing");
    }

    #[test]
    fn footing_may_end_at_the_limit_and_no_further() {
        SlopeParams::validated(Some(60.0), None).expect("80 degrees is allowed");
        // Not exactly 80 as f32.
        SlopeParams::validated(Some(35.7), Some(points(&[(0.0, 1.0), (44.3, 0.0)])))
            .expect("rounding is no rejection");
        let reason = SlopeParams::validated(Some(65.0), None)
            .unwrap_err()
            .to_string();
        for part in [
            "movement.slopes.climbAngle",
            "default `falloff`",
            "20° past",
        ] {
            assert!(reason.contains(part), "{part}: {reason}");
        }
    }

    #[test]
    fn an_invalid_block_names_the_entry_and_the_point() {
        type Case = (Option<f32>, Option<Vec<SlopeFalloffPoint>>, &'static str);
        let with = |list: &[(f32, f32)]| Some(points(list));
        let cases: [Case; 15] = [
            (Some(-1.0), None, "movement.slopes.climbAngle"),
            (Some(f32::NAN), None, "movement.slopes.climbAngle"),
            (Some(f32::INFINITY), None, "movement.slopes.climbAngle"),
            (None, with(&[]), "movement.slopes.falloff`"),
            (None, with(&[(1.0, 1.0)]), "falloff[0].degreesPast"),
            (None, with(&[(0.0, 0.5)]), "falloff[0].speedScale"),
            (
                None,
                with(&[(0.0, 1.0), (5.0, 0.5), (5.0, 0.0)]),
                "falloff[2].degreesPast",
            ),
            (
                None,
                with(&[(0.0, 1.0), (5.0, 0.5), (4.0, 0.0)]),
                "falloff[2].degreesPast",
            ),
            (
                None,
                with(&[(0.0, 1.0), (31.0, 0.0)]),
                "falloff[1].degreesPast",
            ),
            (
                Some(81.0),
                with(&[(0.0, 1.0)]),
                "movement.slopes.climbAngle",
            ),
            (
                None,
                with(&[(0.0, 1.0), (5.0, 1.1)]),
                "falloff[1].speedScale",
            ),
            (
                None,
                with(&[(0.0, 1.0), (5.0, -1.1)]),
                "falloff[1].speedScale",
            ),
            (
                None,
                with(&[(0.0, 1.0), (5.0, f32::NAN)]),
                "falloff[1].speedScale",
            ),
            (
                None,
                with(&[(0.0, 1.0), (f32::NAN, 0.0)]),
                "falloff[1].degreesPast",
            ),
            (
                None,
                with(&[(0.0, 1.0), (f32::INFINITY, 0.0)]),
                "falloff[1].degreesPast",
            ),
        ];
        for (climb_angle, falloff, names) in cases {
            let shown = format!("{climb_angle:?} {falloff:?}");
            let reason = SlopeParams::validated(climb_angle, falloff)
                .expect_err(&shown)
                .to_string();
            assert!(reason.contains(names), "{shown}: {reason}");
        }
    }
}
