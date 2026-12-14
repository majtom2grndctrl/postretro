//! The steps of TrenchBroom 2026.2's vecmath library (`lib/VmLib/include/vm/`)
//! the map tool's writes take, in its operation order, so a written point,
//! axis or offset matches the editor's to the bit: `vec.h` (`dot`, `cross`,
//! `normalize`, `measure_angle`), `scalar.h` (`correct`, `round`,
//! `normalize_degrees`, `to_radians`, `to_degrees`), `mat.h` (column-major
//! `mat4x4d`, `operator*`, LUP `invert`), `mat_ext.h` (`strip_translation`),
//! `quat.h`, `plane.h` (`project_point`), `line.h` with `abstract_line.h`
//! (`project_point`) and `intersection.h` (`intersect_plane_plane`).
//! Transcendentals go through
//! `libm`, so a run writes the same bits on every OS.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

/// `vm::constants<T>::almost_zero()`.
pub(crate) const ALMOST_ZERO: f64 = 0.001;
/// `vm::constants<T>::correct_epsilon()`: how near a value must lie to its
/// snapped form to snap.
pub(crate) const CORRECT_EPSILON: f64 = 0.001;
const PI: f64 = std::f64::consts::PI;

/// `vm::dot`: summed from zero, so a sum of negative zeros is `+0`.
pub(crate) fn dot(a: DVec3, b: DVec3) -> f64 {
    let mut sum = 0.0;
    sum += a.x * b.x;
    sum += a.y * b.y;
    sum += a.z * b.z;
    sum
}

/// `vm::cross`, components in the library's order.
pub(crate) fn cross(a: DVec3, b: DVec3) -> DVec3 {
    DVec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

pub(crate) fn length(v: DVec3) -> f64 {
    dot(v, v).sqrt()
}

/// `vm::normalize`: divided by the length, not multiplied by its inverse.
pub(crate) fn normalize(v: DVec3) -> DVec3 {
    v / length(v)
}

/// `std::acos` on a `float`, correctly rounded: computed in `f64` and
/// rounded once. `libm::acosf` is not correctly rounded (it gives
/// `acosf(0)` one step below `π/2`, which turns a Standard face's 90° into
/// 89.99999), while the C libraries TrenchBroom links are.
pub(crate) fn acos32(cos: f32) -> f32 {
    libm::acos(f64::from(cos)) as f32
}

/// `vm::measure_angle`: the counter-clockwise angle about `up`, in radians,
/// from `axis` to `v`; both unit length.
pub(crate) fn measure_angle(v: DVec3, axis: DVec3, up: DVec3) -> f64 {
    let angle = libm::acos(dot(v, axis).clamp(-1.0, 1.0));
    if dot(cross(axis, v), up) >= 0.0 {
        angle
    } else {
        2.0 * PI - angle
    }
}

/// `vm::trunc`, `floor`, `ceil`, `round` and `mod`, generic over `f32` and
/// `f64` as the library's templates are. Truncation goes through `int64_t`,
/// so a result between -1 and 1 is `+0`: the sign of a written zero depends
/// on it.
pub(crate) trait Scalar:
    Copy
    + PartialOrd
    + std::ops::Add<Output = Self>
    + std::ops::Sub<Output = Self>
    + std::ops::Mul<Output = Self>
    + std::ops::Div<Output = Self>
    + std::ops::Rem<Output = Self>
{
    const ZERO: Self;
    const ONE: Self;
    const HALF: Self;
    const CORRECT_EPSILON: Self;
    const NAN: Self;
    /// The magnitude from which a step of 360 may round: below it 360 is a
    /// whole number of the value's units in the last place (each at most
    /// 8), so `angle + 360` is exact while `angle` is below `-360`.
    const TURNS_EXACT_BELOW: Self;

    fn trunc(self) -> Self;

    fn is_finite(self) -> bool;

    /// A whole-numbered value as an integer, exactly.
    fn to_i128(self) -> i128;

    /// A whole number the type holds exactly.
    fn from_i128(value: i128) -> Self;

    fn abs(self) -> Self {
        if self < Self::ZERO {
            Self::ZERO - self
        } else {
            self
        }
    }

    /// `2^decimals`.
    fn power_of_two(decimals: u32) -> Self;

    fn floor(self) -> Self {
        let r = self.trunc();
        if self >= Self::ZERO {
            r
        } else if r == self {
            self
        } else {
            r - Self::ONE
        }
    }

    fn ceil(self) -> Self {
        let r = self.trunc();
        if self < Self::ZERO || r == self {
            r
        } else {
            r + Self::ONE
        }
    }

    /// Half away from zero, by `floor(v + 0.5)`.
    fn round(self) -> Self {
        if self > Self::ZERO {
            (self + Self::HALF).floor()
        } else {
            (self - Self::HALF).ceil()
        }
    }

    /// `vm::mod`: `x - y * trunc(x / y)`.
    fn modulo(self, y: Self) -> Self {
        self - y * (self / y).trunc()
    }
}

impl Scalar for f64 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const HALF: Self = 0.5;
    const CORRECT_EPSILON: Self = CORRECT_EPSILON;
    const NAN: Self = f64::NAN;
    const TURNS_EXACT_BELOW: Self = 72_057_594_037_927_936.0; // 2^56

    fn is_finite(self) -> bool {
        f64::is_finite(self)
    }

    fn to_i128(self) -> i128 {
        self as i128
    }

    fn from_i128(value: i128) -> Self {
        value as f64
    }

    fn power_of_two(decimals: u32) -> Self {
        (1u32 << decimals) as f64
    }

    fn trunc(self) -> Self {
        let bound = -(i64::MIN as f64);
        if !self.is_finite() || self < i64::MIN as f64 || self >= bound {
            return self;
        }
        self as i64 as f64
    }
}

