//! Unit counts for people: SI with three significant digits, shared by the
//! TUI, the plain reporter and the Build Summary. Telemetry keeps raw
//! integers.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use std::fmt;

/// SI prefixes past the exact range, one per power of 1,000. Lowercase `k`
/// per SI; `M` and above are uppercase, so a count never reads as minutes.
const PREFIXES: [char; 6] = ['k', 'M', 'G', 'T', 'P', 'E'];

/// A count displayed in SI with three significant digits: exact below
/// 1,000, then `1.00k`, `12.3k`, `999k`, `1.00M` … up to `18.4E` for
/// `u64::MAX`. Rounds half up, and the rounding carries into the next
/// prefix: 999,500 shows as `1.00M`, never `1000k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiCount(pub u64);

impl SiCount {
    /// The count of a `usize` counter.
    pub fn of(count: usize) -> Self {
        Self(count as u64)
    }
}

impl fmt::Display for SiCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = u128::from(self.0);
        if count < 1_000 {
            return write!(f, "{count}");
        }
        // The fewest dropped digits that round the count below 1,000. The
        // count is at least 1,000, so one more dropped digit rounded it to
        // at least 1,000: `scaled` holds exactly three digits.
        let mut dropped = 1u32;
        let scaled = loop {
            let divisor = 10u128.pow(dropped);
            // Half up.
            let scaled = count / divisor + u128::from(count % divisor >= divisor / 2);
            if scaled < 1_000 {
                break scaled;
            }
            dropped += 1;
        };
        // Its leading digit sits at 10^(dropped + 2), in prefix group
        // ⌊(dropped + 2) / 3⌋.
        let group = dropped.div_ceil(3);
        let decimals = group * 3 - dropped;
        let prefix = PREFIXES[group as usize - 1];
        match decimals {
            0 => write!(f, "{scaled}{prefix}"),
            _ => {
                let unit = 10u128.pow(decimals);
                write!(
                    f,
                    "{}.{:0width$}{prefix}",
                    scaled / unit,
                    scaled % unit,
                    width = decimals as usize
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn si(count: u64) -> String {
        SiCount(count).to_string()
    }

    // S3: exact below 1,000, three significant digits above, lowercase `k`,
    // uppercase `M` and up, rounding carried, and the largest 64-bit count.
    #[test]
    fn counts_read_in_si_with_three_significant_digits() {
        for (count, shown) in [
            (0, "0"),
            (7, "7"),
            (870, "870"),
            (999, "999"),
            (1_000, "1.00k"),
            (1_004, "1.00k"),
            (1_005, "1.01k"),
            (12_345, "12.3k"),
            (99_950, "100k"),
            (123_456, "123k"),
            (999_499, "999k"),
            (999_500, "1.00M"),
            (999_999, "1.00M"),
            (1_240_000, "1.24M"),
            (999_500_000, "1.00G"),
            (1_000_000_000_000, "1.00T"),
            (1_000_000_000_000_000, "1.00P"),
            (1_000_000_000_000_000_000, "1.00E"),
            (u64::MAX, "18.4E"),
        ] {
            assert_eq!(si(count), shown, "{count}");
        }
    }

    // Every count renders in at most five characters, so a column of counts
    // keeps its width.
    #[test]
    fn a_count_never_takes_more_than_five_characters() {
        let mut count = 1u64;
        while let Some(next) = count.checked_mul(3) {
            for probe in [count - 1, count, count + 1] {
                assert!(si(probe).chars().count() <= 5, "{probe}: {}", si(probe));
            }
            count = next;
        }
        assert!(si(u64::MAX).chars().count() <= 5);
    }
}
