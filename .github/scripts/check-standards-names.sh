#!/usr/bin/env bash
# Fails when TJ's code or documentation names a particular standards plugin or skill. TJ loads
# whatever a repository selects and relies on none of them (Tommy, 26 Nov, 5 Dec and 12 Dec
# 2026), so its code, messages and docs stay generic.
#
# It reads each tracked Rust file under src/ up to its first test module, a `mod` behind a
# `#[cfg(test)]` or `#[cfg(all(test, ...))]` attribute, since tests may use real plugins as
# fixtures; and build.rs, the installers, README.md, VISION.md and the Markdown under docs/. A
# name is `<plugin>@tjentic`; "the `<plugin>` plugin", other than "a `tjentic` plugin", which
# names the marketplace; `<plugin>:<skill>` for a plugin the repository's .claude/settings.json
# enables; a publisher, `<name>-standards`, other than inside a path or anchor such as
# docs/project-standards/; or a path into a plugin's skills, `plugins/<plugin>/skills/`. An example of a repository's settings may name plugins inside
# the fenced block right after the line `<!-- example: a repository's settings -->`.
#
# Usage: check-standards-names.sh [ROOT], ROOT being the repository, by default this one. Needs
# bash, Git, jq, awk and a grep with -P, such as GNU grep. Exits 1 on a name and 2 when it
# can't check.
set -euo pipefail
cd "${1:-$(dirname "$0")/../..}"
marker="<!-- example: a repository's settings -->"
plugins=$(jq -r '(.enabledPlugins // {}) | keys[] | select(endswith("@tjentic")) | sub("@tjentic$"; "")' \
  .claude/settings.json | paste -sd '|' -)
pattern="\\b[a-z0-9][a-z0-9-]*@tjentic\\b|\`(?!tjentic\`)[a-z0-9-]+\` plugins?\\b"
pattern+="|(?<![/#\\w-])[a-z0-9]+(?:-[a-z0-9]+)*-standards\\b(?![/\\w-])|\\bplugins/[a-z0-9-]+/skills/"
# A skill name ends at a word's end, but not inside a reference such as github:github.com/a/b.
[[ -z $plugins ]] || pattern+="|\\b(?:$plugins):[a-z][a-z0-9-]*\\b(?![./:@-]\\w)"

# Each line to check, as path:line:text.
lines() {
  git ls-files -z -- 'src/*.rs' build.rs | while IFS= read -r -d '' file; do
    awk -v file="$file" '
      /^[[:space:]]*#\[cfg\((all\()?test[,)]/ { test = 1; next }
      test && /^[[:space:]]*(pub(\([a-z]+\))? )?mod / { exit }
      !/^[[:space:]]*#\[/ { test = 0 }
      { print file ":" FNR ":" $0 }
    ' "$file"
  done
  git ls-files -z -- install.sh install.ps1 README.md VISION.md 'docs/*.md' |
    while IFS= read -r -d '' file; do
      awk -v file="$file" -v marker="$marker" '
        /^[[:space:]]*```/ {
          if (fenced) { fenced = 0; example = 0 } else { fenced = 1; example = pending }
          pending = 0
          next
        }
        $0 == marker { pending = 1; next }
        /[^[:space:]]/ { pending = 0 }
        !example { print file ":" FNR ":" $0 }
      ' "$file"
    done
}

scanned=$(mktemp)
trap 'rm -f "$scanned"' EXIT
if ! lines > "$scanned" || [[ ! -s $scanned ]]; then
  echo "cannot read the files to check" >&2
  exit 2
fi
status=0
found=$(grep -P -- "$pattern" "$scanned") || status=$?
case $status in
  0)
    echo "TJ's code and docs name no particular standards plugin or skill; found:" >&2
    echo "$found" >&2
    echo "Make the text generic, or mark a settings example with: $marker" >&2
    exit 1
    ;;
  1) echo "TJ's code and docs name no particular standards plugin or skill." ;;
  *)
    echo "grep failed with status $status, so nothing was checked" >&2
    exit 2
    ;;
esac
