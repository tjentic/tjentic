#!/bin/sh
# Run the checks a change needs before it is pushed, installing the standards checker at the
# commit CI uses when it is missing. Every check runs, and one that can't run counts as failed.
# On Windows, run it from Git Bash.
#
#   ./check.sh                       every check, with the unit tests
#   ./check.sh --test it github::    every check, with the tests `cargo test` selects so
#
# CI runs the full test suite, on Linux and Windows.
set -u

case ${1-} in
    -h | --help) sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 0 ;;
esac
cd "$(dirname "$0")" || exit 1

ci=.github/workflows/ci.yml
failed=

missing() {
    printf 'check.sh: %s\n' "$*" >&2
    return 1
}

check() {
    name=$1
    shift
    printf '\n== %s\n' "$name"
    "$@" || failed="$failed
  $name"
}

standards() {
    repository=https://github.com/tommystandards/rust.git
    commit=$(sed -n "s|^ *cargo install .*--git $repository --rev \([0-9a-f]\{40\}\) check-rust-standards\$|\1|p" "$ci")
    [ ${#commit} -eq 40 ] || { missing "$ci doesn't name one commit of check-rust-standards"; return; }
    if ! cargo install --list | grep -q "^check-rust-standards .*#$(printf %.8s "$commit")"; then
        cargo install --locked --git "$repository" --rev "$commit" check-rust-standards ||
            { missing "check-rust-standards couldn't be installed"; return; }
    fi
    PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH" check-rust-standards --root .
}

workflows_changed() {
    base=$(git merge-base origin/main HEAD) || return 0
    [ -n "$(git diff --name-only "$base" -- .github; git ls-files --others --exclude-standard -- .github)" ]
}

# The versions are in the reusable workflow that CI's Workflows job calls.
workflows() {
    command -v uv >/dev/null || { missing "uv isn't installed: see https://docs.astral.sh/uv"; return; }
    commit=$(sed -n 's|^ *uses: tommystandards/github/.github/workflows/check-workflows.yml@\([0-9a-f]\{40\}\).*|\1|p' "$ci")
    pins=$(curl -fsSL "https://raw.githubusercontent.com/tommystandards/github/$commit/.github/workflows/check-workflows.yml") ||
        { missing "the workflow linters' versions couldn't be read"; return; }
    actionlint=$(printf '%s\n' "$pins" | sed -n 's/^ *ACTIONLINT_VERSION: *//p')
    zizmor=$(printf '%s\n' "$pins" | sed -n 's/^ *ZIZMOR_VERSION: *//p')
    uv tool run --from "actionlint-py==$actionlint" actionlint &&
        GH_TOKEN=$(gh auth token) uv tool run "zizmor==$zizmor" --persona pedantic .
}

check 'Formatting' cargo fmt --all --check
check 'Rust standards' standards
check 'Clippy' cargo clippy --locked --all-targets --all-features -- -D warnings
if workflows_changed; then
    check 'Workflow lint' workflows
fi
[ $# -gt 0 ] || set -- --lib
check 'Tests' cargo test --locked --all-features --no-fail-fast "$@"

if [ -n "$failed" ]; then
    printf '\ncheck.sh: failed or could not run:%s\n' "$failed" >&2
    exit 1
fi
printf '\ncheck.sh: every check passed\n'