impl Scalar for f32 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const HALF: Self = 0.5;
    const CORRECT_EPSILON: Self = CORRECT_EPSILON as f32;
    const NAN: Self = f32::NAN;
    const TURNS_EXACT_BELOW: Self = 134_217_728.0; // 2^27

    fn is_finite(self) -> bool {
        f32::is_finite(self)
    }

    fn to_i128(self) -> i128 {
        self as i128
    }

    fn from_i128(value: i128) -> Self {
        value as f32
    }

    fn power_of_two(decimals: u32) -> Self {
        (1u32 << decimals) as f32
    }

    fn trunc(self) -> Self {
        let bound = -(i64::MIN as f32);
        if !self.is_finite() || self < i64::MIN as f32 || self >= bound {
            return self;
        }
        self as i64 as f32
    }
}

/// `vm::correct` (`scalar.h`): `r = round(v * 2^decimals)`, and `r /
/// 2^decimals` when `v` lies within [`CORRECT_EPSILON`] of `r` itself, else
/// `v`. The test compares `v` with the unscaled `r`, so with `decimals`
/// above 0 it snaps only values near zero; with 0 it snaps to the nearest
/// whole number. A value that snaps to zero snaps to `+0`.
pub(crate) fn correct<T: Scalar>(v: T, decimals: u32) -> T {
    let m = T::power_of_two(decimals);
    let r = (v * m).round();
    if (v - r).abs() < T::CORRECT_EPSILON {
        r / m
    } else {
        v
    }
}

/// `vm::normalize_degrees` (`scalar.h`): `angle` into `[0, 360)`, to the
/// bit as the library's `while (angle < 0) angle += 360`, then `vm::mod`,
/// leaves it, without taking the steps one by one. `NaN` where that loop
/// never ends, so the editor never returns: at `-inf`, and below -2^33 in
/// `f32` (-2^62 in `f64`), where a step of 360 rounds back to where it
/// began. Its caller refuses a `NaN`.
pub(crate) fn normalize_degrees<T: Scalar>(angle: T) -> T {
    if angle < T::ZERO {
        return match wound_up(angle) {
            Some(wound) => wound.modulo(T::from_i128(360)),
            None => T::NAN,
        };
    }
    angle.modulo(T::from_i128(360))
}

