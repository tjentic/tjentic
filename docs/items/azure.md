# Azure Boards organizations and credentials

The checkout selects the organization, project, work item type and fields in `.tjentic/tracker.toml`. TJ uses the operator's `AZURE_DEVOPS_EXT_PAT` when supplied. Otherwise it obtains an Azure DevOps access token from the signed-in Azure CLI. Creating items requires work item write permission. [Azure DevOps work item creation](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-items/create?view=azure-devops-rest-7.1)

For Azure DevOps Services, `organization = "Contoso"` selects `https://dev.azure.com/Contoso`. Its legacy name `https://contoso.visualstudio.com` addresses the same organization. Both yield references such as `azure-devops:dev.azure.com/contoso:42`. [Microsoft's organization URL forms](https://learn.microsoft.com/en-us/azure/devops/extend/develop/work-with-urls?view=azure-devops)

For Azure DevOps Server, set the tracker's `url` to its collection URL. Set `TJ_AZURE_DEVOPS_ORGANIZATION_URL` independently in your environment to the same URL before running TJ. For example, a collection at `https://boards.example:8443/tfs/Contoso` yields `azure-devops:https://boards.example:8443/tfs/Contoso:42`. This keeps work item 42 on different servers or collections distinct. A trailing slash is optional. A different port or collection path requires its own authorization.

Custom endpoints require HTTPS. A developer running a local test server can authorize an exact HTTP loopback URL the same way. TJ sends credentials only after checking the destination and leaves redirects disabled.
