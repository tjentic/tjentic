# Working on TJentic

Keep shared contributor instructions here. The root `CLAUDE.md` imports this file with `@AGENTS.md`.

Read the [vision](VISION.md) first. It says what TJentic is, who it's for, who owns what, what TJ never does and how work happens.

Before the first edit of any change, state its level and write the requirements and design it needs, as the `design` plugin says (`design:levels`, `design:write`); this repository's floors are in the [vision](VISION.md#5-how-work-happens). Each kind of document has one home, listed by `documentation:document-kinds`: requirements and designs in `designs/`, how TJ works now in `docs/`, and the vision in `VISION.md`. The docs check fails a design under `docs/` in CI.

## Until 10 December 2026: full speed

Tommy has usage to spend by 10 December 2026 and is often asleep while work runs. Until then:

- Don't save tokens at the work's expense. Spend extra usage on depth, such as a stronger lane or more checks, not on more agents at once; the `agent:lanes` split test still applies.
- Don't stop for a decision Tommy can check later. Take the option the design and the selected standards point to, and carry on. List it with its reason under "Decisions for Tommy to check" in the pull request and, marked as awaiting him, in the document that owns it.
- These still wait for Tommy: confirming a level where `design:levels` asks for it, and accepting requirements or a design, before which only research, spikes and documents go ahead; any decision the vision or a design reserves for him; merging a pull request that changes `VISION.md`, the Principles below, this section, or an accepted design's approach or requirements, which stays unmerged until he decides, though a design's delivery state, change log, awaiting-Tommy marks and a stage's mechanism write-up within the design's guarantees are routine; and anything that can't be undone or reaches outside the repository, such as changing merge authority, rulesets or credentials, publishing, force-pushing or destroying data. Opening a pull request in another publisher repository is routine.
- Leave each piece of work reviewed and ready to merge. The merge grant below applies as usual, and `main` stays frozen except for the Rust-only switch and fixes Tommy approves.

Remove this section on 10 December 2026, or sooner if TJ's unattended mode ([#394](https://github.com/tjentic/tjentic/issues/394)) ships. Source: Tommy, 5 December 2026.

## Principles

These come from the maintainer and govern every change. Where TJentic doesn't meet one yet, the gap and its next step belong in the [plan](plans/migration/PLAN.md).