/// The library's `while (angle < 0) angle += 360` on a negative `angle`;
/// `None` when it never ends.
///
/// From [`Scalar::TURNS_EXACT_BELOW`] up, `angle` is a whole number and a
/// step rounds 360 to a whole number of units in the last place. Within
/// one binary order of magnitude that rounding gives every step the same
/// size, except at a tie, which rounds to an even last digit and then stays
/// even; so once two steps in a row agree, every step that stays in that
/// magnitude (its exact result does not fall below it) agrees too, and
/// those are taken at once. Below the bound each step is exact, so the
/// loop's last negative value is `angle % 360`, and its last step the one
/// rounded addition.
fn wound_up<T: Scalar>(mut angle: T) -> Option<T> {
    let turn = T::from_i128(360);
    if !angle.is_finite() {
        return None;
    }
    while angle <= T::ZERO - T::TURNS_EXACT_BELOW {
        let next = angle + turn;
        if next == angle {
            return None;
        }
        let magnitude = -angle.to_i128();
        let floor = 1i128 << (127 - magnitude.leading_zeros());
        let step = (next - angle).to_i128();
        let steady = ((next + turn) - next).to_i128() == step;
        angle = if steady && magnitude - 360 >= floor {
            let steps = (magnitude - 360 - floor) / step + 1;
            T::from_i128(steps * step - magnitude)
        } else {
            next
        };
    }
    let rest = angle % turn;
    Some(if rest == T::ZERO {
        T::ZERO
    } else {
        rest + turn
    })
}

pub(crate) fn to_radians64(degrees: f64) -> f64 {
    degrees * PI / 180.0
}

pub(crate) fn to_radians32(degrees: f32) -> f32 {
    degrees * (PI as f32) / 180.0
}

pub(crate) fn to_degrees64(radians: f64) -> f64 {
    radians * 180.0 / PI
}

pub(crate) fn to_degrees32(radians: f32) -> f32 {
    radians * 180.0 / (PI as f32)
}

/// `vm::mat4x4d`: column-major, `self.0[column][row]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mat4(pub(crate) [[f64; 4]; 4]);

impl Mat4 {
    pub(crate) const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    /// The library's sixteen-value constructor: values row by row.
    pub(crate) fn from_rows(values: [f64; 16]) -> Self {
        let mut m = [[0.0; 4]; 4];
        for (c, column) in m.iter_mut().enumerate() {
            for (r, value) in column.iter_mut().enumerate() {
                *value = values[c + 4 * r];
            }
        }
        Self(m)
    }

    /// `vm::strip_translation`.
    pub(crate) fn without_translation(&self) -> Self {
        let mut stripped = *self;
        for row in 0..3 {
            stripped.0[3][row] = 0.0;
        }
        stripped
    }

    /// `mat * vec3`: the point in homogeneous coordinates, then divided by
    /// its last component.
    pub(crate) fn point(&self, point: DVec3) -> DVec3 {
        let h = [point.x, point.y, point.z, 1.0];
        let mut out = [0.0; 4];
        for (r, value) in out.iter_mut().enumerate() {
            for (c, component) in h.iter().enumerate() {
                *value += self.0[c][r] * component;
            }
        }
        DVec3::new(out[0] / out[3], out[1] / out[3], out[2] / out[3])
    }

    /// `vm::invert`: by LUP decomposition, `None` when a pivot falls below
    /// `1e-15`.
    pub(crate) fn inverse(&self) -> Option<Self> {
        let (lu, pi) = lup_decomposition(*self)?;
        let mut result = [[0.0; 4]; 4];
        for (i, column) in result.iter_mut().enumerate() {
            let mut target = [0.0; 4];
            target[i] = 1.0;
            *column = lup_solve(&lu, &pi, &target);
        }
        Some(Self(result))
    }
}

impl std::ops::Mul for Mat4 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let mut result = [[0.0; 4]; 4];
        for (c, column) in result.iter_mut().enumerate() {
            for (r, value) in column.iter_mut().enumerate() {
                for i in 0..4 {
                    *value += self.0[i][r] * rhs.0[c][i];
                }
            }
        }
        Self(result)
    }
}

/// "LUP-Decomposition", Cormen et al., as `vm::detail::lup_find_decomposition`.
fn lup_decomposition(mut a: Mat4) -> Option<(Mat4, [usize; 4])> {
    let mut pi = [0, 1, 2, 3];
    for k in 0..4 {
        let mut p = 0.0;
        let mut pivot = 0;
        for i in k..4 {
            if a.0[k][i].abs() > p {
                p = a.0[k][i].abs();
                pivot = i;
            }
        }
        if p < 1.0e-15 {
            return None;
        }
        pi.swap(k, pivot);
        for column in &mut a.0 {
            column.swap(k, pivot);
        }
        for i in k + 1..4 {
            a.0[k][i] /= a.0[k][k];
            for j in k + 1..4 {
                a.0[j][i] -= a.0[k][i] * a.0[j][k];
            }
        }
    }
    Some((a, pi))
}

