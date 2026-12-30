#!/bin/sh
# Install tj with Cargo, from main by default, a checkout's folder, or one commit, and leave it
# the one tj on PATH. Run it from anywhere; it needs git, a C compiler, and curl when neither
# rustup nor Cargo is installed.
#
#   ./install.sh                     follow main, so tj updates itself
#   ./install.sh --branch NAME       follow another branch
#   ./install.sh --commit COMMIT     pin one commit, all 40 digits, which tj never updates
#   ./install.sh --path FOLDER       build a checkout as it is, which tj never updates
#   ./install.sh --repository URL    install from another clone of the repository
set -eu

repository=https://github.com/tjentic/tjentic.git
branch=main
commit=
folder=
hidden=

fail() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case $1 in
        --branch) branch=${2:?--branch needs a name}; shift 2 ;;
        --commit) commit=${2:?--commit needs a commit}; shift 2 ;;
        --path) folder=${2:?--path needs a folder}; shift 2 ;;
        --repository) repository=${2:?--repository needs a URL}; shift 2 ;;
        -h | --help) sed -n '2,10s/^# \{0,1\}//p' "$0"; exit 0 ;;
        *) fail "unknown argument ${1%%[=:]*}; see --help" ;;
    esac
done
# Cargo would print a login in the URL and keep it in its record, so only an SSH user name may be there.
case $repository in
    *://*)
        address=${repository#*://}
        address=${address%%[/?#]*}
        case ${repository%%://*}://$address in
            ssh://*:*@* | git+ssh://*:*@* | ssh+git://*:*@*) login=1 ;;
            ssh://* | git+ssh://* | ssh+git://*) login= ;;
            *@*) login=1 ;;
            *) login= ;;
        esac
        [ -z "$login" ] ||
            fail "the --repository URL holds a credential; give the URL without it, and keep the login in a Git credential helper"
        # A password may hold an unencoded /, ? or #, which ends the address before its @, so
        # neither this script nor Git shows a URL with an @ after its address.
        case ${repository#*://"$address"} in
            *@*) hidden="the --repository URL, not shown since it may hold a credential" ;;
        esac
        ;;
esac
[ -n "${HOME:-}" ] || fail "HOME isn't set"
# Git fetches a commit only by its full ID.
case $commit in
    '') ;;
    *[!0-9a-f]*) fail "--commit needs the full 40-digit commit; git rev-parse prints it from a short one in a clone" ;;
    *) [ ${#commit} -eq 40 ] || fail "--commit needs the full 40-digit commit; git rev-parse prints it from a short one in a clone" ;;
esac
command -v git >/dev/null || fail "git isn't on PATH"

# The build and the C compiler's temporary files stay out of a small /tmp, under TJ's cache
# folder, where self-update builds too, so a later update reuses this build's dependencies.
case ${XDG_CACHE_HOME:-} in
    /*) cache=$XDG_CACHE_HOME/tjentic ;;
    *) cache=$HOME/.cache/tjentic ;;
esac
build=$cache/build
mkdir -p "$build/tmp" "$build/target"
export TMPDIR="$build/tmp" CARGO_TARGET_DIR="$build/target" GIT_TERMINAL_PROMPT=0

# The files the build reads its toolchain from: the checkout's, or the fetched commit's.
if [ -n "$folder" ]; then
    folder=$(cd "$folder" && pwd) || fail "$folder isn't a folder"
    [ -f "$folder/Cargo.toml" ] || fail "$folder isn't a checkout of tjentic"
    expected=$(git -C "$folder" rev-parse HEAD) || fail "$folder isn't a Git checkout"
    show() { cat "$folder/$1" 2>/dev/null; }
else
    # A fresh repository, so a fetch that was stopped leaves no lock in the way, named with
    # --git-dir, since safe.bareRepository=explicit refuses one found from its folder.
    source=$build/source.git
    rm -rf "$source"
    git init --quiet --bare --template= "$source"
    wanted=${commit:-refs/heads/$branch}
    if [ -n "$hidden" ]; then exec 3>/dev/null; else exec 3>&2; fi
    git --git-dir="$source" fetch --quiet --depth=1 --no-tags -- "$repository" "$wanted" 2>&3 ||
        fail "can't fetch $wanted from ${hidden:-$repository}"
    exec 3>&-
    expected=$(git --git-dir="$source" rev-parse FETCH_HEAD)
    show() { git --git-dir="$source" show "FETCH_HEAD:$1" 2>/dev/null; }
fi
channel=$(show rust-toolchain.toml | sed -n 's/^channel *= *"\(.*\)".*/\1/p')
minimum=$(show Cargo.toml | sed -n 's/^rust-version *= *"\(.*\)".*/\1/p')

# The toolchain the source pins, through rustup, or any Cargo at or above its rust-version.
# With neither, rustup is installed with its minimal profile.
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export CARGO_HOME
shell_path=$PATH
PATH=$CARGO_HOME/bin:$PATH
if ! command -v rustup >/dev/null && ! command -v cargo >/dev/null; then
    command -v curl >/dev/null || fail "neither Cargo nor curl is on PATH; install rustup from https://rustup.rs"
    echo "install.sh: installing rustup's minimal profile"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
        sh -s -- -y --quiet --profile minimal --default-toolchain none
fi
if command -v rustup >/dev/null && [ -n "$channel" ]; then
    rustup toolchain install "$channel" --profile minimal
    # Through rustup run, since only rustup's own cargo reads +channel, and another may come first.
    cargo="rustup run $channel cargo"
elif command -v cargo >/dev/null; then
    cargo=cargo
    if [ -n "$minimum" ]; then
        have=$(cargo --version | sed -n 's/^cargo \([0-9][0-9.]*\).*/\1/p')
        lowest=$(printf '%s\n%s\n' "$minimum" "$have" | sort -t. -k1,1n -k2,2n -k3,3n | head -n 1)
        [ "$lowest" = "$minimum" ] || fail "cargo $have is older than $minimum, which tj needs; install rustup from https://rustup.rs"
    fi
else
    fail "cargo isn't on PATH"
fi

# --locked builds exactly the dependencies CI tested.
if [ -n "$folder" ]; then
    set -- --path "$folder"
elif [ -n "$commit" ]; then
    set -- --git "$repository" --rev "$expected"
else
    set -- --git "$repository" --branch "$branch"
fi
# The root named, so Cargo's own install.root setting can't put tj where this script doesn't look.
root=${CARGO_INSTALL_ROOT:-$CARGO_HOME}
# The build reads its commit from Git; this makes Cargo read it again in a shared target folder.
# shellcheck disable=SC2086 # the command is its words
TJ_EXPECTED_COMMIT=$expected $cargo install --locked --force --root "$root" "$@" tj

tj=$root/bin/tj
built=$("$tj" --version) || fail "$tj doesn't run"
if [ -z "$folder$commit" ]; then
    # The branch can move between the fetch and Cargo's own; its record names what it built.
    # The commit is the 40 digits after the key's last #, since a branch name may hold a #, and a
    # key has no spaces after its version, so the match stays inside it.
    expected=$(sed -n 's/.*"tj [^ ]* (git+[^ ]*#\([0-9a-f]\{40\}\))".*/\1/p' "$root/.crates2.json")
    [ -n "$expected" ] || fail "$root/.crates2.json names no commit for tj"
fi
[ "${built##* }" = "$expected" ] || fail "$tj --version printed '$built', not the commit it was built from, $expected"

# Cargo's bin folder on PATH for new shells too. A new login shell reads the profiles, not this
# script's PATH, which a caller may have set up itself, so the line goes in whether or not this PATH
# holds the folder. The check below reads this PATH, with the folder added when it lacked it.
bin=$root/bin
case :$shell_path: in
    *":$bin:"*) ;;
    *) shell_path=$bin:$shell_path ;;
