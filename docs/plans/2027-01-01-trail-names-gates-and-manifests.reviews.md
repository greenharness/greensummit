# Full reviews: the trail names gates per route

Round 1 on body `4bcc21701fb2`, round 2 on `4d65283556ef`. All seats ran on sonnet.

| seat | round 1 | round 2 |
|---|---|---|
| backend | approve-with-changes (53k, 88 s) | approve-with-changes (43k, 30 s) |
| lang:rust | approve-with-changes (69k, 87 s) | approve (37k, 33 s) |
| tui | approve-with-changes (44k, 47 s) | approve (28k, 19 s) |
| unix | approve-with-changes (50k, 71 s) | approve (23k, 17 s) |
| architect | seated by `adds=contract` | approve-with-changes (44k, 38 s) |
| po | seated by `adds=contract` | approve-with-changes (28k, 36 s) |
| codex | | approve-with-changes |

Round 1, accepted: `adds=contract` (backend 1); the `version form …, key …`
line follows the version route's own accepted gates (backend 2, rust 2);
negative assertions that would have gone vacuous (rust 1, unix 2); a gate of
both routes tested (rust 3); other-platform lines spelled and tested in both
verifiers (rust 4, tui 1, tui 3); exact paths in tests (rust 5); the break
marked for the release (rust 6); the causes in the message (tui 2).
Rejected: keep `(by version form): <gates>` (unix 1), because the ticket's
acceptance fixes `(by version form: <gates>)`.

Carried into implementation: a lint-only `--anywhere` check on `, key `
(backend 1, round 2); `#[non_exhaustive]` on the variant (architect 1); one
real-input check per behaviour of the Goal (po 1); the changelog says who sees
the change (po 2); the reader's own 64-character limit tested with a forged
annotation beside a valid gate (codex 1).
