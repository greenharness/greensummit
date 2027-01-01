#!/usr/bin/env bash
# The reuse sub-action's two halves (reuse/action.yml).
#
#   reuse.sh record --platform P --gates "NAME=COMMAND
#                                          NAME=COMMAND"
#                   [--tools "NAME=VERSION ..."]
#   reuse.sh reuse  --repo OWNER/REPO --workflow PATH --job NAME --platform P
#                   [--leg NAME] [--gates "NAME=COMMAND ..."]
#                   [--tools "NAME=VERSION ..."] [--sha REV]
#
# record  prints one workflow-command notice on stdout, the leg's last step:
#           ::notice title=greensummit-leg::tree=<T> platform=<p> gates=<name>:<cmd-sha256>[,...]
#         and, with --tools, ` tools=<name>:<version>[,...]`, sorted by name.
#         T is `git rev-parse HEAD^{tree}`. A notice is an annotation of the
#         job's check run, which only the forge's own CI app creates.
# reuse   reads that notice back, through `gh api`, from the newest completed
#         check run of the same job, workflow and platform on the head of the
#         pull request that was merged into REV (default HEAD). It prints
#           gates=<names, space-separated>  reused=true|false  summary=<line>
#         The run is reused only if it concluded success, under the app
#         `github-actions`, with a notice whose tree equals HEAD's tree. Any
#         read it cannot make or match is reused=false, empty gates and
#         `ran: <reason>`, and the exit status is still 0: the caller runs
#         the gates. With --gates, only a recorded gate whose command hash
#         equals the command given here is kept. The recorded tools must equal
#         --tools, name for name and version for version; given on one side
#         only, they differ. Both lists are read to their last page.
#
# Exit: 0 answered, 1 record could not read HEAD, 2 invalid invocation. One
# exception: a bad --tools value is 2 for `record`, but `ran:` and 0 for
# `reuse`. Versions are looked up as the job runs, so an empty one is a lookup
# that failed, and the gates must still run. GH_TOKEN / GITHUB_TOKEN reach `gh`.
set -u
set -f # annotation text is split on blanks and commas below, never globbed

APP=github-actions
TITLE=greensummit-leg

usage() { echo "usage: reuse.sh record|reuse [flags]; see the header of $0" >&2; exit 2; }

sha256_of() { # string
    if command -v sha256sum > /dev/null 2>&1; then printf '%s' "$1" | sha256sum; else printf '%s' "$1" | shasum -a 256; fi | awk '{print $1}'
}

detect_platform() {
    local arch os
    arch=$(uname -m)
    os=$(uname -s | tr '[:upper:]' '[:lower:]')
    case $arch in arm64) arch=aarch64 ;; esac
    case $os in darwin) os=macos ;; esac
    echo "$arch-$os"
}

[ $# -ge 1 ] || usage
mode=$1
shift
leg=; repo=; workflow=; job=; platform=; gates=; tools=; sha=HEAD
while [ $# -gt 0 ]; do
    case $1 in
        --leg|--repo|--workflow|--job|--platform|--gates|--tools|--sha)
            [ $# -ge 2 ] || { echo "reuse.sh: $1 needs a value" >&2; exit 2; } ;;
    esac
    case $1 in
        --leg)      leg=${2-};      shift 2 || exit 2 ;;
        --repo)     repo=${2-};     shift 2 || exit 2 ;;
        --workflow) workflow=${2-}; shift 2 || exit 2 ;;
        --job)      job=${2-};      shift 2 || exit 2 ;;
        --platform) platform=${2-}; shift 2 || exit 2 ;;
        --gates)    gates=${2-};    shift 2 || exit 2 ;;
        --tools)    tools=${2-};    shift 2 || exit 2 ;;
        --sha)      sha=${2-};      shift 2 || exit 2 ;;
        *) echo "reuse.sh: unknown flag $1" >&2; usage ;;
    esac
done
[ -n "$platform" ] || platform=$(detect_platform)

# NAME=COMMAND lines to name:sha256 pairs, comma-joined.
gate_pairs() { # gates-text
    local line name cmd out=
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        case $line in
            *=*) name=${line%%=*}; cmd=${line#*=} ;;
            *) echo "reuse.sh: gate '$line' is not NAME=COMMAND" >&2; return 2 ;;
        esac
        # the spec's gate-name charset, so a notice written here is one `reuse` reads
        case $name in
            [!A-Za-z0-9]* | *[!A-Za-z0-9._-]* | '') echo "reuse.sh: gate name '$name' is not [A-Za-z0-9][A-Za-z0-9._-]*" >&2; return 2 ;;
        esac
        [ "${#name}" -le 64 ] || { echo "reuse.sh: gate name '$name' is longer than 64 characters" >&2; return 2; }
        out="${out:+$out,}$name:$(sha256_of "$cmd")"
    done <<< "$1"
    printf '%s' "$out"
}

