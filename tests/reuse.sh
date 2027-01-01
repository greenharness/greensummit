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
world completed success github-actions "tree=$TREE platform=$PLAT gates=build:$H_BUILD,"
expect "a trailing comma cuts the list off" "$NO_GATES"$'\nsummary=ran: run 777 has a malformed greensummit-leg annotation'

# The 64-character limit of a gate name, on both sides.
NAME64=$(printf 'n%.0s' $(seq 64))
NAME65=${NAME64}n
notice=$(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "$NAME64=cargo build")
world completed success github-actions "${notice#::notice title=greensummit-leg::}"
expect "a 64-character gate name is recorded and read back" "gates=$NAME64"$'\nreused=true\nsummary=reused unit from run 777'
err=$( (cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "$NAME65=cargo build") 2>&1 > /dev/null); rc=$?
case "$rc:$err" in
    "2:"*"64 characters"*) ok "record refuses a 65-character gate name, naming the limit" ;;
    *) fail "record refuses a 65-character gate name, naming the limit" "exit $rc: $err" ;;
esac
world completed success github-actions "tree=$TREE platform=$PLAT gates=build:$H_BUILD,$NAME65:$H_BUILD"
expect "a forged 65-character gate name is refused" "$NO_GATES"$'\nsummary=ran: run 777 has a malformed greensummit-leg annotation'

# A matrix job name has blanks and parentheses: the query carries them encoded.
JOB='unit tests (ubuntu)'
world completed success github-actions "$GOOD_MSG"
LOG=$WORK/gh.log
: > "$LOG"
GREENSUMMIT_FAKE_GH_LOG=$LOG run_reuse > /dev/null
if grep -q 'check_name=unit%20tests%20%28ubuntu%29' "$LOG"; then ok "the job name is URL-encoded"; else fail "the job name is URL-encoded" "$(cat "$LOG")"; fi
JOB='test'

echo "--- pages ---"
ANN="repos/$REPO/check-runs/5/annotations"
NOTICE="{\"title\":\"greensummit-leg\",\"message\":\"$GOOD_MSG\"}"
NOISE=$(jq -nc '[range(100) | {title: "", message: "warning \(.)"}]')
REUSED=$'gates=build test\nreused=true\nsummary=reused unit from run 777'
MANY="$NO_GATES"$'\nsummary=ran: run 777 has more than one greensummit-leg annotation'
world completed success github-actions -
put "$ANN" "$NOISE"
put "$ANN.p2" "[$NOTICE]"
expect "the notice on page two, after 100 others" "$REUSED"
put "$ANN" "$(printf '%s' "$NOISE" | jq -c --argjson n "$NOTICE" '.[:99] + [$n]')"
expect "the notice on both pages" "$MANY"
put "$ANN" "[$NOTICE]"
put "$ANN.p2" FAIL
expect "page two of the annotations unreadable" "$NO_GATES"$'\nsummary=ran: cannot read annotations of run 777'
world completed success github-actions "$GOOD_MSG"
RUNS="repos/$REPO/commits/$PRHEAD/check-runs"
mv "$FAKE/$(printf '%s' "$RUNS" | tr / _)" "$FAKE/$(printf '%s' "$RUNS" | tr / _).p2"
put "$RUNS" '{"check_runs":[]}'
expect "the job's check run on page two" "$REUSED"
put "$RUNS.p2" FAIL
expect "page two of the check runs unreadable" "$NO_GATES"$'\nsummary=ran: cannot list check runs of '"$PRHEAD"

echo "--- the count ---"
UNREADABLE="$NO_GATES"$'\nsummary=ran: unreadable annotations of run 777'
world completed success github-actions -
put "$ANN.raw" "[[$NOTICE]]"$'\n'"[[$NOTICE]]"
expect "two JSON documents" "$UNREADABLE"
: > "$FAKE/$(printf '%s' "$ANN" | tr / _).raw"
expect "an empty answer" "$UNREADABLE"
put "$ANN.raw" '[[]]'
expect "zero annotations" "$NO_GATES"$'\nsummary=ran: run 777 has no greensummit-leg annotation'

