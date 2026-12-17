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