/// "LUP-Solve", as `vm::detail::lup_solve_internal`.
fn lup_solve(lu: &Mat4, pi: &[usize; 4], b: &[f64; 4]) -> [f64; 4] {
    let mut y = [0.0; 4];
    for i in 0..4 {
        let sum = (0..i).fold(0.0, |sum, j| sum + lu.0[j][i] * y[j]);
        y[i] = b[pi[i]] - sum;
    }
    let mut x = [0.0; 4];
    for i in (0..4).rev() {
        let sum = (i + 1..4).fold(0.0, |sum, j| sum + lu.0[j][i] * x[j]);
        x[i] = (y[i] - sum) / lu.0[i][i];
    }
    x
}

/// `vm::quatd`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Quat {
    r: f64,
    v: DVec3,
}

impl Quat {
    /// Rotates counter-clockwise by `angle` radians about the unit `axis`.
    pub(crate) fn new(axis: DVec3, angle: f64) -> Self {
        Self {
            r: libm::cos(angle / 2.0),
            v: axis * libm::sin(angle / 2.0),
        }
    }

    /// Rotates the unit vector `from` onto the unit vector `to`.
    pub(crate) fn between(from: DVec3, to: DVec3) -> Self {
        let cos = dot(from, to);
        if (cos - 1.0).abs() <= ALMOST_ZERO {
            Self::new(DVec3::Z, 0.0)
        } else if (-cos - 1.0).abs() <= ALMOST_ZERO {
            let mut axis = cross(from, DVec3::Z);
            if dot(axis, axis).abs() <= ALMOST_ZERO {
                axis = cross(from, DVec3::X);
            }
            Self::new(normalize(axis), to_radians64(180.0))
        } else {
            Self::new(normalize(cross(from, to)), libm::acos(cos))
        }
    }

    fn times(self, rhs: Self) -> Self {
        let (a, b) = (self, rhs);
        Self {
            r: a.r * b.r - dot(a.v, b.v),
            v: DVec3::new(
                a.r * b.v.x + a.v.x * b.r + a.v.y * b.v.z - a.v.z * b.v.y,
                a.r * b.v.y + a.v.y * b.r + a.v.z * b.v.x - a.v.x * b.v.z,
                a.r * b.v.z + a.v.z * b.r + a.v.x * b.v.y - a.v.y * b.v.x,
            ),
        }
    }

    /// `quat * vec3`: `(q * (0, v) * conjugate(q)).v`.
    pub(crate) fn rotate(self, v: DVec3) -> DVec3 {
        let conjugate = Self {
            r: self.r,
            v: -self.v,
        };
        self.times(Self { r: 0.0, v }).times(conjugate).v
    }
}

/// `vm::plane3d`: `normal · point = distance`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Plane {
    pub(crate) normal: DVec3,
    pub(crate) distance: f64,
}

impl Plane {
    /// `vm::from_points`: the normal of `cross(p2 - p0, p1 - p0)`, through
    /// `p0`; `None` when the points are collinear by `vm::plane_normal`'s
    /// test.
    pub(crate) fn from_points(points: &[DVec3; 3]) -> Option<Self> {
        let (v1, v2) = (points[2] - points[0], points[1] - points[0]);
        let normal = cross(v1, v2);
        let sin = (length(normal) / (length(v1) * length(v2))).abs();
        if !sin.is_finite() || sin < 0.000_000_01 {
            return None;
        }
        let normal = normalize(normal);
        Some(Self {
            normal,
            distance: dot(points[0], normal),
        })
    }

    /// `plane::project_point(point)`: along the normal.
    pub(crate) fn project(&self, point: DVec3) -> DVec3 {
        point - dot(point, self.normal) * self.normal + self.distance * self.normal
    }

    /// `plane::project_point(point, direction)`: along `direction`, `None`
    /// when it runs nearly parallel to the plane.
    pub(crate) fn project_along(&self, point: DVec3, direction: DVec3) -> Option<DVec3> {
        let cos = dot(direction, self.normal);
        if cos.abs() <= ALMOST_ZERO {
            return None;
        }
        let d = dot(self.distance * self.normal - point, self.normal) / cos;
        Some(point + direction * d)
    }

