//! One frame's drain step: every load's and resource's ready items, admitted once.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use super::drain_budget::{
    DrainBytesOverflow, DrainItem, LoadItem, MAX_INSTALL_DECODED_BYTES_PER_DRAIN, admit_drain,
};
use super::load::LoadRank;
use super::request::StreamResource;

/// The merged ready list of one drain. Each load's streamed resources offer
/// their ready items through [`Self::offers`], [`Self::admit_within`] orders
/// and admits them once against the frame's one budget, and each resource then
/// takes its own load's admitted prefix from [`Self::share`].
///
/// Held for the session and reused across drains, so a steady drain with
/// nothing ready allocates nothing.
#[derive(Debug, Default)]
pub(crate) struct SharedDrain {
    items: Vec<LoadItem>,
    admitted: usize,
}

/// Where one load's resources offer their ready items.
#[derive(Debug)]
pub(crate) struct LoadOffers<'a> {
    load: LoadRank,
    items: &'a mut Vec<LoadItem>,
}

impl LoadOffers<'_> {
    pub(crate) fn offer(&mut self, item: DrainItem) {
        self.items.push(LoadItem {
            load: self.load,
            item,
        });
    }
}

/// One load's part of the latest admission. Another load's equal keys are
/// never in it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoadShare<'a> {
    load: LoadRank,
    admitted: &'a [LoadItem],
    left_behind: &'a [LoadItem],
}

/// One resource's share of a load's admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ResourceAdmission {
    pub(crate) admitted: usize,
    pub(crate) bytes: u64,
    /// The resource offered ready work this drain left behind.
    pub(crate) left_behind: bool,
}

impl<'a> LoadShare<'a> {
    fn of(
        self,
        items: &'a [LoadItem],
        resource: StreamResource,
    ) -> impl Iterator<Item = &'a DrainItem> {
        items
            .iter()
            .filter(move |item| item.load == self.load && item.item.rank.resource() == resource)
            .map(|item| &item.item)
    }

    /// The load's admitted keys of `resource`, in admission order.
    pub(crate) fn admitted_keys(self, resource: StreamResource) -> impl Iterator<Item = u32> + 'a {
        self.of(self.admitted, resource).map(|item| item.rank.key())
    }

    pub(crate) fn admission(self, resource: StreamResource) -> ResourceAdmission {
        let mut share = ResourceAdmission::default();
        for item in self.of(self.admitted, resource) {
            share.admitted += 1;
            share.bytes += item.bytes;
        }
        share.left_behind = self.of(self.left_behind, resource).next().is_some();
        share
    }
}

impl SharedDrain {
    /// Starts a drain: forgets the previous drain's items, keeps capacity.
    pub(crate) fn begin(&mut self) {
        self.items.clear();
        self.admitted = 0;
    }

    pub(crate) fn offers(&mut self, load: LoadRank) -> LoadOffers<'_> {
        LoadOffers {
            load,
            items: &mut self.items,
        }
    }

    /// [`Self::admit_within`] the in-play budget.
    #[cfg_attr(
        not(feature = "capture"),
        allow(dead_code, reason = "production drains through `admit_within`")
    )]
    pub(crate) fn admit(&mut self) -> Result<(), DrainBytesOverflow> {
        self.admit_within(MAX_INSTALL_DECODED_BYTES_PER_DRAIN)
    }

    /// Orders every offered item on the shared scale and admits the leading
    /// items that fit `budget`: one budget and one always-admitted first item
    /// for the frame, however many loads offered.
    pub(crate) fn admit_within(&mut self, budget: u64) -> Result<(), DrainBytesOverflow> {
        self.admitted = admit_drain(&mut self.items, budget)?.admitted;
        Ok(())
    }

    pub(crate) fn share(&self, load: LoadRank) -> LoadShare<'_> {
        let (admitted, left_behind) = self.items.split_at(self.admitted);
        LoadShare {
            load,
            admitted,
            left_behind,
        }
    }

    /// The latest admission's items in admission order, and how many of
    /// them led in: the walk measurement's view of where the cut fell.
    #[cfg(test)]
    pub(crate) fn ordered_items(&self) -> (&[LoadItem], usize) {
        (&self.items, self.admitted)
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.items.capacity()
    }
}

#[cfg(test)]
#[path = "shared_drain_tests.rs"]
mod tests;
