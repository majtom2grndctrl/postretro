// Family claims: a thread-local stack of scopes that charges creations to a family and lifetime.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::cell::RefCell;
use std::marker::PhantomData;

use crate::row::{Claim, Family, Lifetime};

thread_local! {
    static CLAIMS: RefCell<Vec<Claim>> = const { RefCell::new(Vec::new()) };
}

/// Opens a family scope on this thread: every ledger row recorded on this
/// thread until the guard drops takes `family` and `lifetime`. Scopes nest;
/// the innermost wins. Work moved to another thread carries its claim and
/// opens it there.
#[must_use = "the claim lasts only while the guard lives"]
pub fn scope(family: Family, lifetime: Lifetime) -> ClaimGuard {
    let depth = CLAIMS.with(|claims| {
        let mut claims = claims.borrow_mut();
        claims.push(Claim { family, lifetime });
        claims.len()
    });
    ClaimGuard {
        depth,
        _not_send: PhantomData,
    }
}

/// [`scope`] over a claim carried from elsewhere: an upload job opens its
/// submitter's claim on the upload thread, and a pool growth opens the claim
/// of the generation it replaces.
#[must_use = "the claim lasts only while the guard lives"]
pub fn scope_claim(claim: Claim) -> ClaimGuard {
    scope(claim.family, claim.lifetime)
}

/// Opens `family` under the lifetime of the scope already open on this
/// thread, or `device` with none. A subsystem's constructor names its
/// family; whoever calls it decides how long what it builds lives (a level
/// build opens the set's lifetime first).
#[must_use = "the claim lasts only while the guard lives"]
pub fn family(family: Family) -> ClaimGuard {
    let lifetime = current_claim().map_or(Lifetime::Device, |claim| claim.lifetime);
    scope(family, lifetime)
}

/// Opens `lifetime` under the family of the scope already open on this
/// thread, or `unclaimed` with none: a creation inside it that no inner
/// family scope claims still reads in `unclaimed`, with the lifetime it was
/// made under.
#[must_use = "the claim lasts only while the guard lives"]
pub fn lifetime(lifetime: Lifetime) -> ClaimGuard {
    let family = current_claim().map_or(Family::Unclaimed, |claim| claim.family);
    scope(family, lifetime)
}

/// The innermost claim open on this thread, if any.
pub fn current_claim() -> Option<Claim> {
    CLAIMS.with(|claims| claims.borrow().last().copied())
}

/// Closes its scope on drop. Bound to the thread that opened it.
#[derive(Debug)]
pub struct ClaimGuard {
    depth: usize,
    _not_send: PhantomData<*const ()>,
}

impl Drop for ClaimGuard {
    fn drop(&mut self) {
        // Truncating to the depth below this guard also closes any inner
        // scope a caller leaked past it, so the stack never outlives its
        // guards.
        CLAIMS.with(|claims| claims.borrow_mut().truncate(self.depth - 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_scope_reads_no_claim() {
        assert_eq!(current_claim(), None);
    }

    #[test]
    fn nested_scopes_take_the_innermost_and_restore_on_drop() {
        let outer = scope(Family::Sh, Lifetime::LevelSet(1));
        assert_eq!(current_claim().unwrap().family, Family::Sh);
        {
            let _inner = scope(Family::Staging, Lifetime::Device);
            assert_eq!(
                current_claim(),
                Some(Claim {
                    family: Family::Staging,
                    lifetime: Lifetime::Device,
                })
            );
        }
        assert_eq!(
            current_claim(),
            Some(Claim {
                family: Family::Sh,
                lifetime: Lifetime::LevelSet(1),
            })
        );
        drop(outer);
        assert_eq!(current_claim(), None);
    }

    #[test]
    fn dropping_an_outer_guard_first_closes_the_inner_scope_too() {
        let outer = scope(Family::Fog, Lifetime::Device);
        let inner = scope(Family::Ui, Lifetime::Device);
        drop(outer);
        assert_eq!(current_claim(), None);
        drop(inner);
        assert_eq!(current_claim(), None);
    }

    #[test]
    fn family_inherits_the_open_lifetime_and_lifetime_the_open_family() {
        {
            let _device = family(Family::Ui);
            assert_eq!(
                current_claim(),
                Some(Claim {
                    family: Family::Ui,
                    lifetime: Lifetime::Device,
                })
            );
        }
        let _level = lifetime(Lifetime::LevelSet(9));
        assert_eq!(
            current_claim(),
            Some(Claim {
                family: Family::Unclaimed,
                lifetime: Lifetime::LevelSet(9),
            })
        );
        {
            let _sh = family(Family::Sh);
            assert_eq!(
                current_claim(),
                Some(Claim {
                    family: Family::Sh,
                    lifetime: Lifetime::LevelSet(9),
                })
            );
            let _cache = lifetime(Lifetime::Device);
            assert_eq!(
                current_claim(),
                Some(Claim {
                    family: Family::Sh,
                    lifetime: Lifetime::Device,
                })
            );
        }
        let carried = Claim {
            family: Family::Lightmap,
            lifetime: Lifetime::LevelSet(2),
        };
        let _carried = scope_claim(carried);
        assert_eq!(current_claim(), Some(carried));
    }

    #[test]
    fn a_scope_on_one_thread_is_invisible_on_another() {
        let _claim = scope(Family::Models, Lifetime::LevelSet(4));
        let seen = std::thread::spawn(current_claim).join().unwrap();
        assert_eq!(seen, None);
        assert_eq!(current_claim().unwrap().family, Family::Models);
    }
}
