// The first-person weapon as this frame draws it.
// See: context/lib/movement.md §1

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the viewmodel draw does not read the weight yet")
)]
pub(crate) mod motion;
