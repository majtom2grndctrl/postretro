// Deterministic transcendentals for bake code: libm's pure-Rust functions in
// place of the platform's, so a map compiles to the same bytes on every OS.
// See: context/lib/development_guide.md §3.7

use glam::{DQuat, DVec3, Mat4, Quat, Vec3, Vec4};

/// The float types bake maths accepts: `f32` maps onto libm's `*f`
/// functions, `f64` onto the unsuffixed ones.
pub(crate) trait BakeFloat: Copy + private::Sealed {
    fn libm_sin(self) -> Self;
    fn libm_cos(self) -> Self;
    fn libm_sin_cos(self) -> (Self, Self);
    fn libm_tan(self) -> Self;
    fn libm_asin(self) -> Self;
    fn libm_acos(self) -> Self;
    fn libm_atan(self) -> Self;
    fn libm_atan2(self, x: Self) -> Self;
    fn libm_ln(self) -> Self;
    fn libm_log2(self) -> Self;
    fn libm_powf(self, exponent: Self) -> Self;
    fn libm_hypot(self, other: Self) -> Self;
    fn libm_cbrt(self) -> Self;
}

mod private {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for f64 {}
}

macro_rules! bake_float {
    ($t:ty, $sin:ident, $cos:ident, $sincos:ident, $tan:ident, $asin:ident, $acos:ident,
     $atan:ident, $atan2:ident, $ln:ident, $log2:ident,
     $pow:ident, $hypot:ident, $cbrt:ident) => {
        impl BakeFloat for $t {
            fn libm_sin(self) -> Self {
                libm::$sin(self)
            }
            fn libm_cos(self) -> Self {
                libm::$cos(self)
            }
            fn libm_sin_cos(self) -> (Self, Self) {
                libm::$sincos(self)
            }
            fn libm_tan(self) -> Self {
                libm::$tan(self)
            }
            fn libm_asin(self) -> Self {
                libm::$asin(self)
            }
            fn libm_acos(self) -> Self {
                libm::$acos(self)
            }
            fn libm_atan(self) -> Self {
                libm::$atan(self)
            }
            fn libm_atan2(self, x: Self) -> Self {
                libm::$atan2(self, x)
            }
            fn libm_ln(self) -> Self {
                libm::$ln(self)
            }
            fn libm_log2(self) -> Self {
                libm::$log2(self)
            }
            fn libm_powf(self, exponent: Self) -> Self {
                libm::$pow(self, exponent)
            }
            fn libm_hypot(self, other: Self) -> Self {
                libm::$hypot(self, other)
            }
            fn libm_cbrt(self) -> Self {
                libm::$cbrt(self)
            }
        }
    };
}

bake_float!(
    f32, sinf, cosf, sincosf, tanf, asinf, acosf, atanf, atan2f, logf, log2f, powf, hypotf, cbrtf
);
bake_float!(
    f64, sin, cos, sincos, tan, asin, acos, atan, atan2, log, log2, pow, hypot, cbrt
);

/// `x.sin()`.
#[inline]
pub(crate) fn sin<T: BakeFloat>(x: T) -> T {
    x.libm_sin()
}

/// `x.cos()`.
#[inline]
pub(crate) fn cos<T: BakeFloat>(x: T) -> T {
    x.libm_cos()
}

/// `x.sin_cos()`: `(sin, cos)`.
#[inline]
pub(crate) fn sin_cos<T: BakeFloat>(x: T) -> (T, T) {
    x.libm_sin_cos()
}

/// `x.tan()`.
#[inline]
pub(crate) fn tan<T: BakeFloat>(x: T) -> T {
    x.libm_tan()
}

/// `x.asin()`.
#[inline]
pub(crate) fn asin<T: BakeFloat>(x: T) -> T {
    x.libm_asin()
}

/// `x.acos()`.
#[inline]
pub(crate) fn acos<T: BakeFloat>(x: T) -> T {
    x.libm_acos()
}

/// `x.atan()`.
#[inline]
pub(crate) fn atan<T: BakeFloat>(x: T) -> T {
    x.libm_atan()
}

