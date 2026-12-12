#!/usr/bin/env bash
# Fails when TJ's code or documentation names a particular standards plugin or skill. TJ loads
# whatever a repository selects and relies on none of them (Tommy, 26 Nov, 5 Dec and 12 Dec
# 2026), so its code, messages and docs stay generic.
#
# It reads the Rust source up to each file's first `#[cfg(test)]`, since tests may use real
# plugins as fixtures, and build.rs, the installers, README.md, VISION.md and the Markdown under
# docs/. A name is `<plugin>@tjentic`; "the `<plugin>` plugin", other than "a `tjentic`
# plugin", which names the marketplace; or `<plugin>:<skill>` for a plugin this repository's
# .claude/settings.json enables. An example of a repository's settings may name plugins inside
# the fenced block right after the line `<!-- example: a repository's settings -->`.
set -euo pipefail
cd "$(dirname "$0")/../.."
marker="<!-- example: a repository's settings -->"
plugins=$(jq -r '.enabledPlugins | keys[] | select(endswith("@tjentic")) | sub("@tjentic$"; "")' \
  .claude/settings.json | paste -sd '|')
if [[ -z $plugins ]]; then
  echo ".claude/settings.json enables no plugin of the tjentic marketplace to look for" >&2
  exit 2
fi
pattern="\\b[a-z0-9][a-z0-9-]*@tjentic\\b|\`(?!tjentic\`)[a-z0-9-]+\` plugins?\\b"
pattern+="|\\b(?:$plugins):[a-z][a-z0-9-]*\\b(?![./:@-])"

# Each line to check, as path:line:text.
lines() {
  git ls-files -z -- 'src/*.rs' build.rs | while IFS= read -r -d '' file; do
    awk -v file="$file" '/^#\[cfg\(test\)\]/ { exit } { print file ":" FNR ":" $0 }' "$file"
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

if found=$(lines | grep -P -- "$pattern"); then
  echo "TJ's code and docs name no particular standards plugin or skill; found:" >&2
  echo "$found" >&2
  echo "Make the text generic, or mark a settings example with: $marker" >&2
  exit 1
fi
echo "TJ's code and docs name no particular standards plugin or skill."
