---
status: active
branch: prog/follow-ups/f527-greensummit-version-route-names-covered-gates
repos: [greensummit]
ticket: decisions:follow-ups/f527-greensummit-version-route-names-covered-gates
adrs: [decisions:ADR-0110, decisions:ADR-0080]
plan-id: p-01MB7KW78TM16FM454QJXJFXN8
---
# The trail names gates per route

## Review panel

👉 **Decide:** none — approve if one trail line per route, and a breaking error variant that names its file, are right.
📍 greensummit · 3 phases · 1 merge candidate · 970 words · next: Phase 1. Panel: architect, backend, lang:rust, po, tui, unix (sonnet-5-6).
**Changed by review:** the version key line follows the version route alone; the error lists its causes; the break is marked.
**Verdicts:** 3 approve, 3 approve-with-changes; 4 carried; words 800 → 970 (×1.21); codex: 1 carried.
📄 Full reviews: [reviews](2027-01-01-trail-names-gates-and-manifests.reviews.md)

## Picture

```
 a block signed on another tree: gates "lint test"
   |
   +-- lint: same input fingerprint --+
   |                                  |
   +-- test: same version form -------+
                                      v
 today            covered by S on P (by version form): lint test
 after this plan  covered by S on P (by input fingerprint: lint)
                  covered by S on P (by version form: test)
```

A block covered by two routes used to get one line naming one route; it now
gets one line per route, each naming the gates that route covered.

## Goal

ADR-0110 needs the trail to say which gates each route covered. Three defects
hide that or blur it today: one label for a whole mixed block, a manifest
error that does not say which file closed the version route, and two untested
edges of the per-leg record, one of which accepts a cut-off list.

## Non-goals

- No change to which gates are covered, to `covered=`, `gates=` or any other
  machine output, nor to the lines for a matching tree or canonical tree.
- `verify.sh` still never grants the version route.
- No release here: the entry waits under `## Unreleased`.

## Code review
- greensummit: backend, lang:rust, unix, tui

## Behaviour

- **One line per route** (`src/verify.rs`). In a block of another tree with
  another canonical tree, the gates covered by fingerprint and by version form
  are reported apart, fingerprint first, each only when it covered a gate:
  - same platform: `covered by <signer> on <platform> (by input fingerprint: <gates>)`
    and `covered by <signer> on <platform> (by version form: <gates>)`;
  - other platform: `attested on <platform> by <signer> (by input fingerprint: <gates>), this leg is <want>`
    then `attested on <platform> by <signer> (by version form: <gates>), this leg is <want>`,
    each plus `; accepted anywhere: <gates>` holding only the gates of that route.
  A gate both routes would cover is named under the fingerprint only, since
  the version route is asked only for what is left.
  The `version form <v>, key <k>` line is printed only when a gate covered by
  version form counted (on another platform: was accepted anywhere). A test
  accepts only `lint` anywhere and asserts that line is absent.
- **The bash verifier says the same** (`verify.sh`): its fingerprint lines take
  the same shape, so a log reads alike from either implementation.
- **The manifest is named** (`src/fingerprint.rs`).
  `Error::UnreadableManifest` becomes `Error::UnreadableManifest { path: String }`,
  displayed as `the manifest <path> cannot be read unambiguously (missing, not a regular file, over 1 MiB, not UTF-8 or malformed)`. Every place
  that raises it holds the path: a declared file missing or not regular, a
  symlinked manifest, one unreadable, over 1 MiB, not UTF-8 or malformed. The
  verifier's `no version form here (…)` and the producer's `no version form: …`
  already print the error, so both name the file with no further change. A path
  git would quote (control characters, non-ASCII) never reaches this error, so
  a file name cannot forge a log line.
- **A cut-off `gates=` is refused** (`reuse/reuse.sh`). Word splitting drops a
  trailing empty field, so `gates=build:<sha>,` is read today as `build`. It
  becomes a malformed notice: `ran: run <id> has a malformed greensummit-leg
  annotation`, and the gates run. Leading and doubled commas already do this.