/// `y.atan2(x)`.
#[inline]
pub(crate) fn atan2<T: BakeFloat>(y: T, x: T) -> T {
    y.libm_atan2(x)
}

/// `x.ln()`.
#[inline]
pub(crate) fn ln<T: BakeFloat>(x: T) -> T {
    x.libm_ln()
}

/// `x.log2()`.
#[inline]
pub(crate) fn log2<T: BakeFloat>(x: T) -> T {
    x.libm_log2()
}

/// `x.powf(exponent)`.
#[inline]
pub(crate) fn powf<T: BakeFloat>(x: T, exponent: T) -> T {
    x.libm_powf(exponent)
}

/// `x.hypot(y)`.
#[inline]
pub(crate) fn hypot<T: BakeFloat>(x: T, y: T) -> T {
    x.libm_hypot(y)
}

/// `x.cbrt()`.
#[inline]
pub(crate) fn cbrt<T: BakeFloat>(x: T) -> T {
    x.libm_cbrt()
}

/// `Quat::from_rotation_y(angle)`, built as glam builds it.
#[inline]
pub(crate) fn quat_from_rotation_y(angle: f32) -> Quat {
    let (s, c) = sin_cos(angle * 0.5);
    Quat::from_xyzw(0.0, s, 0.0, c)
}

/// `Quat::from_axis_angle(axis, angle)`, built as glam builds it: a unit
/// `axis` gives a unit quaternion.
#[inline]
pub(crate) fn quat_from_axis_angle(axis: Vec3, angle: f32) -> Quat {
    let (s, c) = sin_cos(angle * 0.5);
    let v = axis * s;
    Quat::from_xyzw(v.x, v.y, v.z, c)
}

/// `DQuat::from_rotation_y(angle)`, built as glam builds it.
#[inline]
pub(crate) fn dquat_from_rotation_y(angle: f64) -> DQuat {
    let (s, c) = sin_cos(angle * 0.5);
    DQuat::from_xyzw(0.0, s, 0.0, c)
}

/// `DQuat::from_axis_angle(axis, angle)`, built as glam builds it: a unit
/// `axis` gives a unit quaternion.
#[inline]
pub(crate) fn dquat_from_axis_angle(axis: DVec3, angle: f64) -> DQuat {
    let (s, c) = sin_cos(angle * 0.5);
    let v = axis * s;
    DQuat::from_xyzw(v.x, v.y, v.z, c)
}

