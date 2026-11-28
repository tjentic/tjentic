# TJentic migration plan

## Current checkpoint

**28 November 2026.** Project-selected standards delivery is on `main`. The managed terminal and listener are in a separate review. Start with the row for the capability you are changing. The [legacy sources and authoring evidence](SOURCES.md) identify where to look in TJ Agents and what is known about the earlier TJentic contributions.

| Capability | Verified state | Where to resume |
| --- | --- | --- |
| Project-selected standards and plugin repair | [PR #6](https://github.com/tjentic/tjentic/pull/6) merged at [`cd3f744`](https://github.com/tjentic/tjentic/commit/cd3f744edacfd6f6086cfa218ab84eb305e16770). Claude and Codex received each selected publisher’s text once on fresh launch across two unrelated repos, and zero in the unselected control. An intact install receipt could hide missing files. Explicit update now repairs that case. [Native check](https://github.com/tjentic/tjentic/actions/runs/46159877792) | Keep the two-repo switch and damaged-install cases when changing refresh. Automatic adoption in an already-open session is still a separate capability. |
| Managed sessions and linked PRs | [PR #5](https://github.com/tjentic/tjentic/pull/5) was exercised at [`71216a3`](https://github.com/tjentic/tjentic/tree/71216a3997d5e5f84b92b2745572e80e89406c11). On both hosts, ten simulated minutes of pending CI caused zero model requests. After an offline merge, duplicate observations produced one local closeout. The installed-wheel runs used real native clients, a local model endpoint and a simulated forge. [Native and platform checks](https://github.com/tjentic/tjentic/pull/5/checks) | Targeted review reproduced and fixed an unrelated nested bare repository appearing in recovery results and an accepted Claude handoff retry requiring Codex. Continue the inherited Python review with the workflow runner, checks and persistence. The preview opens handoff tabs in Kitty. Compare tmux and Windows Terminal with the legacy adapters before deciding their scope. Tracker and terminal cleanup follow recovery of the decision. |
| Session recovery | Both managed launchers in PR #5 can resume an exact native session ID. Phrase search through `tj recover` covers Codex. | Evaluate Claude transcript search independently. Reproduce finding an assistant reply across linked worktrees, resuming the exact ID and handling a missing checkout. |
| Contributor plugin selection across repositories | New-repo setup and the project generators use a replaceable catalog that maps project inputs to publishers. An unrelated file type and publisher can be selected without changing the engine. [Template](https://github.com/tjentic/plugin-template/pull/4) · [Python](https://github.com/tjentic/python-standards/pull/6) · [Rust](https://github.com/tjentic/rust-standards/pull/8) | Keep each consumer’s selection explicit. Exercise both a selected checkout and an unrelated control when changing a generator or publisher. |

The [handoff assessment](https://github.com/tjentic/tjentic/pull/8) and [terminal guides](https://github.com/tjentic/tjentic/pull/9) have separate reviews above the managed terminal. The former preserves an existing preview calibration for routine implementation and consequential design review. The latter carries the local guide structure forward using the current commands.

### How to continue a capability

Trace one real action through the old entry point, its tests and any relevant incident. Compare the outcome with the supported host today. Record whether to reuse, redesign, defer or retire the capability and why. Discuss a material trade-off if it is unclear who relies on the behavior. Keep a common operation such as `tj watch` and resolve the host once. When implementations diverge, give each host a matching module behind that operation.

In the PR or handoff, identify the legacy source, candidate revision, standards received or read **before editing**, and one repeatable before-and-after check through the installed entry point. Distinguish later review and runtime tests from authoring evidence. Mark unavailable evidence as unknown. Exercise both Claude and Codex for shared behavior. At handoff or merge, update the affected checkpoint row with the result, next action and a durable PR or commit link. A contributor in another checkout should be able to resume from that row alone.

Project migration instructions and handoffs travel with the repository that owns them. When another TJentic repository takes on a migration, its contributor instructions can point to [this checkpoint](https://github.com/tjentic/tjentic/blob/main/plans/migration/PLAN.md#current-checkpoint) and identify the capability. Keep a single copy of shared decisions here. Use a clean clone with fresh host profiles when verifying what a new contributor receives.

### Managed workflow roadmap

1. **Own a wait across restart.** Bind one item, exact native owner, PR, candidate revision and pending condition. Persist a receipt for the resulting decision. Check the forge on startup and reconnect. Deduplicate observations and verify ownership again before delivery. The legacy foreground flow lost the wait when the turn ended. PR #5 exercises the recovery case above. Klaus’s PR watcher and T3 Code’s restart test informed this design. [Klaus watcher](https://github.com/patflynn/klaus/blob/388535b350d65bf208ff3ef3db407b55fb40caef/internal/cmd/watch.go#L153-L171) · [T3 Code restart test](https://github.com/pingdotgg/t3code/blob/ae8c3c8d6a0397387f11a93908fc4f31f27ede14/apps/server/src/workflows/Workflows.test.ts#L1205-L1246)
2. **Bind checks and reviews to the candidate.** A change to uncommitted content can leave HEAD and porcelain status unchanged. Capture what was checked, route a failure to the implementer, and invalidate a verdict when that content changes. For a future required review, the standards publisher supplies the review method, TJ schedules an independent reviewer and the repository ruleset enforces its verdict for the exact head. Exercise a push of head B after review of A and a late duplicate verdict for A. [Legacy merge policy](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/policy/merging/SKILL.md) · [Native review procedure](https://github.com/tjentic/dev-standards/pull/2)
3. **Deliver results to the exact owner.** Preserve acknowledged handoff and keep a child’s result bound to its parent. Exercise Claude-to-Codex and Codex-to-Claude handoff, a retry after interruption, and a native approval outstanding during restart. Before cleanup, recheck the exact worktree for local changes and the session for pending work. For each host workaround, record a native-only check and rerun it on a relevant provider update.
4. **Refresh an active session.** Track the revision installed and what each open session actually received. Preserve an unsent draft and the other project’s selection when a publisher changes. Replay a notification and reconnect after interruption. Verify the next submitted request on each supported host before claiming live activation. Updating the installed `tj` executable is a separate deployment decision.

### Next after the current closeout · Work items and sessions

A work item can exist before a terminal opens. A terminal can open, search and resume with no work item. When the developer chooses an item, TJentic records the link to the exact native session so they can find the conversation from the item and see the item again after resuming. The terminal tab is where the session is displayed. Its title and window ID can change as the session moves or restarts.

1. **Trace one existing workflow.** Follow a tracker reference through TJ Agents Work Items, Agent Store and the native launch. Inspect how the old store identifies sessions and transfers ownership. Compare it with TJentic's workflow items, accepted handoffs and linked PR waits. Decide which legacy records must survive and describe how to detect duplicate or ambiguous references. [Legacy ownership and state](https://github.com/tj-agents/docs/blob/main/WORKFLOW_AGENT_STORE.md) · [Prior migration and reconciliation](https://github.com/tj-agents/docs/tree/main/plans/plan-work-item-migration)
2. **Prove the optional link.** Use one GitHub issue with an explicit repository scope. Attach it to an existing TJentic session and exercise opening a new session with the item selected. Use the provider, native session ID and recorded worktree to recover the conversation. Repeat the attach request, restart the terminal, and verify the same association. Verify that plain Claude and Codex sessions still open and resume, that another worktree cannot take over the link, and that a missing worktree is reported before launch.
3. **Rehearse migration and closeout.** Use a backup fixture with existing workflow items, handoffs and PR waits. Verify that upgrading preserves their identities and outcomes, then repeat the upgrade to check for duplicates. Inspect the item and its completion evidence after a terminal finishes. Consult tracker policy before writing a tracker transition. Preserve unfinished work on a hold or failed handoff.
4. **Run the larger migration planning session.** Once item links work, use a separate session to inventory the remaining TJ Agents capabilities and their dependencies. For each proposed work item, record the legacy source, intended outcome, acceptance criteria, prerequisite items and migration or retirement decision. Review the resulting backlog before assigning implementation or opening terminals for it.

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
| Work Items | Shared tracker references, provider adapters and project-specific tracker profiles. | Put neutral operations and reference parsing under Work items. Exercise GitHub first. Bring across Azure DevOps when its workflow can be tested. An organisation's tracker policy belongs in its own profile. |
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
| Where did refresh stop? | Stage synthetic versions A and B of one selected plugin alongside an unchanged control. Record selected pin, installed bytes, running activation, next-turn behaviour and preservation of an unsent draft. Repeat with no changes and with a failed reload. |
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