# NAME=VERSION lines to sorted name:version pairs, comma-joined, in $tool_list;
# or the reason they are refused in $tool_error, and 1.
tool_pairs() { # tools-text
    local line name version out='' twice
    tool_list=; tool_error=
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        tool_error="tool '$line' is not NAME=VERSION"
        case $line in *=*) name=${line%%=*}; version=${line#*=} ;; *) return 1 ;; esac
        case $name in [!A-Za-z0-9]* | *[!A-Za-z0-9._-]* | '') return 1 ;; esac
        case $version in [!A-Za-z0-9]* | *[!A-Za-z0-9._+-]* | '') return 1 ;; esac
        [ "${#name}" -le 64 ] && [ "${#version}" -le 64 ] || return 1
        out="$out$name:$version"$'\n'
    done <<< "$1"
    tool_error=
    out=$(printf '%s' "$out" | LC_ALL=C sort)
    twice=$(printf '%s\n' "$out" | cut -d: -f1 | uniq -d | head -n 1)
    [ -z "$twice" ] || { tool_error="tool '$twice' is given twice"; return 1; }
    tool_list=${out//$'\n'/,}
}

case $mode in
record)
    pairs=$(gate_pairs "$gates") || exit 2
    tool_pairs "$tools" || { echo "reuse.sh: $tool_error; --tools takes one line a tool, as rustc=1.89.0" >&2; exit 2; }
    tree=$(git rev-parse 'HEAD^{tree}') || { echo "reuse.sh: no tree at HEAD" >&2; exit 1; }
    printf '::notice title=%s::tree=%s platform=%s gates=%s%s\n' "$TITLE" "$tree" "$platform" "$pairs" "${tool_list:+ tools=$tool_list}"
    exit 0
    ;;
reuse) ;;
*) usage ;;
esac

[ -n "$repo" ] && [ -n "$workflow" ] && [ -n "$job" ] || { echo "reuse.sh: reuse needs --repo, --workflow and --job" >&2; exit 2; }
[ -n "$leg" ] || leg=$job

# A usage error is a usage error whatever the forge answers.
want=
if [ -n "$gates" ]; then want=$(gate_pairs "$gates") || exit 2; fi

ran() { # reason
    printf 'gates=\nreused=false\nsummary=ran: %s\n' "$1"
    exit 0
}

tool_pairs "$tools" || ran "$tool_error"
want_tools=$tool_list

command -v gh > /dev/null 2>&1 || ran "gh is not installed"
command -v jq > /dev/null 2>&1 || ran "jq is not installed"

tree=$(git rev-parse 'HEAD^{tree}' 2> /dev/null) || ran "no tree at HEAD"
rev=$(git rev-parse "$sha" 2> /dev/null) || ran "cannot resolve $sha"

get() { gh api "$1"; } # path; stdout is JSON, status says whether it could be read; gh says why on stderr
# A list read to its last page: one JSON array of pages, and a failed page is a failed read.
get_pages() { gh api --paginate --slurp "$1"; }

pulls=$(get "repos/$repo/commits/$rev/pulls") || ran "cannot list pull requests of $rev"
head=$(printf '%s' "$pulls" | jq -r '[.[] | select(.merged_at != null)] | first | .head.sha // empty' 2> /dev/null) \
    || ran "unreadable pull request list"
[ -n "$head" ] || ran "no merged pull request for $rev"

job_q=$(jq -rn --arg j "$job" '$j|@uri' 2> /dev/null) || ran "cannot encode the job name"
runs=$(get_pages "repos/$repo/commits/$head/check-runs?check_name=$job_q&filter=all&per_page=100") \
    || ran "cannot list check runs of $head"
