// Where a streak starts on its order map, and so where its light sits.
// See: context/lib/resource_management.md §4.8

use postretro_level_format::sky::{ORDER_OUTSIDE, SkyImage};

/// The middle of the texel painted darkest, in the map's texels. Of several,
/// the one nearest their middle.
pub fn streak_start(order: &SkyImage) -> [f32; 2] {
    let first = order.bytes.iter().copied().min().unwrap_or(ORDER_OUTSIDE);
    let starts = || {
        (0..order.height)
            .flat_map(|y| (0..order.width).map(move |x| (x, y)))
            .filter(|&(x, y)| order.texel(x, y)[0] == first)
            .map(|(x, y)| [f64::from(x) + 0.5, f64::from(y) + 0.5])
    };
    let (sum, count) = starts().fold(([0.0; 2], 0.0), |(sum, count), [x, y]| {
        ([sum[0] + x, sum[1] + y], count + 1.0)
    });
    let middle = sum.map(|sum: f64| sum / f64::max(count, 1.0));
    let away = |[x, y]: [f64; 2]| (x - middle[0]).powi(2) + (y - middle[1]).powi(2);
    starts()
        .min_by(|&a, &b| away(a).total_cmp(&away(b)))
        .unwrap_or(middle)
        .map(|at| at as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::sky::SkyImageFormat;

    #[test]
    fn a_streak_starts_at_its_darkest_texel_nearest_their_middle() {
        let mut bytes = vec![ORDER_OUTSIDE; 64];
        bytes[3 * 8 + 5] = 7;
        bytes[3 * 8 + 6] = 40;
        let mut order = SkyImage {
            format: SkyImageFormat::Order,
            width: 8,
            height: 8,
            bytes,
        };
        assert_eq!(streak_start(&order), [5.5, 3.5]);
        for x in 1..=3 {
            order.bytes[8 + x] = 7;
        }
        // Four texels now share the shade; their middle is 2.75 + 0.5, 1.5 + 0.5.
        assert_eq!(streak_start(&order), [3.5, 1.5]);
    }
}
