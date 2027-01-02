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
    # Git for Windows may check this file out with CRLF line endings.
    commit=$(tr -d '\r' <"$ci" |
        sed -n "s|^ *cargo install .*--git $repository --rev \([0-9a-f]\{40\}\) check-rust-standards\$|\1|p")
    [ ${#commit} -eq 40 ] || { missing "$ci doesn't name one commit of check-rust-standards"; return; }
    # Named, so that a Cargo set to install elsewhere still puts it where it is run from.
    root=${CARGO_HOME:-$HOME/.cargo}
    if ! cargo install --list --root "$root" | grep -q "^check-rust-standards .*#$(printf %.8s "$commit")"; then
        cargo install --locked --root "$root" --git "$repository" --rev "$commit" check-rust-standards ||
            { missing "check-rust-standards couldn't be installed"; return; }
    fi
    "$root/bin/check-rust-standards" --root .
}

workflows_changed() {
    base=$(git merge-base origin/main HEAD) || return 0
    [ -n "$(git diff --name-only "$base" -- .github; git ls-files --others --exclude-standard -- .github)" ]
}

# The versions are in the reusable workflow that CI's Workflows job calls.
workflows() {
    command -v uv >/dev/null || { missing "uv isn't installed: see https://docs.astral.sh/uv"; return; }
    # Without it, actionlint passes without reading what a `run:` step does.
    command -v shellcheck >/dev/null || { missing "shellcheck isn't installed: see https://www.shellcheck.net"; return; }
    token=$(gh auth token) || { missing "gh isn't installed or logged in: run gh auth login"; return; }
    commit=$(sed -n 's|^ *uses: tommystandards/github/.github/workflows/check-workflows.yml@\([0-9a-f]\{40\}\).*|\1|p' "$ci")
    pins=$(curl -fsSL "https://raw.githubusercontent.com/tommystandards/github/$commit/.github/workflows/check-workflows.yml") ||
        { missing "the workflow linters' versions couldn't be read"; return; }
    actionlint=$(printf '%s\n' "$pins" | sed -n 's/^ *ACTIONLINT_VERSION: *//p')
    zizmor=$(printf '%s\n' "$pins" | sed -n 's/^ *ZIZMOR_VERSION: *//p')
    uv tool run --from "actionlint-py==$actionlint" actionlint &&
        GH_TOKEN=$token uv tool run "zizmor==$zizmor" --persona pedantic .
}

cargo_test() {
    cargo test --locked --all-features --no-fail-fast "$@"
}

listed() {
    cargo_test "$@" --list 2>/dev/null | grep -c ': test$'
}

# `cargo test` succeeds when its filter selects no test, or only ignored ones.
tests() {
    cargo_test "$@" || return
    case " $* " in *' -- '*) ;; *) set -- "$@" -- ;; esac
    case " $* " in *ignored*) ignored=0 ;; *) ignored=$(listed "$@" --ignored) ;; esac
    [ "$(listed "$@")" -gt "$ignored" ] || missing "no test ran: cargo test $*"
}

check 'Formatting' cargo fmt --all --check
check 'Rust standards' standards
check 'Clippy' cargo clippy --locked --all-targets --all-features -- -D warnings
if workflows_changed; then
    check 'Workflow lint' workflows
fi
[ $# -gt 0 ] || set -- --lib --bins
check 'Tests' tests "$@"

if [ -n "$failed" ]; then
    printf '\ncheck.sh: failed or could not run:%s\n' "$failed" >&2
    exit 1
fi
printf '\ncheck.sh: every check passed\n'
