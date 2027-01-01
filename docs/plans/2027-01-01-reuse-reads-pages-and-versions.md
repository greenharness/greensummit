---
status: done
branch: prog/follow-ups/f524-greensummit-reuse-pagination
repos: [greensummit]
ticket: decisions:follow-ups/f524-greensummit-reuse-pagination
adrs: [decisions:ADR-0110, decisions:ADR-0080]
plan-id: p-01MB7G0PMHVPKHGHW2B1TFMTX2
---
# reuse.sh reads every page and compares tool versions

## Review panel

👉 **Decide:** none — approve if versions passed in by both sides, refusing reuse when they differ, are the right record.
📍 greensummit · 4 phases · 1 release · 1102 words · next: Phase 1. Panel: architect, backend, lang:rust, platform, po, tui, unix (sonnet-5-6).
**Changed by review:** real-action wiring test; `/bin` first on PATH for bash 3.2; README pins v2.2.0, since `v2` predates reuse.
**Verdicts:** 6 approve, 1 approve-with-changes; 1 carried; words 892 → 1102 (×1.24).; codex: 2 carried
📄 Full reviews: [reviews](2027-01-01-reuse-reads-pages-and-versions.reviews.md)

## Picture

```
 leg (pull request)                 verify (push to main)
 record --gates --tools             reuse --gates --tools
   |                                  |  check-runs   all pages
   v                                  |  annotations  all pages
 ::notice greensummit-leg             v
   tree= platform= gates= [tools=] -> same tree, platform, tools, command?
                                        yes -> reused=true
                                        no  -> ran: why
```

The leg's notice gains an optional `tools=` field; the reader reads every page
before it counts notices, and refuses a record whose tools differ from its own.

## Goal

`reuse/reuse.sh` must not rerun a proven leg because its notice sat on page
two, must name a broken read as unreadable, must be tested against what GitHub
really returns, and must not let a leg stand for a run made with other tool
versions (ADR-0110 asks for "command, tool version and platform parity").

## Non-goals

- No change to greengate's workflows or templates: they pin v2.1.0 by sha and
  adopt 2.2.0 and `tools` in a follow-up ticket, named in this ticket's
  leftovers, which moves the `record` and `reuse` pins in one change (a 2.1.0
  reader ignores recorded tools).
- No tool detection by the action: the reader often runs in another job, on
  another system, so only the workflow knows both versions.
- The `v2` alias is not moved: that follows a canary. It still names 2.0.0,
  which has no `reuse/`, and an older action only warns about an unknown
  `tools`, so the README and `reuse/action.yml` show `reuse@v2.2.0` and say
  both steps need 2.2.0 or later.

## Code review
- greensummit: backend, unix, platform (tui, lang:rust, architect left out: two reason strings, a version bump, one optional field)

## Behaviour

- **Pages.** Both reads use `gh api --paginate --slurp` with `per_page=100`.
  The answer is one JSON array of pages (checked against the real API: an
  empty list is `[[]]`, a failed page exits non-zero). A failed page is a failed
  read, as today. Exactly one notice over all pages is still required. A `gh`
  older than 2.48, without `--slurp`, fails the read, so the gates run.
- **Count guard.** A `case` on the notice count: empty or non-numeric gives
  `ran: unreadable annotations of run <id>`; `0` gives
  `ran: run <id> has no greensummit-leg annotation`.
- **Tools.** New optional input `tools` (flag `--tools`), one `NAME=VERSION` a
  line, for both modes. `record` appends ` tools=<name>:<version>[,...]`, sorted
  (`LC_ALL=C`), only when given, so a record without tools is byte-identical to
  2.1.0's. Name: the gate-name charset. Version: `[A-Za-z0-9][A-Za-z0-9._+-]*`,
  at most 64 characters. Anything else, an empty version included, is exit 2 in
  `record`, so a failed lookup is never recorded, and in `reuse` answers
  `ran: tool '<line>' is not NAME=VERSION` with exit 0, so the gates run.
- **Comparing.** `reuse` needs the two sorted lists equal. A record without
  tools read with `--tools`, and the reverse, both differ:
  `ran: run <id> recorded tools <a or none>, not <b or none>`. A malformed
  `tools=` is a malformed notice. Order of reasons: tree, platform, tools.
- **Compatibility.** A 2.1.0 reader ignores the field; a 2.2.0 reader without
  `tools` reads a 2.1.0 record as before.

## Stock option

`gh`'s own `--paginate --slurp` pages the reads, so no paging code is written.
For tool versions: none, because GitHub stores nothing about the tools a job
ran, and the notice the field joins is already this action's own.

## Decisions (decided-by: agent, ADR-0080)

- Versions are an input on both sides, not detected: see Non-goals. Both sides
  derive each version from one source, a pin in the tree or the lookup the leg
  installs from; a constant written only into `tools` proves nothing, and the
  README says so.
- Versions are written in clear, not hashed like commands, so the `ran:` line
  names both.
- A reader that passes no tools refuses a record that carries some: one side
  forgotten is a workflow bug, and running the gates is the safe answer.
- The fixture drops whole keys the script never reads (actor, commit,
  repository) from the run; what stays is byte for byte what GitHub returned.
- CI never ran `make reuse-test` nor linted `reuse/reuse.sh`: both are added
  here, or the new tests protect nothing.

## Phases
- [x] Phase 1 — pages, count guard, tools, and their tests: `reuse/reuse.sh`,
  `reuse/action.yml`, `tests/reuse.sh`, `tests/fake/gh`, `README.md`,
  `CHANGELOG.md`
