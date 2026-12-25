# Working on TJentic

The skills of the `tjentic` plugin say what TJentic is, who it's for, who owns what and what TJ never does. If `tjentic:overview` isn't already in your instructions, read [it](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/overview/SKILL.md) first.

## Principles

The rules below stay here only until TJ's code or a skill holds them. Add no new rule to this file: a step with one right result goes in TJ's code or CI, a judgement only about developing TJentic in the `tjentic` plugin of [tjentic/standards](https://github.com/tjentic/standards), and any other judgement in the publisher that owns its subject.

- **Nobody edits a plugin pin by hand.** Until TJentic opens pin pull requests itself, Renovate moves the pins of the marketplace this repository declares, about every four hours. The [plan](plans/migration/PLAN.md#full-control-of-claude-and-codex) records that gap. Source: Tommy, 2026-11-29; the declared marketplace, 2026-12-12 and 2026-12-13.
- **TJentic requires the lane for delegated work and chooses the model and effort.** The agent states each delegation's lane and its reason, and TJentic turns the lane into a model and effort and refuses a delegation that has no lane, so no agent picks a model. When you delegate, `tj handoff` enforces this today: pass `--lane` and `--reason`, and TJ sets the model and effort. Until TJentic's Claude driver does the same ([plan](plans/migration/PLAN.md#full-control-of-claude-and-codex), step 2), you pass a native subagent the model and effort `tj lanes` prints for its lane. Source: Tommy, 2026-11-30. The Rust crate `tj`, at the repository's root, is the critical core, built to the selected standards and the plan by a capable model: a change to its structure, adding, removing, renaming, moving or reshaping a module, type, error or public interface, is L3 or a more capable lane unless the design or task already decides each part of it, its shape and where it lives (Tommy, 2026-12-01).
- **Agents merge their own pull requests** once the required checks pass. This is the repository's grant of merge authority. TJentic builds its merge tool and `tj approve` in step 3 of the [core design](designs/core.md#63-step-3-codex-driver-and-relay), and this line stays until the tool ships (Tommy, 2026-11-30).

## Migrating from TJ Agents

For migration work, start with the [current checkpoint](plans/migration/PLAN.md#current-checkpoint). Use the capability’s legacy behavior and failures to decide what to keep or redesign. Keep the checkpoint, evidence and next action in the tracked plan so another contributor can continue from a fresh clone, and each decision in the document that owns it: a skill, a design or the item it is about.

## Verify a contribution

Run the local checks with one command from the TJentic checkout, before each push. On Windows, use Git Bash. Name the integration tests that cover your change; CI runs the full suite on Linux and Windows.

```sh
./check.sh                       # with the unit tests
./check.sh --test it github::    # with the tests `cargo test` selects so
```

It installs `check-rust-standards` at the commit `.github/workflows/ci.yml` pins, and also lints the workflows when `.github/` changed, which needs [uv](https://docs.astral.sh/uv). It fails, naming the check, when one can't run.

On Unix, the process cases in `tests/it/processes.rs` drive a terminal through `tmux` and an interactive `bash`, which GitHub's Ubuntu runners have; install both first, from your system's packages.

The native cases in `tests/it/native` need Claude Code and Codex at the versions `clients.toml` pins, so `cargo test` skips them and CI's native jobs run them. To run them locally, do what `.github/actions/native-cases` does:

1. Install those versions with `npm install --prefix <folder>` in a scratch folder, then run `node install.cjs` in its `node_modules/@anthropic-ai/claude-code`, since npm 12 skips that script and leaves Claude Code's program unplaced.
2. Put the clients first on `PATH`: `node_modules/.bin` on Linux and macOS. On Windows, put the folders holding `claude.exe` and `codex.exe` instead, `node_modules/@anthropic-ai/claude-code/bin` and the `bin` folder under Codex's `vendor`, because Windows doesn't start npm's `.cmd` shims for `tj` or the tests.
3. Run `cargo test --locked --test it -- --ignored native::`. Each case makes its own scratch profiles.

After editing `require-item.yml`, run `.github/tests/require-item/run.sh` on Linux x86_64, as CI's item check cases do: it needs `yq` 4 and GNU tools, and downloads taplo's Linux program. The Rulesets hold check reads GitHub's live rules with your `gh` login: `cargo test --locked --test it -- --ignored --nocapture rulesets::`.

Don't test a development build of TJentic against your real data. A build with a new migration updates TJ's store the first time it opens it and seals the old one, which the installed `tj` then refuses. Before a manual run, point TJ's folders and the clients' profiles at empty scratch folders: `XDG_STATE_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` on Unix, `LOCALAPPDATA` and `APPDATA` on Windows, and `CLAUDE_CONFIG_DIR` and `CODEX_HOME` on both. The tests already isolate themselves; manual runs don't.

When implementing a generic requirement, treat named examples as test cases. During review, trace each restriction to the requirement or an upstream contract and exercise a valid case the request never named.

For standards discovery, open two unrelated repositories with different plugin selections using the same native profile. Check the first request from the installed command against each repository’s selected publisher content.
