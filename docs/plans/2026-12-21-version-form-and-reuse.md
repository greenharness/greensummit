---
status: active
branch: prog/follow-ups/f340-greensummit-version-form-and-reuse
repos: [greensummit]
ticket: decisions:follow-ups/f340-greensummit-version-form-and-reuse
adrs: [ADR-0110, ADR-0087, ADR-0073, ADR-0080]
canonical: decisions:docs/plans/2026-12-13-ci-reuses-pr-and-version-proof.md
phases: [2]
---
<!-- panel: adds=contract -->
# greensummit ships the version form and the reuse sub-action

Phase 2 of the canonical plan. `adds=contract`: another repository (greengate,
relais, the fleet) consumes the new spec directives, the signed line and the
action.

## Goal

ADR-0110 (`ci.attested-skip` version route, `ci.pr-proof-reuse`) needs, in
greensummit: the version form; `@version-exempt` and `@version-files`; a signed
`canon-version <fp>` payload line with its verifier route; a per-leg record; a
`reuse/` sub-action beside `sign/` emitting the same `gates` list; a new tag.

## Decisions (decided-by: agent, ADR-0080)

- **Version form** (`fingerprint::version_form`): the canonical text
  (`canon_text`, plans zeroed) with, per file, the blob oid replaced by the
  oid of the blanked content, and the root `CHANGELOG.md` oid zeroed
  (existence kept). Files read: every tracked `Cargo.toml`
  (`[workspace.package]`/`[package]` `version`, `=X` requirements on workspace
  members), source-less `Cargo.lock` `[[package]]` stanzas, root
  `package.json` `version`, each `@version-files` JSON's top-level `version`.
  The version string is blanked to `@@VERSION@@`. It exists only when every
  blanked field holds one and the same string, valid semver (SemVer 2.0, no
  leading `v`), found unambiguously (a field twice, a malformed manifest, an
  unreadable blob, a file over 1 MiB: no form). Zero blanked fields: no form.
  The form is the git hash of the resulting text.