    /// `plane::anchor`: the point on the plane nearest the origin.
    fn anchor(&self) -> DVec3 {
        self.normal * self.distance
    }

    /// `plane::project_vector(vector)`: `vector` from the anchor, projected
    /// onto the plane along its normal.
    fn project_vector(&self, vector: DVec3) -> DVec3 {
        self.project(self.anchor() + vector) - self.anchor()
    }
}

/// `vm::line3d`: a point and a direction. `Line::default()` is `line3d{}`,
/// both zero.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Line {
    pub(crate) point: DVec3,
    pub(crate) direction: DVec3,
}

impl Line {
    /// `vm::project_point(line, point)` (`abstract_line.h`): the point at
    /// `distance_to_projected_point` along the line.
    pub(crate) fn project(&self, point: DVec3) -> DVec3 {
        let distance = dot(point - self.point, self.direction);
        self.point + self.direction * distance
    }
}

/// `vm::intersect_line_plane` (`intersection.h`): the distance along `line`
/// to `plane`; `None` when the line runs nearly parallel to it.
fn intersect_line_plane(line: &Line, plane: &Plane) -> Option<f64> {
    let f = dot(line.direction, plane.normal);
    if f.abs() <= ALMOST_ZERO {
        return None;
    }
    Some(dot(plane.distance * plane.normal - line.point, plane.normal) / f)
}

/// `vm::intersect_plane_plane` (`intersection.h`): the line two planes
/// share; `None` when they are parallel (their normals' cross product is
/// zero, so its direction is not a number), or when no point on both is
/// found.
pub(crate) fn intersect_plane_plane(p1: &Plane, p2: &Plane) -> Option<Line> {
    let direction = normalize(cross(p1.normal, p2.normal));
    if direction.is_nan() {
        return None;
    }
    // The other plane's normal projected onto this plane: a direction from
    // this plane's anchor that meets the other plane.
    let to_p2 = p1.project_vector(p2.normal);
    if to_p2 != DVec3::ZERO {
        let toward = Line {
            point: p1.anchor(),
            direction: normalize(to_p2),
        };
        if let Some(distance) = intersect_line_plane(&toward, p2) {
            return Some(Line {
                point: toward.point + toward.direction * distance,
                direction,
            });
        }
    }
    None
}

/// `vm::is_zero` on vectors: every component within `epsilon` of zero.
pub(crate) fn is_zero(v: DVec3, epsilon: f64) -> bool {
    [v.x, v.y, v.z]
        .into_iter()
        .all(|component| component == 0.0 || component.abs() <= epsilon)
}

/// `vm::is_equal` on vectors: every component within `epsilon`.
pub(crate) fn nearly_equal(a: DVec3, b: DVec3, epsilon: f64) -> bool {
    (a - b).abs().max_element() <= epsilon
}

#[cfg(test)]
mod tests {
    use super::*;

    // `VmLib/include/vm/scalar.h` `correct`: `v` is compared with
    // `round(v * 2^decimals)` itself, not with that divided back.
    #[test]
    fn correct_snaps_as_trenchbroom_2026_2_does() {
        // Whole numbers: within 0.001 of one snaps to it.
        assert_eq!(correct(63.9995, 0), 64.0);
        assert_eq!(correct(0.5, 0), 0.5);
        // On a 1/16 grid only values near zero snap: 1.0004 lies 15 from
        // `round(16.0064)`, so it stays.
        assert_eq!(correct(1.0004, 4), 1.0004);
        assert_eq!(correct(16.0002, 4), 16.0002);
        assert_eq!(correct(-8.000_001_f32, 4), -8.000_001);
        assert_eq!(correct(0.0004, 4), 0.0);
        // `vm::round` truncates through an integer, so a value near zero
        // snaps to +0, never -0.
        assert!(correct(-0.0004_f64, 0).is_sign_positive());
        assert!(correct(-0.0_f32, 4).is_sign_positive());
    }

    /// `vm::normalize_degrees` as the library writes it, step by step.
    /// Ends only where the library's loop ends.
    fn normalize_degrees_by_steps(mut angle: f32) -> f32 {
        while angle < 0.0 {
            angle += 360.0;
        }
        angle.modulo(360.0)
    }

