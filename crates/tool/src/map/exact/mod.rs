//! Exact brush geometry for the geometry verbs: coordinates read as the
//! decimals written, planes as integer coefficients, vertices as rationals.
//! Closed, convex, a face on every plane: decided with no tolerance. The read
//! surface, the lock test and `merge-brushes` keep `geometry`'s `f64`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

#[cfg(test)]
mod measure;
mod motion;
mod ops;
mod solid;
#[cfg(test)]
mod tests;
mod write;

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, Zero};

use crate::map::document::Face;
use crate::map::style;

pub(crate) use motion::ExactMotion;
pub(crate) use ops::{Side, hull, on_grid};
pub(crate) use solid::{Solid, Unsound};
pub(crate) use write::{Dialect, as_printed, faces, faces_with, new_surface};

/// An exact number.
pub(crate) type Q = BigRational;

/// An exact point or vector.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Point(pub(crate) [Q; 3]);

impl Point {
    pub(crate) fn sub(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|axis| &self.0[axis] - &other.0[axis]))
    }

    pub(crate) fn add(&self, other: &Self) -> Self {
        Self(std::array::from_fn(|axis| &self.0[axis] + &other.0[axis]))
    }

    pub(crate) fn negated(&self) -> Self {
        Self(std::array::from_fn(|axis| -&self.0[axis]))
    }

    pub(crate) fn dot(&self, other: &Self) -> Q {
        &self.0[0] * &other.0[0] + &self.0[1] * &other.0[1] + &self.0[2] * &other.0[2]
    }

    pub(crate) fn cross(&self, other: &Self) -> Self {
        let [a, b, c] = &self.0;
        let [x, y, z] = &other.0;
        Self([b * z - c * y, c * x - a * z, a * y - b * x])
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.0.iter().all(Zero::is_zero)
    }

    /// The nearest `f64` point, for the `f64` consumers (locks, report).
    pub(crate) fn approx(&self) -> glam::DVec3 {
        let f = |q: &Q| num_traits::ToPrimitive::to_f64(q).unwrap_or(f64::NAN);
        glam::DVec3::new(f(&self.0[0]), f(&self.0[1]), f(&self.0[2]))
    }
}

/// The points `p` with `normal · p == distance`; the brush lies where
/// `normal · p <= distance`. Coefficients are integers with no common
/// factor, so one plane has one form and planes compare by value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Plane {
    pub(crate) normal: [BigInt; 3],
    pub(crate) distance: BigInt,
}

impl Plane {
    /// The plane through three points wound clockwise seen from outside, as
    /// a face line states them. `None` when they are collinear.
    pub(crate) fn from_points(points: &[Point; 3]) -> Option<Self> {
        let normal = points[2].sub(&points[0]).cross(&points[1].sub(&points[0]));
        if normal.is_zero() {
            return None;
        }
        let distance = normal.dot(&points[0]);
        // Clear denominators, then divide out the common factor.
        let denominators = normal
            .0
            .iter()
            .chain(std::iter::once(&distance))
            .fold(BigInt::one(), |lcm, q| lcm.lcm(q.denom()));
        let scaled: Vec<BigInt> = normal
            .0
            .iter()
            .chain(std::iter::once(&distance))
            .map(|q| (q * Q::from_integer(denominators.clone())).to_integer())
            .collect();
        let common = scaled
            .iter()
            .fold(BigInt::zero(), |gcd, value| gcd.gcd(value));
        let [a, b, c, d] = <[BigInt; 4]>::try_from(scaled).ok()?;
        Some(Self {
            normal: [a / &common, b / &common, c / &common],
            distance: d / &common,
        })
    }

    pub(crate) fn normal_point(&self) -> Point {
        Point(self.normal.clone().map(Q::from_integer))
    }

    /// Signed offset of `point` along the integer normal: positive outside,
    /// zero on the plane. Not a distance: the normal is not unit length.
    pub(crate) fn offset(&self, point: &Point) -> Q {
        self.normal_point().dot(point) - Q::from_integer(self.distance.clone())
    }

    /// The unit normal in `f64`, for texture rules and the `f64` consumers.
    pub(crate) fn unit_normal(&self) -> glam::DVec3 {
        let f = |n: &BigInt| num_traits::ToPrimitive::to_f64(n).unwrap_or(f64::NAN);
        glam::DVec3::new(f(&self.normal[0]), f(&self.normal[1]), f(&self.normal[2]))
            .normalize_or_zero()
    }
}