- [x] Phase 2 — the real fixture: `tests/fixtures/reuse-run/check-runs.json`,
  `tests/fixtures/reuse-run/run.json`, `tests/fixtures/reuse-run/annotations.json`,
  `tests/fixtures/reuse-run/README.md` (greengate run 50975245424, job
  `load (macos-latest)`, and the commands that recorded it), read by
  `tests/reuse.sh`
- [x] Phase 3 — CI runs them: `.github/workflows/ci.yaml` (`make reuse-test` in
  the Linux and macOS `sign-test` legs, never skipped, like `fetch.sh`, with
  `/bin` first on PATH on macOS; there too, a `uses: ./reuse` step with
  `mode: record` and `tools: "x="` must fail, which proves the action forwards
  `tools`; `reuse/reuse.sh` in shellcheck), `.github/greensummit-inputs` (`reuse` in the
  `ci-shellcheck` line)
- [x] Phase 4 — release 2.2.0, its own `chore/release-2.2.0` pull request:
  `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`; then `prepare-release.yaml` on
  that branch, its artifact committed as `RELEASE`; merge; tag `v2.2.0` on the
  merge commit

## Verification

- `make reuse-test` exits 0, and on macOS `PATH=/bin:$PATH make reuse-test` too
  (`bash` comes from PATH, so this runs the script under 3.2), with:
  - 100 other annotations on page one and the notice on page two: reused;
  - the notice on both pages: `has more than one`;
  - the job's check run on page two of check runs: reused;
  - page two unreadable, of annotations and of check runs: `cannot read` and
    `cannot list`;
  - the fake `gh` gives page one alone unless it gets both `--paginate` and
    `--slurp`, so dropping either flag fails the page-two tests;
  - two JSON documents: `unreadable annotations`; zero notices: `has no`;
  - `tools` equal in another order: reused; one version changed, tools on one
    side only: refused, the reason naming both; a malformed field: malformed;
  - `record` with an empty, spaced, comma-carrying or 65-character version:
    exit 2, stderr naming the line and the `NAME=VERSION` form; `reuse` with an
    empty version: `ran:`, exit 0;
  - with the real `gh`, `per_page=1` on the fixture's two annotations gives two
    pages.
- The real fixture: the notice's title and message, `details_url` and `.path`
  are asserted, and `reuse.sh` run over the fixture answers
  `gates=ci-load-macos reused=true` once the recorded tree is swapped for the
  test's own in a temporary copy.
- On the 2.1.0 script, the page-two, two-documents and tools tests fail.
- `reuse.sh` with the real `gh` against greengate's merge commit of #817, on
  that tree, answers `reused=true` with `ci-load-macos`.
- `make lint` and `make check` exit 0.
- After the release: `gh release view v2.2.0` shows it published, and
  `reuse/action.yml` at the tag has `tools`.

## Results (phases 1 to 3, 2027-01-01)

| check | expected | observed |
|---|---|---|
| `make reuse-test`, bash 5.3 and `PATH=/bin:$PATH` (3.2) | every case passes | 56 passed, 0 failed, both |
| the same tests on the 2.1.0 `reuse.sh` | page-two, two-documents and tools cases fail | 28 passed, 28 failed, those among them |
| `get_pages` without `--paginate`, then without `--slurp` | the suite fails | it fails both times |
| real `gh`, greengate `1f3e602` (#817), job `load (macos-latest)` | `reused=true`, `ci-load-macos` | `reused load (macos-latest) from run 50975245424` |
| the same with `--tools ruff=0.9.1` | refused, naming both | `ran: run 50975245424 recorded tools none, not ruff:0.9.1` |
| real `gh`, `per_page=1`, the fixture's two annotations | two pages | `[[1],[1]]` |
| shellcheck on every script | exit 0 | exit 0 |
| `make check` (lint, tests, conformance, compat, sign, fetch, reuse) | exit 0 | exit 0; the review fix after it (one message, CI steps) re-ran shellcheck and `make reuse-test` |

Phase 4: #18 merged as `b44333a`, tag `v2.2.0` on it. Release run 53087102901
passed; the release is published with 7 assets, the
`x86_64-apple-darwin` archive's digest is `RELEASE`'s, and `reuse/action.yml` at the tag has `tools`.

Also on this branch, generated and in no phase: the fleet pack refresh
(`.adr/packs/decisions.pack`) and the `AGENTS.md` block.

## Decision log

- 2027-01-01: Codex's two carried findings are done: the live paging probe is a
  capture note in the fixture's README, and a repeated `tools=` field or tool
  name is refused.
- 2027-01-01: implemented by hand, not through relais: its profile runs
  `make check` under a 1200 s limit, and the baseline had passed 18 minutes
  without finishing on the loaded host.

## Implementation review

- implementation-review (opus): approve-with-changes twice; comment, results, control step and the `make check` row fixed. 156k, 106 s.
- backend (sonnet): approve-with-changes, then approve; positive control and error text fixed. 101k, 91 s.
- unix (sonnet): approve-with-changes, then approve; error text fixed. 71k, 43 s.
- platform (sonnet): approve-with-changes, then approve; positive control added. 83k, 57 s.

Phase 4's two release commits (version, digests) carried no plan and had no review.

<!-- panel: repos=greensummit adds=contract reviewers=architect,backend,lang:rust,platform,po,tui,unix body-sha=a22cf0b5d063 -->
