# TJentic migration plan

## Current checkpoint

**29 November 2026.** The next work is the [core rebuild](#core-rebuild): TJentic's core is rebuilt in Rust around a driver per client before any feature is added. TJentic tracks its work in this repository's GitHub Issues ([tracker selection](../../.tjentic/tracker.toml)). Items for the remaining TJ Agents capabilities are filed only after the maintainer has reviewed the move-over list, one line per capability. Recovery merged in [PR #12](https://github.com/tjentic/tjentic/pull/12). Agent messaging, status subscriptions and dependency waits remain later workflow work. [Legacy sources and authoring evidence](SOURCES.md) · [Managed workflow roadmap](#managed-workflow-roadmap)

| Capability | Verified state | Where to resume |
| --- | --- | --- |
| Session store and recovery | [PR #12](https://github.com/tjentic/tjentic/pull/12) moves the session store into the Rust listener. Installed Linux tests recovered the original Claude and Codex UUIDs in their recorded directories after shutdown, delivered selected standards and TJ tools, and refused competing writers. Managed Codex terminals released the writer on exit. [PR #20](https://github.com/tjentic/tjentic/pull/20) moves the listener's stores from rusqlite to Diesel and keeps Python's `user_version` chain. [PR #12](https://github.com/tjentic/tjentic/pull/12) · [Decision record and evidence](STORE.md) · [Diesel decisions](STORE.md#diesel) | A live upgrade/import is a separate operator decision. Windows native recovery remains unverified. [Session import guide](../../docs/sessions/README.md#move-tj-agents-sessions-into-tj) |
| Work-item creation | [PR #13](https://github.com/tjentic/tjentic/pull/13) adds `tj item create` and the injected `create_item` tool for the project's chosen GitHub Issues or Azure Boards tracker. Both native hosts exercised both tracker fixtures. Eight calls produced four writes. Follow-up [PR #14](https://github.com/tjentic/tjentic/pull/14) confirms the parent and credential before recording a request, records a signed-out `gh` as unsent, and keeps one request identity for Windows line endings. [PR #16](https://github.com/tjentic/tjentic/pull/16) replaces the organization-URL variable: the user approves each Azure DevOps Server collection once with `tj item allow`. Live tracker writes remain unverified. [PR #13](https://github.com/tjentic/tjentic/pull/13) · [PR #14](https://github.com/tjentic/tjentic/pull/14) · [PR #16](https://github.com/tjentic/tjentic/pull/16) · [Design and verification](ITEMS.md) | TJentic tracks its own work in this repository's GitHub Issues ([tracker selection](../../.tjentic/tracker.toml)). Record every work item with `tj item create`, from the CLI or either managed host. [Tracker setup and retry guide](../../docs/items/README.md) |
| Project-selected standards and plugin repair | [PR #6](https://github.com/tjentic/tjentic/pull/6) merged at [`cd3f744`](https://github.com/tjentic/tjentic/commit/cd3f744edacfd6f6086cfa218ab84eb305e16770). Claude and Codex received each selected publisher’s text once on fresh launch across two unrelated repos, and zero in the unselected control. An intact install receipt could hide missing files. Explicit update now repairs that case. [Native check](https://github.com/tjentic/tjentic/actions/runs/46159877792) | Keep the two-repo switch and damaged-install cases when changing refresh. Automatic adoption in an already-open session is still a separate capability. |
| Managed sessions and linked PRs | [PR #5](https://github.com/tjentic/tjentic/pull/5) was exercised at [`71216a3`](https://github.com/tjentic/tjentic/tree/71216a3997d5e5f84b92b2745572e80e89406c11). On both hosts, ten simulated minutes of pending CI caused zero model requests. After an offline merge, duplicate observations produced one local closeout. The installed-wheel runs used real native clients, a local model endpoint and a simulated forge. [Native and platform checks](https://github.com/tjentic/tjentic/pull/5/checks) | Targeted review reproduced and fixed an unrelated nested bare repository appearing in recovery results and an accepted Claude handoff retry requiring Codex. Continue the inherited Python review with the workflow runner, checks and persistence. The preview opens handoff tabs in Kitty. Compare tmux and Windows Terminal with the legacy adapters before deciding their scope. Tracker and terminal cleanup follow recovery of the decision. |
| Session recovery | Superseded by the session store row above: `tj recover` searches Claude and Codex, and every resume runs through the managed launcher in the recorded directory. | Continue from the session store row. |
| Contributor plugin selection across repositories | New-repo setup and the project generators use a replaceable catalog that maps project inputs to publishers. An unrelated file type and publisher can be selected without changing the engine. [Template](https://github.com/tjentic/plugin-template/pull/4) · [Python](https://github.com/tjentic/python-standards/pull/6) · [Rust](https://github.com/tjentic/rust-standards/pull/8) | Keep each consumer’s selection explicit. Exercise both a selected checkout and an unrelated control when changing a generator or publisher. |

The [handoff assessment](https://github.com/tjentic/tjentic/pull/8) and [terminal guides](https://github.com/tjentic/tjentic/pull/9) document how the managed preview assesses routine implementation and consequential design review, and how to use the installed session, handoff and recovery commands.

### Full control of Claude and Codex

**Decided 29 November 2026.** TJentic replaces its launcher-only session layer with a driver it owns for each client. A ✔ marks a control point checked that day on Claude Code 2.1.332 and Codex 0.172.0, with throwaway profiles and a loopback model.

**Why TJ Agents broke.** Its binding and enforcement lived inside the clients, in hooks and inherited environment variables, and it had no channel into a running session.

- Binding happened once at launch, so updates reached only the next process. Later fixes typed `/reload-plugins` into Claude's composer and reached Codex only through a shared daemon. [Trace](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/live-session-plugin-refresh/GOAL.md#L89-L110) · [agent#63](https://github.com/tj-agents/agent/issues/63) · [cli#172](https://github.com/tj-agents/cli/pull/172)
- Hooks broke on the clients' own state: cache cleanup ([core#384](https://github.com/tj-agents/core/issues/384)), a Codex upgrade ([trace](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/event-driven-plugin-launch/GOAL.md#L93-L115)), hook trust ([core#402](https://github.com/tj-agents/core/issues/402)) and a removed Stop hook ([incident](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/workflow-agent-store/CONTINUATION-INCIDENT-20261023.md#L25-L46)). A child that inherited `TJ_RUN_*` killed its parent ([cli#90](https://github.com/tj-agents/cli/pull/90), [agent#173](https://github.com/tj-agents/agent/issues/173)).
- Relays built to compensate lost or repeated updates ([core#436](https://github.com/tj-agents/core/issues/436), [agent#288](https://github.com/tj-agents/agent/pull/288)).

Carry forward the Codex `--remote` acceptance case, which passed on Windows and Linux: same terminal, draft kept, next turn sees the new skill ([cli#172](https://github.com/tj-agents/cli/pull/172)). Also keep lane resolution that rejects an unknown lane ([resolver](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py)), direct writes of the pinned build ([agent#197](https://github.com/tj-agents/agent/pull/197)) and process containment ([tj_hook.rs](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/bin/tj_hook.rs)). Leave behind SessionStart binding, `TJ_*` variables, procedural hooks, polling relays, adapters inside a client and the bot identity.

**Architecture.** TJentic is the outer layer: the only thing the user starts and talks to. Claude Code and Codex run unmodified inside it. A TJ driver reaches each one through that client's own control interface, and behind the drivers TJ has one harness: sessions, the background runtime, messaging and the tools agents call. `tj codex` starts an app-server per session on a socket TJ owns, connects first, and attaches Codex's own terminal with `codex --remote`. TJ should relay that terminal's connection, so nothing reaches Codex except through TJ; the core design decides. `tj claude` drives `claude -p` in stream-json mode directly and serves the conversation over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP), so an existing client draws it. ACP v1 is stable, has a maintained [Rust SDK](https://github.com/agentclientprotocol/rust-sdk), and covers resume, permission prompts, slash commands, plans and subagents. Candidate terminal clients are [Nori CLI](https://github.com/tilework-tech/nori-cli) and [Toad](https://github.com/batrachianai/toad) (AGPL, last release May 2026). [CodeCompanion.nvim](https://github.com/olimorris/codecompanion.nvim), Zed and [T3 Code](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-acp.md) accept any ACP agent too. [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) is the reference for the mapping, but using it would take the control channel away from TJ.

| | Codex | Claude |
| --- | --- | --- |
| Plugins | Install the pins through the app-server (`plugin/install`). Apply them with `plugin/reconcile` and `config/batchWrite` with `reloadUserConfig`. | Pass `--plugin-dir` from a directory TJ owns, which loads without the shared registry ✔. Update it in place and send `reload_plugins` ✔. |
| Standards | `developerInstructions` at thread start ✔; later changes through `thread/inject_items`. | `appendSystemPrompt`; later changes in a context block on the next turn TJ sends. |
| Lanes | `thread/settings/update` ✔. `--disable multi_agent` removes native spawning ✔, and TJ's `delegate` tool starts the child thread on its lane. | Lane agents in `initialize.agents`. An `ask` rule for `Agent` sends every call to `can_use_tool`, and `updatedInput` sets the lane: the child ran on Haiku at low effort when the model asked for Opus ✔. Without the rule, Agent calls bypass TJ ✔. |
| TJ tools | `dynamicTools`, whose calls go to the client that started the thread ✔. | An SDK MCP server or `--mcp-config`. |
| Errors | A `report` tool ✔. | `SendFeedback` disallowed, replaced by `report`. |

`report` records the error with the session, `tj` version, command and output, and offers an issue in this repository through `tj item create`. Merge works the same on both: a checked-in ruleset per repository (none exist today), and a TJ `merge` tool that merges the exact head when project policy grants agents merge authority and the checks have passed.

**Gaps, where a client offers no control point:**

- Claude's interactive terminal has none. Its Remote Control runs through claude.ai, not through TJ.
- Claude can't unload a plugin directory: adding a second revision loads both ✔. `reload_plugins` doesn't rerun SessionStart, which no longer matters.
- Anthropic publishes no Rust SDK for Claude. TJ implements Claude's stream-json control messages itself, typed from the pinned client's SDK definitions, and native CI against the real client catches drift.
- Codex can't approve a native `spawnAgent` before the child starts.
- Codex fixes dynamic tools at thread start. Attaching the terminal to a TJ-started thread before its first turn is unverified: `thread/resume` answered "no rollout found". If it fails, TJ proxies the terminal's connection.
- The app-server is experimental. Generate TJ's types from the pinned version's schema and rerun native CI on every client upgrade. CI still pins Claude 2.1.296.

### Core rebuild

**Decided later on 29 November 2026,** replacing the piece-by-piece replacement order. Each fix so far reached into a client from outside the design; the core is rebuilt before TJentic grows.

- **One Rust program, `tj`.** It replaces the Python launcher, the separate `tj-listener` command and the hook-based plugin and standards code. Python stays only in standards publishers' scripts, and a checker is written in the language it checks.
- **Standards work without TJentic.** Publishers are ordinary plugins of skills that work in plain Claude Code or Codex. TJ loads a project's selection into each session in each client's own way, refreshes it while the session runs, and puts the conventions in front of the model from the start. No publisher assumes TJ: their SessionStart hooks and the bundled hook launcher go.
- **A merge reaches running sessions.** When a selected publisher merges a change, every running Claude and Codex session picks it up within seconds, with no restart and no person, through the reload calls in the table above. TJ's background runtime notices the change and hands it to each session's driver. Noticing sits behind one port. The first adapter asks GitHub whether each publisher's default branch moved, using a conditional request. An unchanged answer (304) costs nothing against the rate limit (checked 29 November 2026), so it can ask every few seconds. GitHub can't push to a desktop program without a public endpoint, and `gh event listen` (preview) covers single pull requests only. A hosted webhook relay can replace the adapter later without changing anything else.
- **Core first.** The core is the two drivers and the harness they share, with the control points above. Starting from items, handoff, messaging, status, worktree commands and the Neovim view wait for it. Legacy code is taken from where it is good and rewritten to the selected standards.
- **Done when** the core runs both clients, every function and type follows the selected Rust standards, and the maintainer can read and understand it.

Keep the store, recovery and tracker adapters, which are already Rust, and the native CI rig. Carry these acceptance cases into the core: the Codex `--remote` case above; live pins from A to B beside an unchanged control, then no change, a failed reload, an open draft, a second project's selection and a reconnect; a merge to a publisher reaching an open session of each client without a restart, which failed on 29 November 2026 when this conversation kept the lanes skill from before [agent-standards#6](https://github.com/tjentic/agent-standards/pull/6) and [#7](https://github.com/tjentic/agent-standards/pull/7) merged; and the handoff routing cases from PR #11. TJ's `delegate` replaces Codex's native subagent tools, so it must keep what they offer: message a running child, give it a follow-up task, wait for it, interrupt it and list children (Codex 0.172.0 protocol: `sendMessage`, `followupTask`, `wait`, `interruptAgent`, `listAgents`).

**Next action:** design the core in `docs/architecture/README.md`, written to documentation-standards and opening with a diagram of TJentic around the two clients. An independent L1 review and the maintainer's approval come before any code. Provision branch rulesets alongside: none exist on any TJentic repository.

### Learning and tutoring

**Decided 29 November 2026:** a long-term system that helps Tommy learn to code, starting with Rust, which the core is written in. TJ Agents' version was instructions only, and its progress lists were never filled in, apart from about 100 C++ entries. TJentic's current quiz keeps progress in a Git-ignored file on one machine.

- **Code does the bookkeeping; the agent does the teaching.**
  - Each language's standards repository holds its concept map as data: the concepts and their prerequisites.
  - Tommy's record lives in a private repository of his: what he has met, what he has shown he understands, and when to revisit it.
  - A small tool picks the next concept, records each answer and schedules reviews with a maintained spaced-repetition library.
- **Two skills.** `learn` explains a concept at his level. `tutor` asks a question, judges the answer and records the outcome through the tool. Neither treats code an agent wrote as evidence of what he knows.
- **It works without TJentic,** like every standards publisher.

**Next action:** a design proposal for Tommy's approval. It surveys spaced-repetition libraries and the legacy learning material, including the C++ entries to carry over, and decides the data formats and where each part lives.

**Open pull requests.** [PR #10](https://github.com/tjentic/tjentic/pull/10) is closed because its change reached main in [PR #12](https://github.com/tjentic/tjentic/pull/12). [PR #11](https://github.com/tjentic/tjentic/pull/11) is closed unmerged because it extends the launch path the core rebuild replaces. Its explicit recipient host, receipted transfer and [routing cases](https://github.com/tjentic/tjentic/blob/bccaf42bfa01a76580da8066feddab6bb013beb2/scripts/routing-eval/RESULTS.md) become handoff's acceptance. [PR #15](https://github.com/tjentic/tjentic/pull/15) is merged: legacy code is refactored to the selected standards when it moves.

**Remaining standards migration.** Port each subject from plugin-template into the convention format when a project first selects it, starting with C++. React is a framework, so it goes in its language's repository.

| Subject | Destination | Legacy source |
| --- | --- | --- |
| Tauri | `tauri` plugin in rust-standards | [tj-agents/rust](https://github.com/tj-agents/rust/tree/69bbaff0eb9b1c8df948f3a843abd8ada8be2df4/.agents/tauri) |
| C++ | New `cpp-standards` | [tj-agents/cpp](https://github.com/tj-agents/cpp/tree/5b116c470c951760f668825814cef0a5df11d763) |
| Bash | New `bash-standards` | [tj-agents/bash](https://github.com/tj-agents/bash/tree/de83012929d49cfb7eb91c8fb40fc30c587540bf) |
| .NET | New `dotnet-standards`, with an `aspire` plugin | tj-agents/dotnet `8aadd89` (private) · [tj-agents/aspire](https://github.com/tj-agents/aspire/tree/17fbb2ed7d6324bf0a57c3e08c824bc44cd8e045) |
| React | `react` plugin in a new `typescript-standards` | [tj-agents/react](https://github.com/tj-agents/react/tree/3b3b7fa09f703a5711e9d5b53fd4a4733437ee53) |

### How to continue a capability

Trace one real action through the old entry point, its tests and any relevant incident. Compare the outcome with the supported host today. Record whether to reuse, redesign, defer or retire the capability and why. Discuss a material trade-off if it is unclear who relies on the behavior. Keep a common operation such as `tj watch` and resolve the host once. When implementations diverge, give each host a matching module behind that operation.

In the PR or handoff, identify the legacy source, candidate revision, standards received or read **before editing**, how each moved component was refactored to those standards, and one repeatable before-and-after check through the installed entry point. Distinguish later review and runtime tests from authoring evidence. Mark unavailable evidence as unknown. Exercise both Claude and Codex for shared behavior. At handoff or merge, update the affected checkpoint row with the result, next action and a durable PR or commit link. A contributor in another checkout should be able to resume from that row alone.

Project migration instructions and handoffs travel with the repository that owns them. When another TJentic repository takes on a migration, its contributor instructions can point to [this checkpoint](https://github.com/tjentic/tjentic/blob/main/plans/migration/PLAN.md#current-checkpoint) and identify the capability. Keep a single copy of shared decisions here. Use a clean clone with fresh host profiles when verifying what a new contributor receives.

### Managed workflow roadmap

1. **Own a wait across restart.** Bind one item, exact native owner, PR, candidate revision and pending condition. Persist a receipt for the resulting decision. Check the forge on startup and reconnect. Deduplicate observations and verify ownership again before delivery. The legacy foreground flow lost the wait when the turn ended. PR #5 exercises the recovery case above. Klaus’s PR watcher and T3 Code’s restart test informed this design. [Klaus watcher](https://github.com/patflynn/klaus/blob/388535b350d65bf208ff3ef3db407b55fb40caef/internal/cmd/watch.go#L153-L171) · [T3 Code restart test](https://github.com/pingdotgg/t3code/blob/ae8c3c8d6a0397387f11a93908fc4f31f27ede14/apps/server/src/workflows/Workflows.test.ts#L1205-L1246)
2. **Bind checks and reviews to the candidate.** A change to uncommitted content can leave HEAD and porcelain status unchanged. Capture what was checked, route a failure to the implementer, and invalidate a verdict when that content changes. For a future required review, the standards publisher supplies the review method, TJ schedules an independent reviewer and the repository ruleset enforces its verdict for the exact head. Exercise a push of head B after review of A and a late duplicate verdict for A. [Legacy merge policy](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/policy/merging/SKILL.md) · [Native review procedure](https://github.com/tjentic/dev-standards/pull/2)
3. **Deliver results to the exact owner.** Preserve acknowledged handoff and keep a child’s result bound to its parent. Exercise Claude-to-Codex and Codex-to-Claude handoff, a retry after interruption, and a native approval outstanding during restart. Before cleanup, recheck the exact worktree for local changes and the session for pending work. For each host workaround, record a native-only check and rerun it on a relevant provider update.
4. **Refresh an active session.** Part of the [core rebuild](#core-rebuild). Updating the installed `tj` executable is a separate deployment decision.

### Tracker item creation

**PR #13 implements the shared create operation.** The CLI and injected tool resolve the project’s tracker, scope and write policy through the Rust listener. A GitHub repository can use GitHub Issues and a team can select Azure Boards even when its code is hosted on GitHub. Each tracker adapter owns its API, required fields and scoped item reference. When the destination is ambiguous, report what is missing before writing. The public API contracts describe the GitHub repository scope and the Azure organization, project and work-item type. [Create a GitHub issue](https://docs.github.com/en/rest/issues/issues#create-an-issue) · [Create an Azure Boards work item](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-items/create?view=azure-devops-rest-7.1)

TJ Agents already routed both host launchers through `tj item create`. Its GitHub adapter posted the issue before linking a parent and setting project status. Azure’s adapter created a typed work item before updating its state and parent relation. A failure after the first write can leave an item on the tracker. Preserve the scoped reference and recover the remaining operation on retry. Treat an unknown create outcome explicitly before issuing another write. [Legacy handoff caller](https://github.com/tj-agents/agent/blob/fe0b3cbb82693e2b231f9cb0dbdc505db8ef32a9/.agents/agent/runtime/work_item.py#L31-L67) · [Legacy GitHub adapter (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/packages/tj-work-items/src/tj_work_items/adapters/github.py#L184-L200) · [Legacy Azure adapter (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/packages/tj-work-items/src/tj_work_items/adapters/azure_devops.py#L165-L190) · [Legacy write tests (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/.agents/tests/test_write_boundary.py)

1. **Tracker acceptance.** Installed native clients verified creation and replay against both tracker fixtures. Live acceptance still requires a disposable GitHub repository and Azure Boards project authorized for writes. [Coverage and limits](ITEMS.md#installed-wheel-and-native-tools)
2. **Plan the remaining migration in Claude.** After the PRs merge and the project selects an authorized tracker, compare each remaining TJ Agents capability with TJentic and existing backlog items. Use `tj item create` for each adopted item. Record the outcome, source, reuse or redesign decision, acceptance case and dependencies. Review the backlog before starting implementation. [TJ Agents sources](SOURCES.md)
3. **Link items and recover sessions.** A tracker item and a native session can each exist independently. Link by tracker scope, provider, exact native session ID and worktree. Attach an existing session or launch one from the item. Repeat the attach after restart and verify a single link to the original worktree. Report a missing worktree before launch. Rehearse a repeatable upgrade using a backup of existing workflow items, handoffs and PR waits. Consult the project’s policy before transitioning the tracker and preserve unfinished work on hold or failed handoff. Prioritize recovery of unfinished work after PC shutdown, including exact resume and finding an earlier conversation on both hosts. The checkpoint above describes today’s Codex search and Claude resume coverage. [Legacy ownership](https://github.com/tj-agents/docs/blob/cdc67ed22a4eebd1ec1537431aea7910c4cee71d/WORKFLOW_AGENT_STORE.md) · [Legacy migration](https://github.com/tj-agents/docs/tree/cdc67ed22a4eebd1ec1537431aea7910c4cee71d/plans/plan-work-item-migration)
4. **Investigate machine setup.** Rehearse the same development workflow in fresh Windows and Linux checkouts. Trace any missing prerequisite to its owning package or versioned platform installer. Record which setup and recovery steps each platform actually needed.

### Future workflow delegation

Evaluate delegation in TJentic's workflow runtime. A managed session in any repository should be able to assign independent work that needs separate context to native subagents and collect their results. The parent retains the item and verifies the integrated outcome. Test the decision in a checkout with no project instructions or plugins. Two independent investigations should run separately, while a second step that depends on the first should wait for its result. Exercise the same case on both hosts before enabling automatic dispatch.

### Future discussion about work and personal projects

TJ Agents had an operation for stacking a dependent PR against its parent and a personal policy that projects explicitly adopted. Review those choices together before implementing project-specific delivery policy in TJentic. Decide which review and merge rules belong to the team, which preferences a developer may select, and how to handle a disagreement. A work repository should be able to use the terminal and its injected tools under its own rules. [Legacy stacked PR operation](https://github.com/tj-agents/core/blob/aaba9d02959eb26e329e5f5df8e2514b626a4617/.agents/engineering/operation/stack/SKILL.md) · [Personal adoption policy](https://github.com/tj-agents/personal/blob/250dfd34ee07325873ce702d0e36304af3827032/.agents/personal/policy/rules/SKILL.md)

Use two disposable repositories and the same developer profile. Give the team project a required review and sequential delivery, and let the personal project select dependent PRs. On each host, open the two repositories in turn and inspect the proposed PR base, reviewer and merge authority. A return to the first repository must restore its choices. These are example policies for the comparison. The design and defaults remain open.

## Setup history

[PR #1](https://github.com/tjentic/tjentic/pull/1) established shared contributor instructions, the Python environment, this plan and Ubuntu and Windows CI. The original plugin-update experiment followed one selected publisher from revision A to B with an unchanged control. The current checkpoint records the replacement for the original Markdown updater. [Hosted scaffold checks](https://github.com/tjentic/tjentic/actions/runs/45877677855)

## The developer's workflow

| Tomorrow morning | Where the developer goes | What TJentic must know |
| --- | --- | --- |
| Open the project | **Workspaces** | Resolve the Git repository and its linked worktrees. |
| Find an unfinished change | **Work items**, filtered to that workspace | Show open items, their state and linked conversations. A board presents these same records and transitions. |
| Pick up the conversation | Open the item's **Sessions**, or search Sessions directly when there is no tracker item | Show the provider, native session ID and recorded worktree. Report a missing directory before offering recovery choices. |
| Finish the work | Resume in the native terminal session, then inspect the completion receipt and item | Record the actual outcome. Preserve a worktree that still has authored changes or an explicit hold. |

Keep these three views in one product repo. Add a board or TUI when the underlying commands can complete the workflow. Inspect the existing Workboard picker before designing a new one. [Workboard picker](https://github.com/tomjseery/agent-workboard/blob/main/crates/cli/src/board.rs)

## Existing code and where it belongs

The existing implementations below are candidates. Port a component when a user action needs it and an installed build demonstrates the result.

| Existing source | What it does today | Destination and reason |
| --- | --- | --- |
| CLI | Rust executable and launcher, transcript readers, directory search, process supervision, messages and completion receipts. Its Python package already exposes process and path operations to Agent. | Bring the session reader and exact directory evidence into Sessions first. Preserve the command contracts as each capability arrives. Assess folder jumps, shell shortcuts and other utilities individually. |
| Agent | Managed Claude/Codex launch, session hooks, handoff, recovery, plugin selection, update and machine provisioning share an installer. | Put the provider-specific lifecycle operations behind the product commands. Package the minimum required bridge with TJentic. Split selected plugin maintenance from machine provisioning. |
| Agent Store | SQLite records work items, launches, native session bindings and worktree claims. Host state supplies liveness. | Preserve session identity and atomic claim semantics. At cutover, identify which live records must survive and rehearse their transfer from a backup. |
| Work Items | Shared tracker references, provider adapters and project-specific tracker profiles. | Put neutral operations and reference parsing under Work items. Prove item creation for GitHub Issues and Azure Boards through the common terminal operation. An organisation's tracker policy belongs in its own profile. |
| Core | Mixed development instructions, workflow rules and executable operations. The legacy item-start path calls the worktree creator through the enabled Base plugin. | Move the necessary Git operation to Workspaces. Keep planning, review and delegation preferences with their owner. |
| Personal and individual stack producers | Explicit project adoption, language rules, personal tracker choices and optional machine identity setup. | Publish separate `python-standards`, `rust-standards`, `cpp-standards` and `personal-standards` as they are adopted. Separate release histories let one project select only the stacks it uses and update just the package that changed. |
| Marketplace and Template | One catalogue records sources, dependencies and pins. Generation produces Claude and Codex manifests from authored content. | Keep one source for each reusable standards package and generate host packaging when needed. Reuse the existing catalogue if discovery needs it. Defer a new framework, universal plugin format and standalone updater until another real caller needs them. |
| Docs | Product vision, project selection model and operational decisions. | Keep relevant product behaviour and migration evidence in this repo. Put a personal or work policy beside the package that owns it. |

## Native hosts, standards and refresh

**TJentic should work in a plain repository with the user's own Claude or Codex account and zero personal plugins.** In the old code, a project without a plugin selection can skip standards checks and the CLI can search existing transcripts. Reliable managed binding and completion use Agent's lifecycle hooks, recovery uses its recorded bindings and working directory, and item-start needs the worktree creator from Base. The old full installer also pulls a private Work Items source. Treat a clean public install, independent launch and exact resume on each provider as acceptance tests for the replacement.

| Operation | Existing coupling | Direction |
| --- | --- | --- |
| Launch or recover a session | The supervisor starts the native host in the intended directory. Registration binds the launch to the provider ID. Recovery needs that binding, a transcript, an existing worktree and host liveness. A fresh project need not adopt the personal standards profile. | Ship essential provider bridges with the product. The user's native account, project instructions and permission choices continue to apply. Test normal use without personal plugins or changes to the user's shell startup. |
| Deliver a message | The current `tj message` routes Claude-to-Claude through the sending Claude session's native adapter. Codex and cross-host cases use a per-session feed. A stored feed entry and a native submission provide different evidence. | Keep one executable command. If Codex gains equivalent native delivery, change the Codex adapter and its capability tests. Preserve request identity, explicit outcomes and protection against double delivery. |
| Refresh a selected plugin | The existing updater checks source revisions and installed content, verifies host admission and reloads supported runtimes. It also invokes Agent installation to converge the CLI, Store, bindings and profiles. An embedded Codex process can require a restart. | Resolve selected packages and their dependency closure. Advance only changed pins. Report installation and live activation individually, preserve unsent drafts and expose the real host reload scope. Reuse one implementation if a standalone command and `tj plugins update` both need it. |
| Sync Tommy's machine or project policy | The installer also provisions shell profiles, Codex lanes, other tools and command bindings. Personal adoption can generate preferred instructions and configure identity. | Keep machine sync opt-in under Tommy's control. Let each repo select work or personal rules. Use checked-in Markdown for ordinary guidance. A plugin earns its place for reusable packaging, native discovery or executable integration. |

An account or checkout path cannot determine the user's preferred standard or tracker. Keep the same authored rules across hosts wherever possible. A runtime operation needed for correctness must work when no agent reads a skill.

Project setup should remember a developer's explicit choices across worktrees. The first push here exposed two independent prerequisites for the optional publishing profile. GitHub had to grant the selected App access to this repository, and the local Git helper had to recognise its owner. Check both when configuring a publishing destination, show which one needs attention and reuse the verified setup on subsequent pushes. Opening or resuming a local session requires neither publishing permission.

## First investigation after setup

Tommy reports longstanding bugs in terminal behaviour and plugin refresh. Duplicate instructions, stale executables and outdated installed plugin content are hypotheses. In a disposable checkout with isolated provider state, record the first discrepant observation before deciding what implementation to port.

| Question | Evidence |
| --- | --- |
| Which executable and adapter ran? | Record the path and version from a fresh terminal, the resolved shim, and the build the host loaded. Repeat with the old checkout and caches unavailable. |
| Where did each instruction come from? | Put distinct harmless markers in a project instruction and an optional plugin. Check each host with that plugin selected and unselected. Identify the source of any duplicate or stale marker. |
| Which recovery failures reproduce? | Check preview mutating state, a manually closed Linux tab reopening, a child taking its parent's binding and a vanished worktree falling back to the caller's directory. Report the tested version even when the case passes. |

## Candidate feature merges

The first useful milestone is finding yesterday's conversation and resuming it in the exact worktree on Arch. Aim to demonstrate that slice within the first few focused days after setup. Record real Claude, Codex and Windows runs before claiming support on each.

| Increment | Installed acceptance |
| --- | --- |
| Session search | Find a conversation by something said in it. Distinguish similarly named conversations in two worktrees by provider, ID and directory. Read a transcript with a torn final line. |
| Managed launch and exact resume | Launch in a linked worktree, make a turn, stop, then resume from another directory in a fresh terminal. Refuse a conflicting writer. Report a vanished worktree without launching in the wrong place. |
| Manual plugin update | Use Rust-only, Python-only and mixed projects. A Rust update changes Rust alone. Show installed and active versions. Preserve the last successful state on failure. Decide on background updates after the manual path works. |
| Messaging and handoff | Exercise all four host pairs. Distinguish stored, submitted, refused and unknown. Retrying a request or completing a parented handoff delivers the result once. |
| Work items and completion | Open an item, launch or resume its session in the linked worktree, finish from the terminal and inspect the receipt and tracker transition. A hold, missing final result or authored changes preserves the worktree. A merged PR alone cannot finish a session. |
| Cutover and archival | Test a clean Windows and Linux install with no private or legacy source access. Check repo URLs, release downloads and asset names, installer and CI pins, plugin identities, shims and checkout paths. The legacy Work Items installer pin `39c7c87` did not resolve during the audit. Test an upgrade against a backed-up database and return to the prior working build. Review old public visibility with Tommy before archiving. |

## Keeping each merge reviewable

1. Choose one user action. Compare the current provider capability and existing implementation. Record the reason for each component reused, replaced or discarded. Preserve the relevant attribution.
2. Exercise the installed candidate beside the working release using isolated state. Give Tommy one repeatable demonstration and the observed result. Record automated checks and live host runs individually.
3. Remove superseded paths, hooks, obsolete configuration and unused dependencies from the candidate. If it breaks a proven case, repair or revert before moving on.
4. Update the checkpoint with the evidence and next action. Start a fresh context.

T3 Code co-locates provider adapters and their tests and supplies a fake CLI for repeatable process tests. Adopt that boundary for changes such as a native Codex messaging transport, then exercise the real terminal. [T3 Code adapters](https://github.com/pingdotgg/t3code/tree/f28ced81b36027597c2fe45a1cc271e880975451/apps/server/src/orchestration-v2/Adapters) · [Fake CLI](https://github.com/pingdotgg/t3code/blob/f28ced81b36027597c2fe45a1cc271e880975451/packages/provider-testing/src/fakeCli.ts)

Vibetonomy's published launcher chooses a platform binary, supplies its bundled Claude bridge and inherits terminal input/output. Its explicit binary selection and missing-component error are worth comparing when investigating stale installations. [Published launcher](https://cdn.jsdelivr.net/npm/@vibetonomy/agent@1.7.8/bin/launch.js) · [Package manifest](https://registry.npmjs.org/@vibetonomy%2fagent/1.7.8)
