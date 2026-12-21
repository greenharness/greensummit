#!/usr/bin/env bash
# reuse/reuse.sh against a fake gh (tests/fake/gh): the record line, and every
# way the reuse half answers, each asserting gates, reused and the summary line.
#
#   tests/reuse.sh
set -u

HERE=$(cd "$(dirname "$0")/.." && pwd)
REUSE="$HERE/reuse/reuse.sh"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
# shellcheck disable=SC2034  # read by lib.sh
IMPL=unused
# shellcheck source=lib.sh disable=SC1091
. "$HERE/tests/lib.sh"

REPO=o/r
WF=.github/workflows/ci.yml
JOB='test'
PLAT=x86_64-linux
RUN=777
PRHEAD=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
GATES=$'build=cargo build\ntest=cargo test'

SRC=$WORK/src
git init -q "$SRC"
(cd "$SRC" && echo x > f && git add f && git -c core.hooksPath=/dev/null -c user.name=t -c user.email=t@t commit -q -m "test: c")
TREE=$(git -C "$SRC" rev-parse 'HEAD^{tree}')
COMMIT=$(git -C "$SRC" rev-parse HEAD)
OTHER_TREE=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb

sha_of() { printf '%s' "$1" | { if command -v sha256sum > /dev/null 2>&1; then sha256sum; else shasum -a 256; fi; } | awk '{print $1}'; }
H_BUILD=$(sha_of 'cargo build')
H_TEST=$(sha_of 'cargo test')
GOOD_MSG="tree=$TREE platform=$PLAT gates=build:$H_BUILD,test:$H_TEST"

# fixture NAME with the fake's file naming: path with "/" as "_"
put() { printf '%s\n' "$2" > "$FAKE/$(printf '%s' "$1" | tr / _)"; }

