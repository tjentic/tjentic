# Azure Boards organizations and credentials

The checkout selects the organization, project, the work item type for each kind of work item and the fields in `.tjentic/tracker.toml`. TJ writes the description as Markdown, with the format set on the work item, and keeps parts and the broken mark as tags. Searches for an interrupted creation or a review's earlier work item cover every type the `types` table maps. TJ uses the operator's `AZURE_DEVOPS_EXT_PAT` when supplied. Otherwise it obtains an Azure DevOps access token from the signed-in Azure CLI. Creating items requires work item write permission. [Azure DevOps work item creation](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-items/create?view=azure-devops-rest-7.1)

For Azure DevOps Services, `organization = "Contoso"` selects `https://dev.azure.com/Contoso`. Its legacy name `https://contoso.visualstudio.com` addresses the same organization. Both yield references such as `azure-devops:dev.azure.com/contoso:42`. [Microsoft's organization URL forms](https://learn.microsoft.com/en-us/azure/devops/extend/develop/work-with-urls?view=azure-devops)

For Azure DevOps Server, set the tracker's `url` to its collection URL. The tracker file can be committed or excluded from Git. For example, a collection at `https://boards.example:8443/tfs/Contoso` yields `azure-devops:https://boards.example:8443/tfs/Contoso:42`. This keeps work item 42 on different servers or collections distinct. A trailing slash is optional. The server must store Markdown descriptions, as Azure DevOps Services does. TJ hasn't been checked against a server yet; one that refuses the Markdown format refuses the work item, so nothing half-filled is created, and TJ shows the server's reason.

## Approve a server

A repository's tracker file chooses where TJ sends your Azure credential: `AZURE_DEVOPS_EXT_PAT` when set, otherwise the Azure CLI's Azure DevOps token, which also works for every Azure DevOps Services organization you can access. TJ sends it to a server only after you approve that server once:

```sh
tj item allow https://boards.example:8443/tfs/Contoso
```

TJ adds the collection to the `servers` list in `azure.toml` in your TJ configuration folder (`~/.config/tjentic`, or `%APPDATA%\tjentic` on Windows). The approval covers every project and worktree that names the same collection, and you can approve several servers. TJ rewrites the file when you approve a server, so comments you add are not kept. It refuses to change a file it cannot read, such as one with other keys. Until you approve a server, `tj item create` and the hosts' item tool refuse its tracker before recording or sending anything, and the error names the command to run. A different host, port or collection path needs its own approval. Azure DevOps Services needs none.

Approved servers must use HTTPS, except an HTTP loopback address for a local test server. A collection URL can contain only letters, digits, `-._~:/[]` and one %-escape. The suggested command quotes the URL, so it means the same pasted into bash, zsh, PowerShell or cmd. cmd expands `%NAME%` even inside quotes, and one `%` cannot form a name. TJ refuses a tracker whose URL has other characters and does not offer a command for it. TJ sends credentials only after checking the destination and leaves redirects disabled.
