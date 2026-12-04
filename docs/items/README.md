# Create tracker items

On the `rust-only` branch, which is rebuilding TJ in Rust, this page is rewritten stage by stage. It gives the store, `store.sqlite3`, and the commands as this branch builds them, and describes the rest as the `tj` installed from `main` does it; [how TJentic is built](../architecture/README.md) says what this branch's `tj` has so far.

TJ creates an issue or work item in the tracker your project selects, from a terminal or from a managed `tj claude` or `tj codex` session. The CLI and both hosts use the same request record in the local TJ workflow database.

## Select the project's tracker

Add `.tjentic/tracker.toml` at the root of the project's Git worktree and commit it. `tj item create` never picks a tracker from your Git remote, so a repository hosted on GitHub can use Azure Boards. Only `tj review`, when the base branch selects no tracker, files the findings outside a pull request's change in the pull request's own repository. [Review a pull request](../workflows/README.md#review-a-pull-request)

```toml
[trackers.issues]
provider = "github"
repository = "OWNER/REPO"
create = "allow"
```

```toml
[trackers.boards]
provider = "azure-devops"
organization = "ORGANIZATION"
project = "PROJECT"
work_item_type = "Task"
create = "allow"

[trackers.boards.fields.attribution]
field = "Custom.Attribution"
values = ["TechOps", "Product"]
```

A tracker accepts new items only with `create = "allow"`. Declare under `fields` any field your Azure Boards process requires. Each new item must then supply it, and TJ checks the value against `values` when you list them. If you list several trackers, add `default = "NAME"` or choose one with `--tracker NAME`.

GitHub Issues uses your signed-in `gh`. Azure Boards uses `AZURE_DEVOPS_EXT_PAT` or the signed-in Azure CLI. Before using an Azure DevOps Server collection, approve it once with `tj item allow URL`. [Azure Boards organizations and credentials](azure.md)

## Create an item

Run the command from any directory in the project.

```sh
tj item create --title "Fix the login" --description "Steps to reproduce..."
tj item create --title "Tag the release" --field attribution=TechOps --parent 1234
```

Use `--description-file PATH` (or `-` for standard input) for longer text. A bare parent number refers to the selected tracker’s scope. GitHub also accepts a scoped parent in another repository under the same owner. TJ prints JSON with the item’s scoped `ref`, its `url` when available, and the request UUID.

In a `tj claude` or `tj codex` session, ask the agent to create the item. It uses TJ's `create_item` tool with the same rules. To associate an item with a session, use `tj sessions link`. [Link a session to a tracker item](../sessions/README.md#link-a-session-to-a-tracker-item)

By default the destination and draft identify the request. Repeating it in the same TJ store returns the recorded item. To create two separate items with identical content, supply a different UUID for each with `--request-id` (tool field `request_id`). Reuse each UUID with its original draft and destination for retries. A Git clone carries the tracker selection. A different machine with a separate TJ database has its own request records.

## When creation does not finish

Use the outcome TJ reports to decide whether to retry.

- **Nothing was created**, for example when the tracker denied the write, `gh` is not signed in, or the parent does not exist. Fix the cause and run the same command again. A different parent is a new request.
- **The parent link failed.** The item exists. Run the same command again to retry only the link.
- **Unresolved.** The tracker may have created the item before the reply was lost. Repeating the request can list candidates for inspection. It stays pending until you check the tracker and resolve it, even if there is one match or time has passed.

If you found the item, record its scoped reference or a bare ID in the original tracker scope. These commands are equivalent for a request in `OWNER/REPO`.

```sh
tj item resolve REQUEST_ID --created github:github.com/OWNER/REPO:42
tj item resolve REQUEST_ID --created 42
```

Only after confirming the tracker created nothing, run `tj item resolve REQUEST_ID --absent`. Repeat the original create command to send it again. After `--created`, a repeat returns the recorded item and finishes any outstanding parent link.

A TJ build with a new baseline resets TJ's store the first time it opens it. The old store stays beside it as a copy, `store.sqlite3.<version>.<time>.bak`, and the new one starts empty, item requests included, as [when the store is reset](../sessions/README.md#when-the-store-is-reset) says. To return to an earlier TJ build, restore that copy.
