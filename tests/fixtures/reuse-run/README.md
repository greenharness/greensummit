# A leg's record, as GitHub returned it

`tests/reuse.sh` reads these to prove that the shapes `reuse/reuse.sh` assumes
are the ones the API sends. Source: greenharness/greengate (public), pull
request 817, run 50975245424, job `load (macos-latest)`, recorded 2027-01-01.
When a shape differs from the script, fix the script, never these files.

```sh
R=greenharness/greengate H=6c43493ddbc07093690a62c8ac1348bec539c9d4
gh api --paginate --slurp "repos/$R/commits/$H/check-runs?check_name=load%20%28macos-latest%29&filter=all&per_page=100" | jq . > check-runs.json
gh api "repos/$R/actions/runs/50975245424" \
  | jq 'del(.actor, .triggering_actor, .head_commit, .repository, .head_repository)' > run.json
gh api --paginate --slurp "repos/$R/check-runs/157370270855/annotations?per_page=100" | jq . > annotations.json
```

`run.json` drops five whole keys the script never reads; nothing else is
edited. At capture, `per_page=1` on the two annotations gave two pages of one,
`[[{...}],[{...}]]`, and a job with none gave `[[]]`.