echo "--- tools ---"
TOOLS=$'rustc=1.89.0\nclippy=0.1.89'
TOOLED="$GOOD_MSG tools=clippy:0.1.89,rustc:1.89.0"
got=$(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "$GATES" --tools "$TOOLS")
if [ "$got" = "::notice title=greensummit-leg::$TOOLED" ]; then ok "record writes the tools, sorted"; else fail "record writes the tools, sorted" "$got"; fi
refused() { # name tools needle
    local err rc
    err=$(cd "$SRC" && bash "$REUSE" record --platform "$PLAT" --gates "$GATES" --tools "$2" 2>&1 > /dev/null); rc=$?
    case $rc:$err in 2:*"$3"*) ok "$1" ;; *) fail "$1" "exit $rc: $err" ;; esac
}
refused "record refuses an empty version" 'rustc=' "tool 'rustc=' is not NAME=VERSION"
refused "record refuses a version with a blank" 'rustc=1.89.0 (abc)' 'is not NAME=VERSION'
refused "record refuses a version with a comma" 'rustc=1,x:2' 'is not NAME=VERSION'
refused "record refuses a version of 65 characters" "rustc=$(printf '%065d' 1)" 'is not NAME=VERSION'
refused "record refuses a tool without a version" 'rustc' 'is not NAME=VERSION'
refused "record refuses a tool named twice" $'rustc=1\nrustc=2' "tool 'rustc' is given twice"
world completed success github-actions "$TOOLED"
expect "the same tools, in another order" "$REUSED" --tools $'clippy=0.1.89\nrustc=1.89.0'
expect "a changed version" "$NO_GATES"$'\nsummary=ran: run 777 recorded tools clippy:0.1.89,rustc:1.89.0, not clippy:0.1.89,rustc:1.90.0' --tools $'clippy=0.1.89\nrustc=1.90.0'
expect "tools recorded, none given" "$NO_GATES"$'\nsummary=ran: run 777 recorded tools clippy:0.1.89,rustc:1.89.0, not none'
expect "an empty version when reading runs the gates" "$NO_GATES"$'\nsummary=ran: tool '"'rustc=' is not NAME=VERSION" --tools 'rustc='
world completed success github-actions "$GOOD_MSG"
expect "tools given, none recorded" "$NO_GATES"$'\nsummary=ran: run 777 recorded tools none, not rustc:1.89.0' --tools 'rustc=1.89.0'
for bad in 'tools=' 'tools=rustc' 'tools=rustc:' 'tools=rustc:1,' 'tools=rustc:1,clippy:1' 'tools=rustc:1,rustc:2' 'tools=rustc:1 tools=rustc:2' 'tools=rustc:1:2'; do
    world completed success github-actions "$GOOD_MSG $bad"
    expect "a malformed field: $bad" "$NO_GATES"$'\nsummary=ran: run 777 has a malformed greensummit-leg annotation' --tools 'rustc=1'
done

# What GitHub really returned for one leg (tests/fixtures/reuse-run/README.md).
echo "--- a real run ---"
REAL=$HERE/tests/fixtures/reuse-run
shape() { # name file jq-test
    if jq -e "$3" "$REAL/$2" > /dev/null; then ok "$1"; else fail "$1" "$2"; fi
}
shape "one page array of annotations, one notice by title, its message a record" annotations.json \
    'type == "array" and (map(type) == ["array"]) and ([.[][] | select(.title == "greensummit-leg") | .message]
     | length == 1 and (.[0] | test("^tree=[0-9a-f]{40} platform=aarch64-macos gates=ci-load-macos:[0-9a-f]{64}$")))'
shape "details_url names the run" check-runs.json \
    '[.[].check_runs[].details_url] == ["https://github.com/greenharness/greengate/actions/runs/50975245424/job/157370270855"]'
shape "the run's path is the workflow file" run.json '.id == 50975245424 and .path == ".github/workflows/ci.yaml"'
REPO=greenharness/greengate WF=.github/workflows/ci.yaml JOB='load (macos-latest)' PLAT=aarch64-macos
FAKE=$WORK/fake.real; mkdir -p "$FAKE"
REAL_HEAD=$(jq -r .head_sha "$REAL/run.json")
put "repos/$REPO/commits/$COMMIT/pulls" "[{\"merged_at\":\"2026-12-22T05:05:00Z\",\"head\":{\"sha\":\"$REAL_HEAD\"}}]"
put "repos/$REPO/commits/$REAL_HEAD/check-runs.raw" "$(cat "$REAL/check-runs.json")"
put "repos/$REPO/actions/runs/50975245424" "$(cat "$REAL/run.json")"
# The one edit: the recorded tree becomes this test's.
put "repos/$REPO/check-runs/157370270855/annotations.raw" "$(sed "s/tree=[0-9a-f]*/tree=$TREE/" "$REAL/annotations.json")"
expect "reuse.sh reads the real answers" $'gates=ci-load-macos\nreused=true\nsummary=reused unit from run 50975245424' \
    --gates 'ci-load-macos=make test-load'

summary