- **Directives**: `@version-exempt <gate>…` and `@version-files <path>…`
  (paths obey the spec's path rules, at most 64). Both are only read when the
  whole spec is valid; both leave the canonical route open (a spec holding
  only directives declares no gate); `@plan-exempt off` closes the version
  route. A spec that names a `@version-exempt` gate absent from the declared
  gates is still valid (the gate may be fingerprint-less).
- **Signed line**: `canon-version <oid>`, after `canon`, before the producer
  line, written only when the canonical route is open and a form exists.
  Two blank-separated fields, first occurrence wins. A verifier that does
  not know it ignores the line (fields are read by prefix); a verifier that
  does not know `@version-exempt` finds the spec invalid and runs the gate
  (ADR-0110, Consequences). Both directions are tests.
- **Verifier route**: a gate of a verified block is covered when the block's
  `canon-version` equals `version_form` of the checked-out tree, the gate is
  in the checked tree's valid `@version-exempt`, and the canonical route is
  open. Reported `(by version form)`. Looked up under a key
  `greensummit-version <fp>` in the inputs ref, after `Kc`, inside the same
  64-verification budget.
- **`verify.sh` is the fallback, not a second implementation of the route**:
  it never grants the version route (it reads `@version-exempt` as an invalid
  directive, so it runs the gate) and ignores the new line. The conformance
  fixtures of the route run against the binary only.
- **Where a leg records its tree and gates** (the panel's open question):
  a workflow command notice, `::notice title=greensummit-leg::tree=<T>
  platform=<p> gates=<name>:<cmd-sha256>[,…]`, printed by the `reuse` sub-action's `record`
  mode (gates given as `name=command`, hashed) as the leg's last step. A notice annotation belongs to the job's check
  run, created by the forge's own CI app (`github-actions`), and is read back
  with `GET /check-runs/{id}/annotations`; a pull request's code cannot
  create a check run under that app, and an annotation rides the run it is
  printed in, so the tree is the one that run checked out (for a
  `pull_request` run, `git rev-parse HEAD^{tree}` of the merge ref). Rejected:
  an artifact (not tied to a check run, a second API), a commit status (not
  bound to a workflow run), a note (a pull request holds no key).
- **`reuse/action.yml`**: inputs `leg`, `workflow`, `job`, `platform`,
  `gates`, `token`; it runs `reuse/reuse.sh` (bash with `gh` and `jq`, not a Rust command, so the action needs no binary fetch), which lists the merged
  pull request's head's check runs for the same workflow path, job name and
  platform, takes the newest completed, requires conclusion `success`, app
  `github-actions` and a `greensummit-leg` annotation whose tree equals the
  checked-out tree, and outputs `gates` (the same list shape as the verify
  step: the gates that leg recorded) plus `reused` and a summary line
  `reused <leg> from run <id>` or `ran: <reason>`. Any read it cannot make
  or match is `ran:`, empty `gates`. GitHub only.
- **Release**: version 2.1.0 (separate release PR), tag `v2.1.0` (a new tag; the floating `v2` is
  not moved by this plan). Cut through the repository's own release flow.

- **Version bump**: not in this PR; the release is its own `chore/release-2.1.0`
  PR (the repository's prepare-release flow, ADR-0037).

## Non-goals

No change to greengate, relais or any template (phases 3 to 6); no Forgejo
`reuse`; no moving of `v2`.

## Code review
- greensummit: none — the backend and unix profiles reviewed this branch in six rounds; the last round's findings (record's gate-name check, trailing comma, the action's exit 2, an anywhere test) are fixed in the final commit, and a seventh round of the same profiles would only re-read nits

## Phases
- [x] Phase 1 — `src/spec.rs`, `src/fingerprint.rs`, `src/format.rs`,
  `src/produce.rs`, `src/verify.rs`, `src/version.rs`,
  `tests/version.rs`, `tests/vectors/*`, `tests/*.sh`, `SPEC.md`: form,
  directives, line, route
- [x] Phase 2 — `reuse/action.yml`, `reuse/reuse.sh`, `tests/reuse.sh`, `tests/fake/gh`, `Makefile`, `README.md`, `CHANGELOG.md`: the sub-action
- [ ] Phase 3 — release (its own `chore/release-2.1.0` PR): `Cargo.toml`, `Cargo.lock`, `RELEASE`, tag `v2.1.0` pushed

## Implementation review
- implementation-review (opus): approve-with-changes, 9 findings. Fixed: plan
  names the binaries really tested (1.x frozen ones, not 2.0.0); the two
  weak version tests rewritten (a spec naming another gate from the start; a
  verifier tree that opted out); job name URL-encoded and globbing off in
  `reuse.sh`; an empty `gates=` has its own reason; a `[package]` table opened
  twice has no form; phases ticked.

## Verification
(Observed 2026-12-21: after the whole-branch review's fixes `cargo test` and `make lint` exit 0 (the version tests: `tests/version.rs`, 8 pass, `make reuse-test` 25 cases pass incl. record-refuses-a-bad-name and another-workflow, the control covers `test` (by version form), the opt-out covers nothing; negative fixtures in `src/tests.rs`: `an_invalid_version_has_no_form`, `a_malformed_or_ambiguous_manifest_has_no_form`, `a_half_bump_*`). Earlier, on b04a727: `cargo test --test version`: the control covers `test` (by version form), the opt-out covers nothing; the push gates (`greengate land`) run the full suite on the pushed head. Earlier: relais verification of phase 1, `make check` exit 0 in 1078 s; after the review fixes `cargo test`, `make lint` and `make reuse-test` exit 0 on the branch. `make conformance` and `make compat` ran in that `make check`; the old-verifier legs are `make compat` (frozen 1.x verifiers) and `tests/version.rs` (new verifier, block with no `canon-version`).)
- `make check` exits 0
- negative fixtures: an invalid version, a malformed manifest, a change
  outside the fields, two version strings, a non-version byte changed: no
  form or a different form
- an old verifier (`tests/compat/verify-1.5.1.sh` and the frozen 1.x binaries
  of `make compat`, plus `verify.sh`) against a new signer: the new line is ignored, a spec
  with `@version-exempt` runs the gate; a new verifier against an old signer
  (no `canon-version`): the version route does not cover, the gate runs
