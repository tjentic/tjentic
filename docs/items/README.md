# Create tracker items

TJ creates an issue or work item in the tracker your project selects, from a terminal or from a managed `tj claude` or `tj codex` session. Repeating a request returns the item it created. A retry, a restart or a second caller never creates another.

An identical request (same title, description, fields and parent) returns the earlier item even after it has been closed. To file a separate item, change its text.

## Select the project's tracker

Add `.tjentic/tracker.toml` at the root of the project's Git worktree and commit it. TJ never picks a tracker from your Git remote, so a repository hosted on GitHub can use Azure Boards.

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

GitHub Issues uses your signed-in `gh`. Azure Boards uses `AZURE_DEVOPS_EXT_PAT` when it is set, and otherwise `az login`. TJ calls Azure DevOps at `https://dev.azure.com/ORGANIZATION`. A repository's file cannot point your credential anywhere else.

## Create an item

From any directory in the project:

```sh
tj item create --title "Fix the login" --description "Steps to reproduce..."
tj item create --title "Tag the release" --field attribution=TechOps --parent 1234
```

Use `--description-file PATH` (or `-` for standard input) for longer text. TJ prints JSON with the item's `ref` (for example `github:github.com/OWNER/REPO:42`) and `url`.

In a `tj claude` or `tj codex` session, ask the agent to create the item. It uses TJ's `create_item` tool with the same rules. Codex asks you to allow the tool the first time in each session. Creating an item does not link it to the session. Link them with `tj sessions link` when they belong together. [Link a session to a tracker item](../sessions/README.md#link-a-session-to-a-tracker-item)

## When creation does not finish

Every failure says whether anything was created:

- **Nothing was created**, for example when the tracker denied the write or the parent does not exist. Fix the cause and run the same command again. If you change the parent or the text, it becomes a new request.
- **The parent link failed.** The item exists. Run the same command again to retry only the link.
- **Unresolved.** The tracker may have created the item while its reply was lost. Run the same command again: TJ looks for the item before sending anything. If the attempt is too recent to tell, TJ says when to retry. If TJ finds items it cannot be sure about, for example one that was edited, it lists them and sends nothing. Check the tracker, then record which item the request created, or that it created none:

```sh
tj item resolve REQUEST_ID --created github:github.com/OWNER/REPO:42
tj item resolve REQUEST_ID --absent
```

The first run of this version upgrades TJ's workflow database. It keeps a copy of the previous one beside it, for example `workflows.sqlite3.v3.bak`. To return to an earlier TJ build, restore that copy.