- **TJentic controls the agent clients itself.** It is a wrapper, and can grow into a full terminal and harness, around Claude Code and Codex, so it reloads plugins, chooses models and applies project policy whenever it needs to, through interfaces it owns. Don't get that control by reaching into a client through hooks or other workarounds: TJ Agents did, and that is what made it fail. When a client offers TJentic no way to control something, record the gap in the plan instead of working around it.
- **An agent's mistake that TJentic could prevent is a TJentic gap.** Examples: a wrong lane, a skipped standard, a stale plugin. The fix is TJentic preventing it, not a note or memory entry asking agents to behave, and not a report to the client's vendor. Add the failure as an acceptance case to the [plan](plans/migration/PLAN.md) step that gives TJentic that control.
- **Full control over both clients.** That is why sessions start with `tj claude` and `tj codex` rather than the clients' own commands. Claude's interactive terminal accepts no outside control, so TJentic drives Claude programmatically and draws the conversation itself.
- **Nothing is kept current by hand.** One marketplace holds every plugin pin. TJentic keeps those pins up to date and reloads plugins in running sessions whenever it needs to. Nobody edits a pin by hand. Until TJentic opens pin pull requests itself, Renovate moves them, about every four hours, and the [plan](plans/migration/PLAN.md) records that gap.
- **TJentic requires the lane for delegated work and chooses the model and effort.** The agent states each delegation's lane and its reason, and TJentic turns the lane into a model and effort and refuses a delegation that has no lane, so no agent picks a model. When you delegate, `tj handoff` enforces this today: run the `agent:lanes` skill and pass `--lane` and `--reason`, and TJ sets the model and effort. Until TJentic's Claude driver does the same ([plan](plans/migration/PLAN.md#full-control-of-claude-and-codex), step 2), a native subagent still needs the `agent:lanes` skill first, and you pass the model and effort it gives. Source: Tommy, 2026-11-30. The Rust crate `tj`, at the repository's root, is the critical core, built to the selected standards and the plan by a capable model: a change to its structure, adding, removing, renaming, moving or reshaping a module, type, error or public interface, is L3 or a more capable lane unless the design or task already decides each part of it, its shape and where it lives (Tommy, 2026-12-01).
- **Agents merge their own pull requests** once the required checks pass. This is the repository's grant of merge authority. TJentic builds its merge tool and `tj approve` in step 3 of the [core design](designs/core.md#63-step-3-codex-driver-and-relay), and this line stays until the tool ships (Tommy, 2026-11-30).
- **Standards hold conventions and tasks; TJentic holds the harness.** Anything that changes or enhances how the agent runs is part of TJentic: you get it by using TJ, and without TJ you don't. Examples: stopping processes, reloading plugins, choosing lanes, merging, moving pins. A standards plugin holds conventions, the rules work follows, and tasks, procedures such as review or design. Standards are optional: every TJ feature works in a repository that selects none, and a selected standard only adds its conventions and tasks. Deterministic work is TJentic's code, not a skill: a rule asking agents to do a deterministic step correctly is a TJentic gap. Source: Tommy, 2026-11-30; standards are optional, 2026-12-02.

Source: Tommy, 2026-11-29, except where a principle gives its own.

## Migrating from TJ Agents

TJentic will replace TJ Agents. TJ Agents took months of work, but it carries design decisions we are not keeping, so TJentic rebuilds it from the ground up instead of refactoring it in place. Don't reinvent what already works: preserve the value of its research, incidents, tests and working code. TJentic owns managed sessions and injects workflow tools into Claude and Codex. Standards publishers own their rules, and each project chooses which to load.

Treat legacy code as a reference, not a template. Code that moves from TJ Agents is refactored to this project's selected standards in the same change. Copying it unchanged carries over the design TJentic exists to replace. Decide what to keep, redesign or retire for the code's structure as well as its behavior.

Having received the standards does not show that code follows them. Before a PR leaves draft, check every new or moved function and type against the selected standards. Brief any independent reviewer with those standards as a primary review dimension, not a secondary one.

Don't carry over TJ Agents' machinery or configuration. There is no bot identity, TJ Agents' `tj approve`, `gh` or `git` wrapper or injected environment: agents use the developer's own `gh` login and never approve a pull request on the developer's behalf. TJ's own GitHub App is different: only TJ's code uses it, for checks it has verified and approvals the developer gives, as the [vision](VISION.md) says. TJentic's project settings, including merge authority, live in the repository's `.tjentic/` folder, so never propose or read TJ Agents' `.agents/repository.json`. If a TJ Agents command, skill or path turns up, flag it for removal. Why: a stale agent note made an agent propose `.agents/repository.json` on 2026-11-29, and a `tj approve` instruction from TJ Agents failed against TJentic's `tj`. Source: Tommy, 2026-11-29.

For migration work, start with the [current checkpoint](plans/migration/PLAN.md#current-checkpoint). Use the capability’s legacy behavior and failures to decide what to keep or redesign. Split work across agents or pull requests only as the `agent:lanes` split test allows. Keep the checkpoint, evidence and next action in the tracked plan so another contributor can continue from a fresh clone, and each decision in the document that owns it: the vision, a design or the rule it sets.

## Verify a contribution

Keep shared fixes and project configuration in Git. When a change requires machine setup, ship the steps through the repo’s installer (`install.sh` on Unix and `install.ps1` on Windows). Verify from a fresh clone with a clean user profile.

Run the checks from the TJentic checkout, as CI does on Linux and Windows.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
check-rust-standards --root .
```

On Unix, the process cases in `tests/it/processes.rs` drive a terminal through `tmux` and an interactive `bash`, which GitHub's Ubuntu runners have; install both first, from your system's packages.

The native cases in `tests/it/native` need Claude Code and Codex at the versions `clients.toml` pins, so `cargo test` skips them and CI's native jobs run them. To run them locally, do what `.github/actions/native-cases` does:

1. Install those versions with `npm install --prefix <folder>` in a scratch folder, then run `node install.cjs` in its `node_modules/@anthropic-ai/claude-code`, since npm 12 skips that script and leaves Claude Code's program unplaced.
2. Put the clients first on `PATH`: `node_modules/.bin` on Linux and macOS. On Windows, put the folders holding `claude.exe` and `codex.exe` instead, `node_modules/@anthropic-ai/claude-code/bin` and the `bin` folder under Codex's `vendor`, because Windows doesn't start npm's `.cmd` shims for `tj` or the tests.
3. Run `cargo test --locked --test it -- --ignored native::`. Each case makes its own scratch profiles.

After editing a workflow or action, lint them as `github-actions:testing` says; CI's Workflows job runs the same tools. After editing `require-item.yml`, run `.github/tests/require-item/run.sh` on Linux x86_64, as CI's item check cases do: it needs `yq` 4 and GNU tools, and downloads taplo's Linux program. The Rulesets hold check reads GitHub's live rules with your `gh` login: `cargo test --locked --test it -- --ignored --nocapture rulesets::`.

CI installs `check-rust-standards` at the commit `.github/workflows/ci.yml` pins. A change to the store's baseline under `migrations/` regenerates `src/sqlite/schema.rs`, as `diesel.toml` says, and CI fails when it is stale.

Verify the installed entry point when a change affects a provider or a user’s terminal.

Don't test a development build of TJentic against your real data. A build from another baseline resets TJ's store the first time it opens it, after copying it beside itself, and the installed `tj` may then refuse the new one. Before a manual run, point TJ's folders and the clients' profiles at empty scratch folders: `XDG_STATE_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` on Unix, `LOCALAPPDATA` and `APPDATA` on Windows, and `CLAUDE_CONFIG_DIR` and `CODEX_HOME` on both. Back up the live store before switching to a new build. The tests already isolate themselves; manual runs don't.

When implementing a generic requirement, treat named examples as test cases. During review, trace each restriction to the requirement or an upstream contract and exercise a valid case the request never named.

For standards discovery, open two unrelated repositories with different plugin selections using the same native profile. Check the first request from the installed command against each repository’s selected publisher content.