esac
# As rustup's own does, so a shell that already holds the folder keeps its order.
line="case \":\$PATH:\" in *\":$bin:\"*) ;; *) export PATH=\"$bin:\$PATH\" ;; esac"
# What earlier versions of this script wrote.
earlier="export PATH=\"$bin:\$PATH\""
# As rustup does: ~/.profile, the bash files that exist, since a login bash with
# ~/.bash_profile skips ~/.profile, and zsh's ~/.zshenv wherever zsh is installed, since
# zsh never reads ~/.profile.
zshenv=${ZDOTDIR:-$HOME}/.zshenv
for profile in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.bash_login" "$zshenv"; do
    case $profile in
        "$HOME/.profile") ;;
        "$zshenv") [ -f "$profile" ] || command -v zsh >/dev/null || continue ;;
        *) [ -f "$profile" ] || continue ;;
    esac
    grep -qxF "$line" "$profile" 2>/dev/null && continue
    grep -qxF "$earlier" "$profile" 2>/dev/null && continue
    # A profile that can't be written, as one linked into a read-only store, doesn't stop the
    # install: the line is for the user to add.
    { printf '\n# Added by tjentic install.sh\n%s\n' "$line" >>"$profile"; } 2>/dev/null ||
        echo "install.sh: can't write $profile; add this line to it: $line" >&2
done

# The Python tj, which uv installed, goes once the new one runs.
if command -v uv >/dev/null && uv tool list 2>/dev/null | grep -q '^tjentic '; then
    echo "install.sh: uninstalling the Python tj that uv installed"
    uv tool uninstall tjentic
fi
found=$(PATH=$shell_path; command -v tj) || fail "tj isn't on PATH"
[ "$found" = "$tj" ] || fail "$found comes before $tj on PATH; remove it"
# An earlier build, as when you roll back, has no programs for chats in apps.
if "$tj" agents --help >/dev/null 2>&1; then
    "$tj" agents || echo "install.sh: tj works in a terminal, but chats in apps need the step above" >&2
elif [ -e "$bin/tj-claude" ] || [ -e "$bin/tj-codex" ]; then
    echo "install.sh: this build doesn't run chats in apps; point your app back at claude and codex" >&2
fi
echo "install.sh: installed $built at $tj"
echo "Open a new terminal in your project and run tj setup."
