// Shared forward-scattering phase function (binding-agnostic): fog and additive
// sprites lean their light by this one shape, on one scatter-bias scale.
// See: context/lib/rendering_pipeline.md §7.4, §7.5

const PI: f32 = 3.141592653589793;
// The `g` a scatter bias of 100 means. Bias scales to it linearly.
const HG_MAX_G: f32 = 0.9;

// Henyey-Greenstein phase: the standard cheap, single-parameter scattering lobe
// for fog/aerosol media — `g` alone shapes forward bias, so it maps directly
// onto the authored `scatter_bias` with no extra coefficients to bake.
// `cos_theta` is 1 where light keeps its direction: looking straight at the
// light through the medium.
fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let clamped_g = clamp(g, 0.0, HG_MAX_G);
    let g2 = clamped_g * clamped_g;
    let denom = 1.0 + g2 - 2.0 * clamped_g * clamp(cos_theta, -1.0, 1.0);
    return (1.0 - g2) / (4.0 * PI * pow(max(denom, 1.0e-4), 1.5));
}