    /// Every angle the library's loop ends on gives its bits: whole turns,
    /// steps that round (from 2^27 up, where 360 is no longer a whole
    /// number of the angle's last-place units), the tie binade (2^27 to
    /// 2^28, where a step rounds to an even last digit) and the last
    /// binade before the loop never ends (2^32 to 2^33).
    #[test]
    fn normalize_degrees_gives_the_librarys_bits() {
        let mut angles: Vec<f32> = vec![
            0.0,
            -0.0,
            360.0,
            -360.0,
            -720.0,
            359.5,
            -0.25,
            -1e-10,
            -1e-30,
            1e10,
            7.5e8,
            -1000.3,
            -123_456.79,
            -134_217_712.0,
        ];
        for exponent in 27..33 {
            let floor = 2f32.powi(exponent);
            let unit = floor * f32::EPSILON;
            for multiple in [0.0, 1.0, 2.0, 3.0, 5.0, 4_095.0, 1_048_575.0] {
                angles.push(-(floor + multiple * unit));
            }
            // Just under the next power of two.
            angles.push(-(2.0 * floor - unit));
        }
        for angle in angles {
            let expected = normalize_degrees_by_steps(angle);
            assert_eq!(
                normalize_degrees(angle).to_bits(),
                expected.to_bits(),
                "{angle}: {expected}"
            );
        }
    }

    /// Below -2^33 a step of 360 rounds back to the same `f32`, and at
    /// `-inf` it changes nothing, so the library's loop never ends; those
    /// read `NaN` for the caller to refuse. The `f64` twin agrees on
    /// whole turns and ends likewise.
    #[test]
    fn normalize_degrees_ends_where_the_library_never_does() {
        for angle in [-1e10_f32, -8_589_935_616.0, f32::MIN, f32::NEG_INFINITY] {
            assert!(normalize_degrees(angle).is_nan(), "{angle}");
        }
        assert!(normalize_degrees(f32::NAN).is_nan());
        // -2^33 itself still steps: the next value up lies 512 away.
        assert!(normalize_degrees(-8_589_934_592.0_f32).is_finite());

        assert_eq!(normalize_degrees(-90.0_f64), 270.0);
        assert!(normalize_degrees(-720.0_f64).is_sign_positive());
        assert_eq!(normalize_degrees(360.0_f64), 0.0);
        assert!(normalize_degrees(-1e30_f64).is_nan());
        assert!(normalize_degrees(f64::NEG_INFINITY).is_nan());
        assert!(normalize_degrees(-1e17_f64).is_finite());
    }

    /// The `f64` twin from 2^56, where a step of 360 starts to round, to
    /// 2^62, the last binade before the loop never ends. Taking the
    /// library's loop to its end there costs some 2^56 / 360 steps, so each
    /// band is held to the loop one step at a time: the loop from an angle
    /// ends where it ends from its next value, `angle + 360` rounded, so
    /// `normalize_degrees` must give both the same bits. A thousand steps
    /// from each start cross the binade's floor, take its tie steps, and
    /// leave the steady run its shortcut skips. Below 2^56 every step is
    /// exact and `%` is the loop's own result.
    #[test]
    fn normalize_degrees_keeps_its_bits_along_the_f64_loop() {
        for exponent in 56..=62 {
            let floor = 2f64.powi(exponent);
            let unit = floor * f64::EPSILON;
            let mut starts: Vec<f64> = [0.0, 1.0, 2.0, 3.0, 5.0, 4_095.0]
                .iter()
                .map(|multiple| -(floor + multiple * unit))
                .collect();
            // Just under the next power of two, and midway.
            starts.push(-(2.0 * floor - unit));
            starts.push(-(1.5 * floor));
            if exponent == 62 {
                // Past -2^62 the loop never ends.
                starts.truncate(1);
            }
            for start in starts {
                let mut angle = start;
                let expected = normalize_degrees(angle);
                assert!((0.0..360.0).contains(&expected), "{start}: {expected}");
                for step in 0..1_000 {
                    let next = angle + 360.0;
                    assert_ne!(next, angle, "{start}: step {step}");
                    assert_eq!(
                        normalize_degrees(next).to_bits(),
                        expected.to_bits(),
                        "{start}: step {step} from {angle} to {next}"
                    );
                    angle = next;
                }
            }
        }
        assert!(normalize_degrees(-(2f64.powi(62) + 1024.0)).is_nan());
    }
}
