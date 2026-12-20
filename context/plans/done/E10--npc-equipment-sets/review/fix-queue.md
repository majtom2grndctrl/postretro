# First review-wave fix queue

S01 and S02 are complete after focused fixes and independent bounded confirmations. All four findings from this wave are resolved; this is not approval of the remaining feature slices.

| Finding | Fix | Confirmation |
|---|---|---|
| S01-CV-01 | Added valid leaf animation names and matching mesh states/defaults in both complete equipment examples. | Native complete examples: 1 test passed, 0 failed; S01 verifier independently confirmed the inputs and fix. See [native report](S01-native-validation.md) and [verifier addendum](S01-verifier.md). |
| S02-HD-01 | A108 scope now references the recorded CAP1 measurement and preserves non-gating status. | S02 independent live-line confirmation. |
| S02-HD-02 | Active plan preamble describes recorded focused proof/results, with final review/preflight and manual gates pending. | S02 independent live-line confirmation. |
| S02-HD-03 | PENDING / MANUAL glossary now says no completed manual result; it no longer denies the measurement. | S02 independent live-line confirmation. |

S02 finished its previously unread full brief/research and required context; its report addendum closes the context gap. No production source changed. Native proof inputs and the removed temporary integration harness can be recreated from [the durable reproduction script](S01-native-reproduce.py); no unique continuation information depends on scratch storage. No full workspace suite/preflight ran.

Next: S03–S28 panels and three seam tracers. Existing exact lens packets are reproducible from triage/scope and the review-panel skill. Root owns plan/status/commits; independent reviewers own findings. Preserve the three blocking M01–M03 owner proofs and explicit landing approval.

## S03 review wave — 2026-12-17

All three independent lenses completed full context and all 25 paths / 1,477 changed lines, with no code findings or coverage gaps. Three comment drifts were deduplicated: red S03-HD-01 (controller header), red S03-HD-02 (local projectile Arc rationale), and green S03-CT-CD01 / AT-CD01 (skipped-holder exception, agreement two). Preserve these comment-drift severities without treating them as runtime defects.

Separate Luna medium file workers corrected all three comments and self-checked comment-only diffs. Original breadth/tracer reviewers independently confirmed their fixes, with no residual mismatch. The Luna low gate confirmed every Rust diff line is a documentation comment, git diff --check passed, and cargo fmt --check passed. After the quota pause, CARGO_INCREMENTAL=0 cargo check -p postretro-ai --tests passed (exit 0, default dev profile, 1m 10s). The S03 focused loop is complete. No runtime retest is required for these comment-only changes; no full suite/preflight ran.

See S03-summary.md, the three lens reports/addenda, and S03-fix-validation.md. Next after that one compile gate: S04–S28 panels and three seam tracers. All manual and landing gates remain open.

## S04 review wave — 2026-12-17

All three independent lenses completed the exact 197-line switching scope and required context without gaps. Tracer found one yellow executable producer/consumer bug, S04-CT-01: the old draw entry's invalidation survives an accepted different-target graph retarget and clears the fresh clip owner in settle_switch, causing timer-driven swap before the new event. Breadth/adversarial no-findings outcomes remain recorded; they do not override the specific composed sequence. No owner-contract change is needed. See S04-summary.md and tracer report.

A Sol high edit-only worker owns the smallest caller fix and an actual graph-path regression, preserving captured lower timing, new event ownership, full incoming raise and existing refusal/fallback/script controls. Resolved: old caller plus new real-graph regression reproduced the expected ownership assertion failure. Fixed caller passed AI check, 20 runtime module tests, one separate fallback test, fmt and diff checks. Original tracer independently confirmed fix/test adequacy and no residual mismatch. See S04-fix-validation.md and tracer addendum.