/// `glam::camera::rh::proj::directx::perspective`: right-handed view space,
/// depth in [0, 1], Y up, built as glam builds it.
pub(crate) fn perspective_rh_directx(
    vertical_fov: f32,
    aspect_ratio: f32,
    near: f32,
    far: f32,
) -> Mat4 {
    let (sin_fov, cos_fov) = sin_cos(0.5 * vertical_fov);
    let h = cos_fov / sin_fov;
    let z_range_inv = 1.0 / (far - near);
    Mat4::from_cols(
        Vec4::new(h / aspect_ratio, 0.0, 0.0, 0.0),
        Vec4::new(0.0, h, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -far * z_range_inv, -1.0),
        Vec4::new(0.0, 0.0, -near * far * z_range_inv, 0.0),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Each wrapper is libm's function: the bits a test pins here are the
    /// bits every OS bakes.
    #[test]
    fn wrappers_are_libm_bit_for_bit() {
        for i in 0..2000 {
            let x = (i as f32 - 1000.0) * 0.0137;
            let u = (i as f32 / 2000.0) * 2.0 - 1.0;
            let p = 0.001 + i as f32 * 0.0013;
            assert_eq!(sin(x).to_bits(), libm::sinf(x).to_bits());
            assert_eq!(cos(x).to_bits(), libm::cosf(x).to_bits());
            let (s, c) = sin_cos(x);
            assert_eq!([s.to_bits(), c.to_bits()], {
                let (s, c) = libm::sincosf(x);
                [s.to_bits(), c.to_bits()]
            });
            assert_eq!(asin(u).to_bits(), libm::asinf(u).to_bits());
            assert_eq!(acos(u).to_bits(), libm::acosf(u).to_bits());
            assert_eq!(atan2(x, p).to_bits(), libm::atan2f(x, p).to_bits());
            assert_eq!(powf(p, 2.4).to_bits(), libm::powf(p, 2.4).to_bits());
            assert_eq!(log2(p).to_bits(), libm::log2f(p).to_bits());
            assert_eq!(hypot(x, p).to_bits(), libm::hypotf(x, p).to_bits());
            assert_eq!(tan(x).to_bits(), libm::tanf(x).to_bits());
            assert_eq!(atan(x).to_bits(), libm::atanf(x).to_bits());
            assert_eq!(ln(p).to_bits(), libm::logf(p).to_bits());
            assert_eq!(cbrt(x).to_bits(), libm::cbrtf(x).to_bits());
            let xd = f64::from(x);
            let ud = f64::from(u);
            let pd = f64::from(p);
            assert_eq!(sin(xd).to_bits(), libm::sin(xd).to_bits());
            assert_eq!(cos(xd).to_bits(), libm::cos(xd).to_bits());
            let (s, c) = sin_cos(xd);
            assert_eq!([s.to_bits(), c.to_bits()], {
                let (s, c) = libm::sincos(xd);
                [s.to_bits(), c.to_bits()]
            });
            assert_eq!(tan(xd).to_bits(), libm::tan(xd).to_bits());
            assert_eq!(asin(ud).to_bits(), libm::asin(ud).to_bits());
            assert_eq!(acos(ud).to_bits(), libm::acos(ud).to_bits());
            assert_eq!(atan(xd).to_bits(), libm::atan(xd).to_bits());
            assert_eq!(atan2(xd, 1.5).to_bits(), libm::atan2(xd, 1.5).to_bits());
            assert_eq!(ln(pd).to_bits(), libm::log(pd).to_bits());
            assert_eq!(log2(pd).to_bits(), libm::log2(pd).to_bits());
            assert_eq!(powf(pd, 2.4).to_bits(), libm::pow(pd, 2.4).to_bits());
            assert_eq!(hypot(xd, pd).to_bits(), libm::hypot(xd, pd).to_bits());
            assert_eq!(cbrt(xd).to_bits(), libm::cbrt(xd).to_bits());
        }
    }

    /// The rotation helpers agree with glam's to rounding: same formula,
    /// different sin/cos.
    #[test]
    fn rotations_match_glam_to_rounding() {
        for i in 0..200 {
            let angle = (i as f32 - 100.0) * 0.071;
            assert!(
                quat_from_rotation_y(angle).abs_diff_eq(Quat::from_rotation_y(angle), 1e-6),
                "rotation_y {angle}"
            );
            let axis = Vec3::new(0.3, -0.8, 0.52).normalize();
            assert!(
                quat_from_axis_angle(axis, angle)
                    .abs_diff_eq(Quat::from_axis_angle(axis, angle), 1e-6),
                "axis_angle {angle}"
            );
            let angle = f64::from(angle);
            assert!(
                dquat_from_rotation_y(angle).abs_diff_eq(DQuat::from_rotation_y(angle), 1e-12),
                "drotation_y {angle}"
            );
            let axis = axis.as_dvec3().normalize();
            assert!(
                dquat_from_axis_angle(axis, angle)
                    .abs_diff_eq(DQuat::from_axis_angle(axis, angle), 1e-12),
                "daxis_angle {angle}"
            );
        }
    }

    /// The projection agrees with glam's to rounding: same formula,
    /// different sin/cos.
    #[test]
    fn perspective_matches_glam_to_rounding() {
        for fov in [30.0f32, 60.0, 94.0, 120.0] {
            let ours = perspective_rh_directx(fov.to_radians(), 1.0, 0.05, 512.0);
            let glam =
                glam::camera::rh::proj::directx::perspective(fov.to_radians(), 1.0, 0.05, 512.0);
            assert!(ours.abs_diff_eq(glam, 1e-5), "fov {fov}: {ours} vs {glam}");
        }
    }
}
