#!/usr/bin/env bash
# Brings how long each Maestro flow took in the last runs, as flow-times.json here: the newest `flow-times-<phone>`
# artifact of a run of dev, of main (the nightly) or of this branch (docs/guides/test-stack/ci-jobs.md#phone-shards-that-end-together).
#
#   tools/ci-e2e-times.sh ios|android      (GH_TOKEN: the job's token, which reads a public repository's artifacts)
#
# Without one there is no file and the flows are dealt out in turn, so nothing here fails a run.
set -uo pipefail
phone=$1
repo=repos/$GITHUB_REPOSITORY/actions/artifacts
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -f flow-times.json
# A fork's run could give an artifact this name, from a branch it calls dev too.
newest='[.artifacts[] | select(.expired | not) | select(.workflow_run | .head_repository_id == .repository_id and (.head_branch | IN("dev", "main", env.GITHUB_REF_NAME)))][0].id // empty'
if id=$(gh api "$repo?name=flow-times-$phone&per_page=100" --jq "$newest") && [ -n "$id" ] &&
  gh api "$repo/$id/zip" > "$work/times.zip" && unzip -q "$work/times.zip" flow-times.json -d "$work"; then
  mv "$work/flow-times.json" .
  echo "Flow times: artifact $id"
else
  echo "::notice::No flow times to split $phone's flows by: they are dealt out in turn"
fi
