//! What the stress pair's crossing prints of each pool change and of the whole,
//! and that no weighed change peaked past the target.
//! See: content/dev/maps/stress-seam.README.md · context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_renderer::WeighedChange;

use super::*;

impl Stress {
    /// What the guard let start and says is over. That it held no more than its
    /// projection, levels' own staging aside, `Pair::frame` has asserted.
    pub(super) fn tell_weighed(&mut self) {
        let change = *self.pair.ended.last().unwrap();
        let during = self.pair.staged.last().expect("a staging for every change");
        let grown = during.unpriced_growth(&change);
        let levels: Vec<String> = during
            .bytes
            .iter()
            .map(|(level, (least, most))| {
                let name = self.name_of(*level);
                let grew = mib(most - least);
                format!("{name} {:.1} to {:.1}, +{grew:.1}", mib(*least), mib(*most))
            })
            .collect();
        let WeighedChange {
            projected_bytes,
            peak_bytes,
            ..
        } = change;
        let begun = self.change.expect("it was seen under way");
        println!(
            "  {:?} of {}'s {:?} pools: held {:.1} before, projected {:.1}, peak {:.1} of {:.1} \
             MiB; {:.1} past its projection, with {:.1} more in levels' own streaming staging \
             ({}); {}",
            change.cause,
            self.name_of(change.change.set.lifetime()),
            change.change.pools,
            mib(begun.held),
            mib(projected_bytes),
            mib(peak_bytes),
            mib(GPU_MEMORY_TARGET_BYTES),
            mib(peak_bytes.saturating_sub(projected_bytes)),
            mib(grown),
            levels.join(", "),
            begun.took(),
        );
        // Seen within its frames too, where a drain gives back what it took.
        let levels = during.bytes.iter();
        let seen: Vec<_> = levels
            .map(|(&level, &(_, most))| (self.name_of(level), most))
            .collect();
        for (level, most) in seen {
            self.most.see_staging(level, most);
        }
        let past = peak_bytes as i64 - projected_bytes as i64;
        self.most.past_projection = Some(past).max(self.most.past_projection);
        assert!(peak_bytes <= GPU_MEMORY_TARGET_BYTES, "{change:?}");
    }

    /// A change of a level alone, which nothing weighs.
    pub(super) fn tell_unweighed(&self, begun: Begun) {
        println!(
            "  unweighed, to {:?}: held {:.1} before, peak {:.1} MiB; {}",
            self.sizes_now(),
            mib(begun.held),
            mib(begun.peak),
            begun.took(),
        );
    }

    fn name_of(&self, level: Lifetime) -> &'static str {
        let named = self.named.iter().find(|(set, _)| set.lifetime() == level);
        named.map_or("another level", |(_, name)| name)
    }

    pub(super) fn tell_most(&self) {
        let staging = self.most.staging.iter();
        let staging = staging.map(|(name, &bytes)| format!("{name} {:.1}", mib(bytes)));
        let signed = |bytes: i64| bytes as f64 / f64::from(1 << 20);
        println!(
            "over the crossing: {:.1} MiB left under the target at the least ({:.1} with all that \
             levels share); a change's peak against its projection, {:+.1} at the most; levels' \
             own streaming staging, {}",
            signed(GPU_MEMORY_TARGET_BYTES as i64 - self.most.held as i64),
            signed(GPU_MEMORY_TARGET_BYTES as i64 - self.most.held_shared as i64),
            signed(self.most.past_projection.expect("the guard let some start")),
            staging.collect::<Vec<_>>().join(", "),
        );
    }
}