# Newest first, completed ones only: a run still going has no answer yet.
candidates=$(printf '%s' "$runs" | jq -r '
    [.[].check_runs[] | select(.name == $job and .status == "completed")]
    | sort_by(.completed_at) | reverse | .[]
    | [.id, (.conclusion // "-"), (.app.slug // "-"), (.details_url // "-")] | @tsv' --arg job "$job" 2> /dev/null) \
    || ran "unreadable check runs of $head"
[ -n "$candidates" ] || ran "no completed run of job $job on $head"

chosen=
while IFS=$'\t' read -r id conclusion app url; do
    run_id=$(printf '%s' "$url" | sed -n 's|.*/actions/runs/\([0-9][0-9]*\).*|\1|p')
    [ -n "$run_id" ] || continue
    run=$(get "repos/$repo/actions/runs/$run_id") || ran "cannot read run $run_id"
    path=$(printf '%s' "$run" | jq -r '.path // empty' 2> /dev/null) || ran "unreadable run $run_id"
    [ "${path%%@*}" = "$workflow" ] || continue
    chosen="$id	$conclusion	$app	$run_id"
    break
done <<< "$candidates"
[ -n "$chosen" ] || ran "no completed run of job $job in $workflow on $head"
IFS=$'\t' read -r id conclusion app run_id <<< "$chosen"

[ "$conclusion" = success ] || ran "run $run_id concluded $conclusion"
[ "$app" = "$APP" ] || ran "run $run_id belongs to app '$app', not $APP"

notes=$(get_pages "repos/$repo/check-runs/$id/annotations?per_page=100") || ran "cannot read annotations of run $run_id"
count=$(printf '%s' "$notes" | jq -r --arg t "$TITLE" '[.[][] | select(.title == $t)] | length' 2> /dev/null) \
    || ran "unreadable annotations of run $run_id"
# Several JSON documents give several counts, and no document gives none.
case $count in '' | *[!0-9]*) ran "unreadable annotations of run $run_id" ;; esac
[ "$count" -ge 1 ] || ran "run $run_id has no $TITLE annotation"
# A notice any other step of the job echoed would pass for the leg's own: more than one, empty or not, is refused.
[ "$count" -eq 1 ] || ran "run $run_id has more than one $TITLE annotation"
messages=$(printf '%s' "$notes" | jq -r --arg t "$TITLE" '.[][] | select(.title == $t) | .message | gsub("\n"; " ")' 2> /dev/null) \
    || ran "unreadable annotations of run $run_id"

field() { # message key
    local w
    for w in $1; do case $w in "$2="*) printf '%s' "${w#*=}"; return 0 ;; esac; done
    return 1
}

# The recorded tools in $n_tools, empty when the message names none; 1 when they
# are not exactly what `record` writes (repeated, unsorted, empty, a bad name).
read_tools() { # message
    local w pair lines='' seen=''
    n_tools=
    for w in $1; do
        case $w in tools=*) [ -z "$seen" ] || return 1; seen=1; n_tools=${w#tools=} ;; esac
    done
    [ -n "$seen" ] || return 0
    [ -n "$n_tools" ] || return 1
    while IFS= read -r pair; do
        lines="$lines${pair%%:*}=${pair#*:}"$'\n'
    done <<< "${n_tools//,/$'\n'}"
    tool_pairs "$lines" && [ "$tool_list" = "$n_tools" ]
}

recorded=''
malformed=''
other=''
empty=''
while IFS= read -r message; do
    n_tree=$(field "$message" tree) || { malformed=1; continue; }
    n_platform=$(field "$message" platform) || { malformed=1; continue; }
    n_gates=$(field "$message" gates) || { malformed=1; continue; }
    case $n_tree in *[!0-9a-f]* | '') malformed=1; continue ;; esac
    [ "${#n_tree}" -eq 40 ] || [ "${#n_tree}" -eq 64 ] || { malformed=1; continue; }
    ok_gates=1
    old_ifs=$IFS; IFS=,
    for pair in $n_gates; do
        case $pair in
            ?*:*)
                h=${pair#*:}
                case $h in *[!0-9a-f]*) ok_gates= ;; esac
                [ "${#h}" -eq 64 ] || ok_gates=
                # a gate name the spec could never declare is not a gate
                case ${pair%%:*} in [!A-Za-z0-9]* | *[!A-Za-z0-9._-]*) ok_gates= ;; esac
                [ "${#pair}" -le $((64 + 1 + 64)) ] || ok_gates= ;;
            *) ok_gates= ;;
        esac
    done
    IFS=$old_ifs
    # splitting drops a trailing empty field, so a cut-off list is caught here
    case $n_gates in *,) ok_gates= ;; esac
    [ -n "$ok_gates" ] || { malformed=1; continue; }
    read_tools "$message" || { malformed=1; continue; }
    [ -n "$n_gates" ] || { empty=1; continue; }
    if [ "$n_tree" != "$tree" ]; then other="tree"; continue; fi
    if [ "$n_platform" != "$platform" ]; then other="platform"; continue; fi
    if [ "$n_tools" != "$want_tools" ]; then other="tools"; continue; fi
    recorded=$n_gates
    break
done <<< "$messages"

if [ -z "$recorded" ]; then
    [ -z "$malformed" ] || ran "run $run_id has a malformed $TITLE annotation"
    [ -z "$empty" ] || ran "run $run_id recorded no gate"
    [ "$other" = platform ] && ran "run $run_id recorded another platform than $platform"
    [ "$other" = tools ] && ran "run $run_id recorded tools ${n_tools:-none}, not ${want_tools:-none}"
    ran "run $run_id recorded another tree than $tree"
fi

names=
old_ifs=$IFS; IFS=,
for pair in $recorded; do
    if [ -n "$want" ]; then
        case ",$want," in *",$pair,"*) ;; *) continue ;; esac
    fi
    names="${names:+$names }${pair%%:*}"
done
IFS=$old_ifs
[ -n "$names" ] || ran "run $run_id recorded no gate whose command is the same"

printf 'gates=%s\nreused=true\nsummary=reused %s from run %s\n' "$names" "$leg" "$run_id"
