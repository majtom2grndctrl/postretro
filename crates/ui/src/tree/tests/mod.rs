// Colocated tests for the retained UI tree, split by topic. Shared fixtures and
// builders live in `common`; each topic module pulls them in via
// `use super::common::*;`. Test infrastructure only — see
// context/lib/testing_guide.md §4.

mod common;

mod aspect;
mod background;
mod bar;
mod binding;
mod border;
mod focus;
mod font_weight;
mod gating;
mod image;
mod layout;
mod local_state;
mod mask;
mod predicate_compare;
mod ring;
mod scroll;
mod slider;
mod snapped_text;
mod style_ranges;
mod text_shadow;
mod theming;
mod tween_panel;
mod tween_text;
mod value_text;
mod visibility;

mod life_state;
