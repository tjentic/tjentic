#!/usr/bin/env bash
# Runs the `linked` step of require-item.yml on each case under cases/, with bin/gh answering its
# reads, and checks the step's exit status and output against the case's `expect` file: its
# first line is the status, and each further line must appear in the output.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
yq '.jobs.linked.steps[] | select(.id == "linked") | .run' "$here/../../workflows/require-item.yml" > "$scratch/linked.sh"
failed=0
ran=0
for case in "$here"/cases/*/; do
  name=$(basename "$case")
  mkdir -p "$scratch/$name"
  status=0
  CASE=$case REPOSITORY=tjentic/tjentic NUMBER=1 RUNNER_TEMP="$scratch/$name" PATH="$here/bin:$PATH" \
    bash --noprofile --norc -eo pipefail "$scratch/linked.sh" > "$scratch/$name.out" 2>&1 || status=$?
  ran=$((ran + 1))
  { read -r expected; mapfile -t wanted; } < "$case/expect"
  problems=()
  [[ $status == "$expected" ]] || problems+=("exited $status, not $expected")
  for line in "${wanted[@]}"; do
    grep -qF -- "$line" "$scratch/$name.out" || problems+=("printed no line with: $line")
  done
  if ((${#problems[@]})); then
    failed=$((failed + 1))
    for problem in "${problems[@]}"; do
      echo "::error file=.github/tests/require-item/cases/$name/expect::$name $problem"
    done
    sed 's/^/    /' "$scratch/$name.out"
  else
    echo "$name: passed"
  fi
done
if ((ran == 0)); then
  echo "::error file=.github/tests/require-item/run.sh::No case ran"
  exit 1
fi
echo "$((ran - failed)) of $ran cases passed"
((failed == 0))