- **The 64-character limit is pinned** by tests; the code already holds it.

Changing the variant breaks a caller that matches on it by name. The enum is
`#[non_exhaustive]`, no repository of the fleet names the variant, and the
changelog says it. It is still a SemVer-major change of a published library:
the `## Unreleased` entry marks it breaking, so the release picks the version
knowingly.

## Phases
- [ ] Phase 1 — trail and manifest error: `src/verify.rs`, `src/fingerprint.rs`,
  `src/tests.rs`, `tests/version.rs`, `verify.sh`, `tests/conformance.sh`
- [ ] Phase 2 — the record's edges: `reuse/reuse.sh`, `tests/reuse.sh`
- [ ] Phase 3 — docs: `SPEC.md`, `CHANGELOG.md`

## Decision log
- 2027-01-01 — the variant carries the path, rather than a second variant
  beside it, because the ticket asks for it and nothing matches on the old one
  (decided-by: agent (ADR-0080)).
- 2027-01-01 — `verify.sh` changes its fingerprint wording too, because two
  wordings for one route would make a log harder to read (decided-by: agent
  (ADR-0080)).
- 2027-01-01 — f524 (#17) edits other lines of `reuse/reuse.sh` and the same
  changelog section; whichever merges second rebases.

## Verification
- Phase 1: the negative assertions in `tests/version.rs` match `by version form` (no parentheses), since the old literal can no longer occur.
- Phase 1: a test in `tests/version.rs` signs `lint test`, with `lint` declared
  and unchanged and `test` version-exempt, then bumps the version → both gates
  covered; the trail holds both new lines, fingerprint first, and no other
  `covered by`. `lint` is version-exempt too, and is named only on the
  fingerprint line.
- Phase 1: the same block read on another platform with `test` accepted
  anywhere → only the version-form line ends `; accepted anywhere: test`.
- Phase 1: a malformed `fixtures/bad/Cargo.toml` → the error carries that path,
  and the trail's `no version form here` line names it. The existing
  `UnreadableManifest` assertions in `src/tests.rs` name the exact path (no
  `{ .. }`), and new cases cover a symlinked and a non-UTF-8 manifest below the root.
- Phase 1: a conformance fixture covered by fingerprint → the line reads
  `(by input fingerprint: test)` from both implementations; the same fixture read on
  another platform, with and without `--anywhere test`, gives the same
  `attested on` line from both.
- Phase 2: a 64-character name is recorded and read back; 65 exits 2 with
  `64 characters` on stderr.
- Phase 2: `gates=build:<sha>,` → `reused=false`, malformed. Without the guard
  this test fails.
- All: `make check` exits 0; a real repository driven by hand through
  `greensummit` shows the two lines.

## Outcome

## Handoff

2027-01-01, held after the implementation commit.

- All three phases and the carried review items are in the `feat(verify)`
  commit. relais run `run-663f9a02c34d4-b1c5` ended `cancelled` (the worker's
  20 min wall, on a loaded host); its own successor `run-663f9e7fb5d1c-f628`
  verified the same patch with `make check`, reviewed it with no finding and
  ended `accepted`. The ticket is held because the first run was not accepted.
- After that, the branch was rebased on main with f524 (#17). Only the pack and
  `CHANGELOG.md` conflicted. On the rebased tree `make reuse-test lint` passes;
  the full `make check` was not repeated by hand.
- Next: rebase once `chore/release-2.2.0` (#18) merges, keeping this entry under
  `## Unreleased` and not under 2.2.0; do the three by-hand checks of
  Verification; run worktree-task F4b (implementation-review, backend,
  lang:rust, unix, tui); close the plan; open the pull request and merge on
  green; then close the ticket in decisions.

<!-- panel: repos=greensummit adds=contract reviewers=architect,backend,lang:rust,po,tui,unix body-sha=4d65283556ef -->
