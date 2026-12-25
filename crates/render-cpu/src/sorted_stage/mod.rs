// Draw order for flat translucent surfaces, glass and fluid alike: where two
// share a pixel, the one nearer the eye there draws over the other.
// See: context/lib/rendering_pipeline.md §7.3a

//! A unit is flat: a plane and the convex pieces lying in it. That is what
//! makes a whole-unit order decidable. Two flat units that share a pixel are
//! settled there by their planes and the eye, never by where their centres
//! sit, so a long pane beside the eye and a short one behind it order right.
//!
//! [`SortedStageOrder::begin`], one [`SortedStageOrder::push`] per unit, then
//! [`SortedStageOrder::resolve`], each frame. Push order is the stable index
//! every tie falls back to, so push a level's units in one fixed order.
//!
//! Cost: `n * (n - 1) / 2` pair tests for `n` units on screen, 19 900 at 200,
//! most dropped by a screen-box compare. A unit of several pieces pays per
//! piece pair whose boxes meet. The graph walk is `n * n / 64` words. Every
//! buffer is kept, so a warm order allocates nothing.

mod graph;
mod order;
mod outline;
mod pair;
mod view;

pub use order::{SortedStageOrder, SortedUnit};
pub use outline::UnitOutline;
pub use view::StageView;

#[cfg(test)]
mod oracle_tests;
#[cfg(test)]
mod tests;