# case_dir status conclusion app message  -> fills $FAKE with a world
world() { # status conclusion app message-or-"-" [title]
    FAKE=$WORK/fake.$((++N)); mkdir -p "$FAKE"
    put "repos/$REPO/commits/$COMMIT/pulls" "[{\"merged_at\":\"2026-01-01T00:00:00Z\",\"head\":{\"sha\":\"$PRHEAD\"}}]"
    put "repos/$REPO/commits/$PRHEAD/check-runs" "{\"check_runs\":[
      {\"id\":5,\"name\":\"$JOB\",\"status\":\"$1\",\"conclusion\":\"$2\",\"completed_at\":\"2026-01-02T00:00:00Z\",\"app\":{\"slug\":\"$3\"},\"details_url\":\"https://github.com/$REPO/actions/runs/$RUN/job/9\"},
      {\"id\":4,\"name\":\"$JOB\",\"status\":\"completed\",\"conclusion\":\"failure\",\"completed_at\":\"2026-01-01T00:00:00Z\",\"app\":{\"slug\":\"github-actions\"},\"details_url\":\"https://github.com/$REPO/actions/runs/600/job/9\"}]}"
    put "repos/$REPO/actions/runs/$RUN" "{\"path\":\"$WF\"}"
    put "repos/$REPO/actions/runs/600" "{\"path\":\"$WF\"}"
    if [ "$4" = - ]; then
        put "repos/$REPO/check-runs/5/annotations" '[]'
    else
        put "repos/$REPO/check-runs/5/annotations" "[{\"title\":\"${5:-greensummit-leg}\",\"message\":\"$4\"}]"
    fi
}
N=0

run_reuse() { # extra flags...
    (cd "$SRC" && PATH="$HERE/tests/fake:$PATH" GREENSUMMIT_FAKE_GH=$FAKE bash "$REUSE" reuse \
        --repo "$REPO" --workflow "$WF" --job "$JOB" --platform "$PLAT" --leg unit "$@" 2> /dev/null)
}

expect() { # name expected-stdout [flags...]
    local name=$1 want=$2 got
    shift 2
    got=$(run_reuse "$@")
    local rc=$?
    if [ "$rc" -ne 0 ]; then fail "$name" "exit $rc, not 0"; return; fi
    if [ "$got" = "$want" ]; then ok "$name"; else fail "$name" "want: $want / got: $got"; fi
}

NO_GATES=$'gates=\nreused=false'

echo "--- record ---"
got=$(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "$GATES")
if [ "$got" = "::notice title=greensummit-leg::$GOOD_MSG" ]; then ok "record prints the notice"; else fail "record prints the notice" "$got"; fi
(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "nonsense" > /dev/null 2>&1); rc=$?
if [ "$rc" -eq 2 ]; then ok "record refuses a gate without a command"; else fail "record refuses a gate without a command" "exit $rc"; fi

(cd "$SRC" && bash "$REUSE" record --gates > /dev/null 2>&1); rc=$?
if [ "$rc" -eq 2 ]; then ok "a flag without a value is refused"; else fail "a flag without a value is refused" "exit $rc"; fi

(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "a b=x" > /dev/null 2>&1); rc=$?
if [ "$rc" -eq 2 ]; then ok "record refuses a gate name reuse could not read"; else fail "record refuses a gate name reuse could not read" "exit $rc"; fi

echo "--- reuse ---"
world completed success github-actions "$GOOD_MSG"
expect "match" $'gates=build test\nreused=true\nsummary=reused unit from run 777'
expect "match, a gate whose command changed is dropped" $'gates=build\nreused=true\nsummary=reused unit from run 777' --gates $'build=cargo build\ntest=cargo test --all'
world completed success github-actions "tree=$OTHER_TREE platform=$PLAT gates=build:$H_BUILD"
expect "tree mismatch" "$NO_GATES"$'\nsummary=ran: run 777 recorded another tree than '"$TREE"
world in_progress "" github-actions "$GOOD_MSG"
jq 'del(.check_runs[1])' "$FAKE/repos_${REPO/\//_}_commits_${PRHEAD}_check-runs" > "$FAKE/tmp" && mv "$FAKE/tmp" "$FAKE/repos_${REPO/\//_}_commits_${PRHEAD}_check-runs"
expect "in-progress run" "$NO_GATES"$'\nsummary=ran: no completed run of job test on '"$PRHEAD"
world completed failure github-actions "$GOOD_MSG"
expect "failed run" "$NO_GATES"$'\nsummary=ran: run 777 concluded failure'
world completed success some-other-app "$GOOD_MSG"
expect "wrong app" "$NO_GATES"$'\nsummary=ran: run 777 belongs to app '"'some-other-app', not github-actions"
world completed success github-actions -
expect "no annotation" "$NO_GATES"$'\nsummary=ran: run 777 has no greensummit-leg annotation'
world completed success github-actions "$GOOD_MSG" some-other-title
expect "annotation of another title" "$NO_GATES"$'\nsummary=ran: run 777 has no greensummit-leg annotation'
world completed success github-actions "$GOOD_MSG"
put "repos/$REPO/actions/runs/$RUN" '{"path":".github/workflows/other.yml"}'
expect "a run of another workflow is skipped for an older one of this workflow" "$NO_GATES"$'\nsummary=ran: run 600 concluded failure'
put "repos/$REPO/actions/runs/$RUN" '{"path":".github/workflows/other.yml"}'
put "repos/$REPO/actions/runs/600" '{"path":".github/workflows/other.yml"}'
expect "another workflow" "$NO_GATES"$'\nsummary=ran: no completed run of job test in .github/workflows/ci.yml on '"$PRHEAD"
world completed success github-actions "tree=$TREE platform=$PLAT gates=bu/ild:$H_BUILD"
expect "a gate name the spec could not declare" "$NO_GATES"$'\nsummary=ran: run 777 has a malformed greensummit-leg annotation'
(cd "$SRC" && PATH="$HERE/tests/fake:$PATH" GREENSUMMIT_FAKE_GH=$FAKE GREENSUMMIT_FAKE_GH_FAIL=1 bash "$REUSE" reuse \
    --repo "$REPO" --workflow "$WF" --job "$JOB" --platform "$PLAT" --gates "nonsense" > /dev/null 2>&1); rc=$?
if [ "$rc" -eq 2 ]; then ok "a bad --gates is refused even when the forge cannot be read"; else fail "a bad --gates is refused even when the forge cannot be read" "exit $rc"; fi
world completed success github-actions "tree=$TREE platform=$PLAT gates=build"
expect "malformed notice" "$NO_GATES"$'\nsummary=ran: run 777 has a malformed greensummit-leg annotation'
world completed success github-actions "$GOOD_MSG"
got=$(cd "$SRC" && PATH="$HERE/tests/fake:$PATH" GREENSUMMIT_FAKE_GH=$FAKE GREENSUMMIT_FAKE_GH_FAIL=1 bash "$REUSE" reuse \
    --repo "$REPO" --workflow "$WF" --job "$JOB" --platform "$PLAT" --leg unit 2> /dev/null)
want="$NO_GATES"$'\nsummary=ran: cannot list pull requests of '"$COMMIT"
if [ "$got" = "$want" ]; then ok "gh failure"; else fail "gh failure" "want: $want / got: $got"; fi
world completed success github-actions "$GOOD_MSG"
rm "$FAKE/repos_${REPO/\//_}_check-runs_5_annotations"
expect "annotations unreadable" "$NO_GATES"$'\nsummary=ran: cannot read annotations of run 777'

world completed success github-actions "$GOOD_MSG"
put "repos/$REPO/check-runs/5/annotations" "[{\"title\":\"greensummit-leg\",\"message\":\"$GOOD_MSG\"},{\"title\":\"greensummit-leg\",\"message\":\"\"}]"
expect "a real notice and an empty one" "$NO_GATES"$'\nsummary=ran: run 777 has more than one greensummit-leg annotation'
put "repos/$REPO/check-runs/5/annotations" "[{\"title\":\"greensummit-leg\",\"message\":\"$GOOD_MSG\"},{\"title\":\"greensummit-leg\",\"message\":\"$GOOD_MSG\"}]"
expect "two notices, one echoed by another step" "$NO_GATES"$'\nsummary=ran: run 777 has more than one greensummit-leg annotation'
world completed success github-actions "tree=$TREE platform=$PLAT gates="
expect "empty gates" "$NO_GATES"$'\nsummary=ran: run 777 recorded no gate'
world completed success github-actions "tree=$TREE platform=aarch64-macos gates=build:$H_BUILD"
expect "another platform" "$NO_GATES"$'\nsummary=ran: run 777 recorded another platform than '"$PLAT"
# A matrix job name has blanks and parentheses: the query carries them encoded.
JOB='unit tests (ubuntu)'
world completed success github-actions "$GOOD_MSG"
LOG=$WORK/gh.log
: > "$LOG"
GREENSUMMIT_FAKE_GH_LOG=$LOG run_reuse > /dev/null
if grep -q 'check_name=unit%20tests%20%28ubuntu%29' "$LOG"; then ok "the job name is URL-encoded"; else fail "the job name is URL-encoded" "$(cat "$LOG")"; fi
JOB='test'

summary
