// Sampled strength shapes shared by emissive volumes and material glow.
// See: context/lib/scripting.md §7
// Fixed 8-step irregular pattern in [0, 1] — the curve fog and lights flicker with.
const FLICKER_PATTERN: ReadonlyArray<number> = [
  0.95, 0.40, 1.00, 0.72, 0.15, 0.88, 0.30, 0.65,
];

// 17 samples (16 + 1 wrap): the engine samples linearly, treating N samples
// as N-1 intervals on [0, 1]; the wrap sample closes the last interval so the
// sine runs back to its start rather than snapping.
export function __glowPulseSamples(min: number, max: number): number[] {
  const SAMPLES = 16;
  const lo = Math.min(min, max);
  const hi = Math.max(min, max);
  const mid = (lo + hi) * 0.5;
  const amp = (hi - lo) * 0.5;
  const out: number[] = new Array(SAMPLES + 1);
  for (let i = 0; i <= SAMPLES; i++) {
    const theta = (i / SAMPLES) * Math.PI * 2;
    out[i] = mid + amp * Math.sin(theta);
  }
  return out;
}

export function __glowFlickerSamples(min: number, max: number): number[] {
  const lo = Math.min(min, max);
  const hi = Math.max(min, max);
  const span = hi - lo;
  return FLICKER_PATTERN.map((t) => lo + t * span);
}
