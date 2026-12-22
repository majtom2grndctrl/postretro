// The first-person weapon as this frame draws it.
// See: context/lib/movement.md §1

pub(crate) mod asset;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the viewmodel draw does not read the weight yet")
)]
pub(crate) mod motion;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod transform;
