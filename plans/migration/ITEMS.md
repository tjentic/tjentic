# Tracker item creation

This records how `tj item create` records a tracker create request and its outcome, why it is built this way, and what was verified. It continues the [tracker item creation](PLAN.md#tracker-item-creation) row of the migration plan. It builds on the session store from PR #12 and followed the handoff in PR #11 at `bccaf42`. [Session store decisions](STORE.md)

## The operation

A developer in a terminal and an agent in `tj claude` or `tj codex` reach the same operation:

Since the [priority design](https://github.com/tjentic/tjentic/pull/603)'s first step, `--description` and the tool's `description` are replaced by each work item's fields, and Azure's `work_item_type` by a `types` table: [Create tracker items](../../docs/items/README.md) says how it works now. What follows records the first version.

- **Terminal:** `tj item create --title TITLE [--description TEXT | --description-file PATH|-] [--field NAME=VALUE]... [--parent REF] [--tracker NAME] [--request-id UUID]`. It runs in the current directory's project and needs no session.
- **Managed hosts:** the injected `create_item` tool takes `title`, `description`, `fields`, `parent`, `tracker` and optional `request_id`. It runs in the session's directory and needs no tracker item or session link.

Both call `tj-listener items create`. Successful JSON includes the scoped `ref` and its parts, the `url` when available, the request UUID, and its state. The `outcome` is `created` for the call that created the item or `recorded` for a previously recorded reference. A failure exits non-zero and reports whether the write was refused, is unresolved, or still needs its parent link. Session association is a separate operation, `tj sessions link`.

### Selecting a tracker

The project chooses in `.tjentic/tracker.toml`, at the root of its Git worktree. A tracker is never inferred from the code host or a remote, so a GitHub-hosted repository can select Azure Boards:

```toml
default = "boards"            # needed only when several trackers are listed

[trackers.issues]
provider = "github"
repository = "paper/widget"
create = "allow"

[trackers.boards]
provider = "azure-devops"
organization = "contoso"
project = "Web"
work_item_type = "Task"
area_path = "Web\\Front"      # optional
create = "allow"

[trackers.boards.fields.attribution]   # a field every new item must supply
field = "Custom.Attribution"
values = ["TechOps", "Product"]        # optional list of accepted values
```

TJ checks these conditions before recording or sending a create request.

- a missing file, or one that lists no tracker;
- unknown keys;
- several trackers with no default and no `--tracker`;
- an unknown name;
- a tracker without `create = "allow"`;
- an undeclared field;
- a missing or unaccepted field value;
- a title over the tracker's limit;
- a parent outside the allowed provider or scope, or one the tracker reports does not exist or has moved. The adapter reads the parent first, so a mistyped parent never leaves an item whose link can only fail. If the tracker cannot be asked, nothing is sent and the same request can be repeated;
- no Azure credential: without `AZURE_DEVOPS_EXT_PAT`, the `az` token is obtained here, within 30 seconds, so a slow or signed-out Azure CLI never holds the item lock or delays an attempt.

These checks guard a send. They run for a new request and for one that will be sent again after a refusal. A request already past its send skips them, so repeating a created request returns its recorded item without the network, a credential or the parent.

TJ Agents folded a parent from another provider into the description. TJentic rejects it before creation. GitHub accepts a parent in another repository under the same owner. For an Azure DevOps Server collection, the user approves the exact URL once in their own TJ configuration (`tj item allow URL`), never in the checkout. [Azure Boards organizations and credentials](../../docs/items/azure.md)

### Approved Azure servers

The tracker file names its collection URL whether it is committed or excluded from Git, so a cloned repository could otherwise send the user's Azure credential to any server. [PR #13](https://github.com/tjentic/tjentic/pull/13) required an environment variable naming the one allowed URL. That allowed only one server at a time, Codex dropped it unless allow-listed, and the URL had to be repeated outside the project. TJ now keeps a list of approved collections in `azure.toml` in the user's TJ configuration folder, never in a checkout. `tj item allow URL` adds one. An unapproved server is refused before anything is recorded or sent, and the error names that command. `tj` passes the configuration folder to the listener and to both hosts' item tool as `--config`, so no host has to forward another variable. URLs are compared after the same normalisation as the selection, and only HTTPS or HTTP loopback URLs are accepted. The repository chooses the URL, and the error prints it inside a command, so only URLs made of letters, digits, `-._~:/[]` and one %-escape can be approved, and the command quotes the URL. Other characters could make the suggested command run something else in bash, PowerShell or cmd. Unquoted, bash could match `[...]` against files; cmd expands `%NAME%` even inside quotes, so a second `%` is refused. Approvals wait on a lock and replace the file in one step, so two approvals made at once both stay. The list is read only for a server that needs approval, so a damaged file never blocks Azure DevOps Services.

## Request identity and retries

Neither tracker accepts a client idempotency key on create. TJ uses its local workflow database to coordinate attempts and record confirmed results.

1. **Identity.** By default TJ derives a UUID v5 from the destination and draft, including title, description, fields and parent. Carriage returns ending a line of the description are dropped first, so CRLF text, or text a Windows pipe translated again, has the same identity as the terminal's. The tool also passes the description as bytes. Rebuilding a stored draft leaves it unchanged. A request recorded with CRLF text before this change derives a different identity when repeated. Callers sharing one store reuse that record after a restart. An explicit `--request-id UUID` or tool `request_id` lets two identical drafts represent separate intents. Reusing the same UUID with a different draft or destination is rejected. A Git clone on another machine carries the tracker configuration but has separate request history unless it uses the same store.
2. **Order.** The request is recorded (`requested`) before anything is sent. The attempt time is recorded (`attempted`) before the create call. The returned reference is recorded (`created`) before the parent link. `complete` follows the link. Each step is one SQLite write in `item_requests` (schema 4).
3. **One caller at a time.** Every caller holds an exclusive lock on `workflows.sqlite3.items.lock` from reading the record until it finishes. The operating system releases the lock when a process stops. A second caller with the same request waits, then finds the first caller's result.
4. **Unknown outcome.** A lost reply or an unverified creation receipt leaves the request `attempted`. Repeating the request searches the original destination for candidates. Zero, one or several matches all require inspection. Elapsed time never authorizes another create POST. After checking the tracker, use `tj item resolve REQUEST --created REF` (or a bare ID in the original scope) to record the item. Use `--absent` only after confirming that nothing was created. Only then can repeating the request send another create. A reference already recorded by a different request is refused.
5. **Nothing created.** A denied write (401 or 403, or Azure's 203 sign-in page), a validation rejection (such as HTTP 422), or a request that never left this machine records the refusal. That includes a `gh` that is not signed in: the GitHub CLI exits with status 4 only from its authentication check, before any command runs, even when it stops reading a large body. The next call sends again.
6. **Parent link.** A failed link leaves the item recorded. The next call retries only the link, and links that already exist are left alone.

TJ Agents' adapters posted the issue or work item first, then set its board status and parent. A failure after the first write left an item on the tracker, and a retry created another. TJentic keeps the scoped reference from the first write. Board status is left for the status story.

## Where the code lives

The domain takes time and adapters as arguments. Each tracker owns its API, required fields and scoped reference.

| Part | Responsibility |
| --- | --- |
| `tj/src/domain/item.rs` | Title, field names, destination, draft, request identity and the request's state transitions |
| `tj/src/domain/item/ports.rs` | The `Tracker` port (check, create, find, link parent) and the `Requests` store port, each with its own errors |
| `tj/src/domain/item/service.rs` | `create` and `resolve`: the sequence above |
| `tj/src/sqlite/items.rs`, `sqlite/schema.sql` | The request record, its lock and its table in the listener's baseline |
| `tj/src/github/issues.rs` | GitHub Issues through `gh api` with the agent's GitHub identity. Uses `POST /repos/{o}/{r}/issues`, `GET …/issues?state=all&since=` for candidate inspection, and sub-issues for parents (by the child's internal id). |
| `tj/src/azure.rs` | Azure Boards through the REST API 7.1. Uses JSON Patch create on `…/_apis/wit/workitems/$Type`, a WIQL search with `timePrecision=true` for candidate inspection, and a `System.LinkTypes.Hierarchy-Reverse` relation for parents. Credentials come from `AZURE_DEVOPS_EXT_PAT`, otherwise `az account get-access-token`. Redirects are not followed, so a credential cannot leave the organization. |
| `tj/src/domain/forge.rs` | `Repository`, a GitHub `owner/name`, shared with the waits' issue and pull request references |
| `tj/src/project.rs` | The tracker selection, parsed into typed settings |
| `tj/src/cli/items.rs` | `tj-listener items create|resolve`, JSON output and guidance |
| `src/tjentic/tracker.py`, `watch/tools.py`, `cli.py` | `tj item`, and the `create_item` tool both hosts load |

Codex gives the tool server only allow-listed environment variables, including `AZURE_DEVOPS_EXT_PAT` and `AZURE_CONFIG_DIR`. TJ passes its configuration folder, which holds the approved Azure DevOps servers, as an argument, as it does the state folder. It also allows the tool 300 seconds instead of Codex's default 60, because a create can wait for another caller's create and then for its own tracker requests. Claude passes its environment through.

## Differences from TJ Agents

| TJ Agents | TJentic | Why |
| --- | --- | --- |
| A project named a profile, published by an installed package. The profile matched remotes and held the tracker settings. | The project's own `.tjentic/tracker.toml` names the destination, its write policy and required fields. | One explicit file per project, reviewable in Git, with no remote matching. A publisher-supplied profile can later fill the same table. |
| Creation was denied unless the profile allowed it. | Same: `create = "allow"` is required. | Kept. |
| Create, then set board status, then link the parent, with no record between writes. | Record, attempt, create, record the reference, then link. Board status is not set. | Retry without duplicates. Status belongs to its own story. |
| A parent from another tracker was noted in the description. | Refused before writing. | A link is a tracker relation, not text. |
| `tj item --cwd DIR create`. | `tj item create`, run in the current directory; the listener takes `--directory`. | Matches the other `tj` commands. |

## Verification

See the PR description for the final revision. Every run used isolated state and profiles; the live workflow database was not opened.

- **Rust:** `cargo fmt --all --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings` and `cargo test --locked --all-features`. These cover:
  - the domain transitions;
  - every restart boundary (recorded, attempted, sent, created, linked), each ending with one remote item and one link;
  - two threads, and two `tj-listener` processes against a `gh` stand-in, each sending one create;
  - a lost reply with one matching item, held for explicit resolution without a second create;
  - a denied write, and a signed-out `gh` that sends nothing, including one that stops reading a 1 MiB body;
  - a missing or moved parent refused before anything is recorded, and an unreachable tracker during that check;
  - a missing Azure credential reported before a request is recorded;
  - a created request repeated after its parent is gone, returning the recorded item;
  - Windows line endings, translated once or twice, keeping one request identity through a refusal and retry;
  - zero matches after time has passed, followed by confirmed absence and an authorized retry;
  - several candidates resolved explicitly, and two explicit request UUIDs for identical drafts;
  - another request's item never adopted;
  - a failed parent link retried alone;
  - the selection errors;
  - Azure's REST shapes, status classification, required fields and parent relation against a local server;
  - the schema 3 to 4 upgrade keeping sessions and links with a `.v3.bak` copy, and a failed upgrade leaving schema 3.
- **Python:** the full gate in `AGENTS.md` and the pinned standards checker. These cover argument translation (values starting with `-` stay values, and the description goes through a pipe, never the tool server's stdin), both hosts offering `create_item` without a session, and the installed listener reporting a missing or denied selection before writing.

### Installed wheel and native tools

On Linux, Claude Code 2.1.332 and Codex 0.172.0 each called the injected `create_item` twice against each tracker. A scripted loopback model drove the actual terminals. The GitHub fixture recorded its `gh api` requests and the Azure fixture served its REST API at a loopback URL approved with `tj item allow`. Across eight native tool calls the fixtures counted four create POSTs. In each host/tracker pair, the second call returned `recorded` with the first call’s request UUID and scoped item reference.

The installed store and recovery checks separately verified both hosts could resume an exact session UUID in its recorded worktree with TJ identity and selected standards, including sessions originally opened natively. [Recovery evidence](STORE.md#installed-acceptance)

Live GitHub Issues and Azure Boards writes remain unverified. Those checks require an authorized disposable repository and Azure Boards project.
