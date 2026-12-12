#!/usr/bin/env bash
# shellcheck disable=SC2016 # The cases' backticks are Markdown, not commands.
# Runs check-standards-names.sh on scratch repositories, one per case, and checks its exit status
# and that its output names the offending line, or nothing, as each case expects.
set -euo pipefail
check="$(cd "$(dirname "$0")/../../scripts" && pwd)/check-standards-names.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failed=0
ran=0

# case NAME STATUS WANTED PATH TEXT: a repository enabling dev@tjentic and rust@tjentic whose
# PATH holds TEXT, beside a clean src/lib.rs. The check must exit STATUS, and on 1 name WANTED.
case_of() {
  local name=$1 expected=$2 wanted=$3 path=$4 text=$5 repository="$scratch/$1" status=0
  mkdir -p "$repository/.claude" "$repository/src" "$(dirname "$repository/$path")"
  echo '{"enabledPlugins": {"dev@tjentic": true, "rust@tjentic": true, "x@other": true}}' \
    > "$repository/.claude/settings.json"
  echo '//! A library.' > "$repository/src/lib.rs"
  printf '%s\n' "$text" > "$repository/$path"
  git -C "$repository" init --quiet
  git -C "$repository" add .
  "$check" "$repository" > "$scratch/$name.out" 2>&1 || status=$?
  ran=$((ran + 1))
  local problem=
  if [[ $status != "$expected" ]]; then
    problem="exited $status, not $expected"
  elif [[ $expected == 1 ]] && ! grep -Fq -- "$path:$wanted:" "$scratch/$name.out"; then
    problem="didn't name $path:$wanted"
  fi
  if [[ -n $problem ]]; then
    echo "$name: $problem" >&2
    sed 's/^/  /' "$scratch/$name.out" >&2
    failed=$((failed + 1))
  fi
}

case_of qualified-name 1 2 src/a.rs $'//! A.\n// Loads rust@tjentic.'
case_of skill-in-a-message 1 1 src/a.rs 'const HINT: &str = "run agent:lanes, then dev:review";'
case_of skill-ending-a-sentence 1 1 docs/a.md 'Review with dev:review.'
case_of backticked-plugin 1 1 VISION.md 'TJ requires the `design` plugin.'
case_of unmarked-example 1 2 docs/a.md $'```toml\ncode = "dev:review"\n```'
case_of test-module-fixture 0 '' src/a.rs $'//! A.\n#[cfg(all(test, unix))]\nmod tests {\n    const P: &str = "rust@tjentic";\n}'
case_of code-after-a-test-only-item 1 4 src/a.rs $'#[cfg(test)]\nimpl A {}\n\nconst P: &str = "rust@tjentic";'
case_of marked-example 0 '' docs/a.md $'<!-- example: a repository\'s settings -->\n\n```toml\ncode = "dev:review"\n```'
case_of tracker-reference 0 '' src/a.rs 'const R: &str = "github:github.com/a/b:1, dev:github.com/x";'
case_of marketplace-name 0 '' docs/a.md 'A `tjentic` plugin there loads at its pin.'
case_of another-marketplace 0 '' docs/a.md 'Run x:review, from another marketplace.'
case_of publisher 1 1 VISION.md 'Lane rules merged in agent-standards reached no session.'
case_of skill-link 1 1 VISION.md '[convention](https://github.com/o/r/blob/main/plugins/docs/skills/conventions/guide/SKILL.md)'
case_of standards-folder 0 '' docs/a.md 'See [plugins](docs/project-standards/README.md#personal-standards).'
case_of standards-checker 1 1 docs/a.md 'Run `check-rust-standards --root .`.'
case_of untracked-tests 0 '' tests/a.rs 'const P: &str = "rust@tjentic";'

# A repository that enables no tjentic plugin is still checked for qualified names.
mkdir -p "$scratch/none/.claude" "$scratch/none/src"
echo '{}' > "$scratch/none/.claude/settings.json"
echo 'const P: &str = "rust@tjentic";' > "$scratch/none/src/lib.rs"
git -C "$scratch/none" init --quiet && git -C "$scratch/none" add .
status=0
"$check" "$scratch/none" > /dev/null 2>&1 || status=$?
ran=$((ran + 1))
[[ $status == 1 ]] || { echo "no-selection: exited $status, not 1" >&2; failed=$((failed + 1)); }

# Nothing to read is a failure to check, never a pass.
mkdir -p "$scratch/empty/.claude"
echo '{"enabledPlugins": {}}' > "$scratch/empty/.claude/settings.json"
git -C "$scratch/empty" init --quiet
status=0
"$check" "$scratch/empty" > /dev/null 2>&1 || status=$?
ran=$((ran + 1))
[[ $status == 2 ]] || { echo "nothing-to-read: exited $status, not 2" >&2; failed=$((failed + 1)); }

echo "$ran cases, $failed failed"
[[ $failed == 0 ]]