/// A decimal as written: an optional sign, digits with at most one point,
/// and, when `exponent` allows it, an `e` exponent. `None` for anything
/// else, `inf` and `nan` included.
///
/// The exponent and the resulting power of ten are bounded: a token such as
/// `0e-999999999` reads as zero in a double, but building `10^999999999`
/// exactly would hang. The bounds admit every `f64` (subnormals reach about
/// 1e-324 with up to 17 digits) and everything TrenchBroom writes.
pub(crate) fn decimal(token: &str, exponent: bool) -> Option<Q> {
    let (mantissa, power) = match token.find(['e', 'E']) {
        Some(at) if exponent => (&token[..at], token[at + 1..].parse::<i32>().ok()?),
        Some(_) => return None,
        None => (token, 0),
    };
    let (negative, unsigned) = match mantissa.as_bytes().first() {
        Some(b'-') => (true, &mantissa[1..]),
        Some(b'+') => (false, &mantissa[1..]),
        _ => (false, mantissa),
    };
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if whole.len() + fraction.len() == 0 || !digits(whole) || !digits(fraction) {
        return None;
    }
    let numerator: BigInt = format!("{whole}{fraction}").parse().ok()?;
    let numerator = if negative { -numerator } else { numerator };
    let scale = i64::from(power) - fraction.len() as i64;
    if power.unsigned_abs() > 400 || scale.unsigned_abs() > 1100 {
        return None;
    }
    let ten = BigInt::from(10u32);
    let shift = num_traits::pow(ten, usize::try_from(scale.unsigned_abs()).ok()?);
    Some(if scale >= 0 {
        Q::from_integer(numerator * shift)
    } else {
        Q::new(numerator, shift)
    })
}

/// `value` as a terminating decimal, or `None` when its denominator holds a
/// prime other than 2 and 5.
fn terminating(value: &Q) -> Option<String> {
    let mut denominator = value.denom().clone();
    let (two, five) = (BigInt::from(2u32), BigInt::from(5u32));
    let (mut twos, mut fives) = (0usize, 0usize);
    while (&denominator % &two).is_zero() {
        denominator /= &two;
        twos += 1;
    }
    while (&denominator % &five).is_zero() {
        denominator /= &five;
        fives += 1;
    }
    if !denominator.is_one() {
        return None;
    }
    let places = twos.max(fives);
    let scaled = value * Q::from_integer(num_traits::pow(BigInt::from(10u32), places));
    let digits = scaled.to_integer().abs().to_string();
    let sign = if value.is_negative() { "-" } else { "" };
    if places == 0 {
        return Some(format!("{sign}{digits}"));
    }
    let padded = format!("{digits:0>width$}", width = places + 1);
    let (whole, fraction) = padded.split_at(padded.len() - places);
    Some(format!("{sign}{whole}.{fraction}"))
}

/// The text a face line prints for `value`, when that text states `value`
/// exactly: the shortest round-trip double, read back as a decimal, equals
/// it. `None` when no printed number can state it.
pub(crate) fn printed(value: &Q) -> Option<String> {
    let exact = terminating(value)?;
    let double: f64 = exact.parse().ok()?;
    let text = style::number(double);
    (decimal(&text, true).as_ref() == Some(value)).then_some(text)
}

/// A face line's three points as the decimals written. A face the run
/// changed holds no source text; its points print through `style`, so they
/// read as those printed decimals.
pub(crate) fn face_points(face: &Face) -> Option<[Point; 3]> {
    let Some(text) = &face.source.text else {
        let read = |value: f64| decimal(&style::number(value), true);
        return face
            .points
            .iter()
            .map(|point| Some(Point([read(point.x)?, read(point.y)?, read(point.z)?])))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok();
    };
    let mut rest = text.trim();
    let mut points = Vec::with_capacity(3);
    for _ in 0..3 {
        rest = rest.trim_start().strip_prefix('(')?;
        let close = rest.find(')')?;
        let coordinates: Vec<Q> = rest[..close]
            .split_whitespace()
            .map(|token| decimal(token, true))
            .collect::<Option<_>>()?;
        points.push(Point(coordinates.try_into().ok()?));
        rest = &rest[close + 1..];
    }
    points.try_into().ok()
}
