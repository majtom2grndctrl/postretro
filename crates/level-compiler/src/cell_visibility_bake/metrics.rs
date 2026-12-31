/// Returns the wire value and whether the upper fixed-point range clamped.
pub(crate) fn fixed_point_value(value: f64, scale: u32) -> (u32, bool) {
    let scaled = value * f64::from(scale);
    if !scaled.is_finite() || scaled > f64::from(u32::MAX) {
        return (u32::MAX, true);
    }
    if scaled <= 0.0 {
        return (0, false);
    }
    (scaled.round() as u32, false)
}
