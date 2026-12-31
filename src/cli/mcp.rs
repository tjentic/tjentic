//! Serves TJ tools over standard input and output in the calling session's project and host
//! context.

use std::{
    collections::BTreeMap,
    io::{self, Write as _},
    sync::{Arc, atomic::AtomicBool},
};

use anyhow::{Context, Result, bail};
use clap::Args;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool,
    },
    service::RequestContext,
    transport::stdio,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tj::{
    agents::{self, trust::Trust},
    domain::{
        client::Client,
        item::{FieldName, Kind, Request},
        note::{self, Note, Replacement},
        part::Parts,
        priority::Priority,
        session::{Caller, Handle},
    },
    github::replacements::Replacements,
    ipc::runtime::{Runtime, tokio},
    notes,
    processes::signals::refuse_other_agents,
    project::parts::Settings,
    sqlite::Store,
    update::{Next, gate, installed::Installed},
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Address, Invocation, Service, client, credential,
    items::{Creation, DesignArg, Differs, Given, Spelling},
};

/// `tj mcp`'s arguments.
#[derive(Args)]
pub(crate) struct Mcp {
    #[arg(long)]
    app: bool,
    /// The client that starts the server, when its environment doesn't say. Codex passes its
    /// servers only the variables it is told to, and none of its session's markers.
    #[arg(long, value_parser = Client::parse)]
    host: Option<Client>,
    /// Answer the one `tools/call` on standard input, for the server of a session that may have
    /// been open since before an update.
    #[arg(long)]
    call: bool,
}

impl Mcp {
    /// Serve TJ's tools until the client closes standard input, or answer one call.
    pub(crate) fn run(self, service: Service, invocation: &Invocation) -> Result<()> {
        if self.call {
            // Whatever fails is the answer, since the server reads nothing else.
            let answer = self
                .tools(service, invocation)
                .and_then(|tools| {
                    let call = serde_json::from_reader(io::stdin().lock())
                        .context("cannot read which tool to run")?;
                    tools.run(call)
                })
                .unwrap_or_else(failed);
            let mut output = io::stdout().lock();
            serde_json::to_writer(&mut output, &answer)?;
            output.flush()?;
            return Ok(());
        }
        let server = Server(Arc::new(self.tools(service, invocation)?));
        tokio()?.block_on(async {
            server
                .serve(stdio())
                .await
                .context("cannot start the MCP session")?
                .waiting()
                .await
                .context("the MCP session failed")?;
            Ok(())
        })
    }

    /// The tools of the session that starts this process.
    fn tools(self, service: Service, invocation: &Invocation) -> Result<Tools> {
        // A server that can't tell its client fails here, where the client shows it, rather
        // than on the first call.
        let client = client(&invocation.caller, self.host)?;
        refuse_other_agents(Store::refusing(invocation.folders.state()?))?;
        Ok(Tools {
            app: self.app,
            client,
            service,
            invocation: Invocation {
                context: invocation.context.clone(),
                caller: invocation.caller.clone(),
                folders: invocation.folders.clone(),
                directory: Ok(invocation.directory()?.to_path_buf()),
            },
        })
    }
}

/// The MCP server for one client session.
struct Server(Arc<Tools>);

/// TJ's tools for one session: who they act for, and how.
struct Tools {
    app: bool,
    /// The client that started the server.
    client: Client,
    service: Service,
    invocation: Invocation,
}

/// `watch_pull_request`'s description, which the model reads to decide when to call it.
const WATCH: &str = "When the user authorizes finishing an item on merge and its sole remaining \
                     condition is one GitHub PR, register the wait before ending your turn. TJ \
                     discovers the linked PR from the GitHub issue, verifies the checked-out \
                     revision, and records local closeout automatically even after terminal \
                     exit.";

/// `create_item`'s description.
const CREATE: &str = "Create one tracker item when the user asks for a new issue or work item. \
                      It goes to the GitHub repository or Azure Boards project that this project \
                      selects in .tjentic/tracker.toml, with every field: its type, priority, the \
                      parts it affects and needs, its problem and when it is done, and the session \
                      that owns its work, which TJ tells. Repeating the same request returns its \
                      recorded result. If a write was interrupted, the tool reports how to check \
                      its outcome before retrying.";

/// `write_note`'s description.
const NOTE: &str = "Save or update a memory note for later sessions in this repository, in place \
                    of writing to the memory folder. A note is temporary: it stands in for a \
                    change to a skill, an instruction file or code, and names the open GitHub \
                    issue or pull request, in any repository, that will make it. TJ keeps the \
                    index and moves the note out once that ships.";

/// One of TJ's tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name {
    /// Wait for the pull request that closes an item.
    Watch,
    /// Create a tracker item.
    Create,
    /// Save a memory note.
    Note,
    /// Offer a task on the chosen lane.
    Handoff,
}

impl Name {
    /// This tool's arguments, refusing any its schema doesn't name.
    fn decode<T: DeserializeOwned>(self, arguments: Option<JsonObject>) -> Result<T> {
        serde_json::from_value(Value::Object(arguments.unwrap_or_default()))
            .with_context(|| format!("invalid arguments for {}", self.as_str()))
    }

    const ALL: [Self; 4] = [Self::Watch, Self::Create, Self::Note, Self::Handoff];

    /// The tool's name, which clients show as `mcp__<server>__<name>`.
    fn as_str(self) -> &'static str {
        match self {
            Self::Watch => "watch_pull_request",
            Self::Create => "create_item",
            Self::Note => "write_note",
            Self::Handoff => "handoff",
        }
    }

    /// Update TJ first where this tool needs the newest build: a handoff always does, since it
    /// starts a session, and one that asks the repository's gates does where this build doesn't
    /// know them all.
    fn require_current(self, invocation: &Invocation) -> Result<Next> {
        let folders = &invocation.folders;
        let next = match self {
            Self::Handoff => gate::require_for_tool(folders, self.as_str()),
            Self::Create | Self::Watch => {
                gate::require_known_for_tool(folders, invocation.directory()?, self.as_str())
            }
            Self::Note => Ok(Next::Start),
        };
        next.map_err(anyhow::Error::msg)
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.as_str() == name)
    }

    /// The tool as `tools/list` describes it, naming the repository's `parts` where it takes
    /// them.
    fn tool(self, parts: &Parts) -> Tool {
        // Without parts to list, a part is free text, so `needs` isn't confined to `none`.
        let names: Vec<String> = parts.names();
        let (affected, needed) = if names.is_empty() {
            let text = serde_json::json!({"type": "string"});
            (text.clone(), text)
        } else {
            let mut needed = names.clone();
            needed.push(tj::domain::part::Needs::NONE.to_owned());
            (
                serde_json::json!({"type": "string", "enum": names}),
                serde_json::json!({"type": "string", "enum": needed}),
            )
        };
        let (description, schema) = match self {
            Self::Watch => (
                WATCH,
                rmcp::object!({
                    "type": "object",
                    "properties": {
                        "issue": {"type": "string", "description": "Canonical GitHub issue URL"},
                        "item": {"type": "string", "description": "Existing TJ item name, if any"},
                    },
                    "required": ["issue"],
                    "additionalProperties": false,
                }),
            ),
            Self::Create => (
                CREATE,
                rmcp::object!({
                    "type": "object",
                    "properties": {
                        "title": {"type": "string", "minLength": 1},
                        "type": {
                            "type": "string",
                            "enum": Kind::ALL.map(Kind::as_str),
                            "description": "What kind of work it is",
                        },
                        "priority": {
                            "type": "string",
                            "enum": Priority::ALL.map(Priority::as_str),
                            "description": "P1: do it now, it stops other work or harms users. \
                                            P2: do it next. P3: when nothing above it waits.",
                        },
                        "affects": {
                            "type": "array",
                            "items": affected,
                            "minItems": 1,
                            "description": "The parts of this repository it breaks or changes",
                        },
                        "broken": {
                            "type": "boolean",
                            "description": "Whether the parts it affects are broken now",
                        },
                        "needs": {
                            "type": "array",
                            "items": needed,
                            "minItems": 1,
                            "description": "The parts its work depends on, or [\"none\"]",
                        },
                        "problem": {"type": "string", "minLength": 1, "description": "What is wrong"},
                        "done_when": {
                            "type": "array",
                            "items": {"type": "string", "minLength": 1},
                            "minItems": 1,
                            "description": "Each result that finishes it, one line each",
                        },
                        "design": {
                            "type": "string",
                            "description": "The path of its accepted design on the main branch, \
                                            such as designs/NAME/design.md",
                        },
                        "details": {"type": "string", "description": "Anything else"},
                        "request_id": {
                            "type": "string",
                            "format": "uuid",
                            "description": "A UUID for a separate item with identical content. \
                                            Reuse it on every retry of that item.",
                        },
                        "tracker": {
                            "type": "string",
                            "description": "The project's name for the destination, when it \
                                            selects several",
                        },
                        "fields": {
                            "type": "object",
                            "additionalProperties": {"type": "string"},
                            "description": "Values for fields the destination requires",
                        },
                        "parent": {
                            "type": "string",
                            "description": "The item to create this one under: an id, #id, URL \
                                            or provider:scope:id",
                        },
                        "owner": {
                            "type": "string",
                            "description": "Always give it: the session that does this item's \
                                            work. `self` for yours, or another session as \
                                            claude:UUID or codex:UUID, which TJ then tells. \
                                            `none` only when no running session has this work. \
                                            If you don't know the sessions, leave it out: TJ \
                                            creates nothing and lists those running here.",
                        },
                        "differs": {
                            "type": "object",
                            "additionalProperties": {"type": "string", "minLength": 1},
                            "description": "Only after TJ refuses the item as a likely \
                                            duplicate and it is other work: each item TJ named, \
                                            such as #42, with how this one differs from it",
                        },
                    },
                    "required": [
                        "title", "type", "priority", "affects", "needs", "problem", "done_when"
                    ],
                    "additionalProperties": false,
                }),
            ),
            Self::Handoff => (
                "Hand a separate task or work item to a new conversation on the chosen lane. For a tracked item, supply its name as task and its next action as next.",
                rmcp::object!({
                    "type":"object","properties":{
                        "task":{"type":"string","minLength":1},
                        "title":{"type":"string","minLength":1},
                        "lane":{"type":"string","enum":["L1","L2","L3","L4","L5","L6"]},
                        "reason":{"type":"string","minLength":1},
                        "next":{"type":"string","minLength":1}
                    },"required":["task","title","lane","reason"],"additionalProperties":false
                }),
            ),
            Self::Note => (
                NOTE,
                rmcp::object!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "pattern": "^[A-Za-z0-9_-]{1,64}$",
                            "description": "The note's file name, without .md. An existing \
                                            note's name replaces that note.",
                        },
                        "type": {"type": "string", "enum": note::Kind::ALL.map(note::Kind::as_str)},
                        "description": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": Note::DESCRIPTION_LIMIT,
                            "description": "One line for the index, which says when the note \
                                            matters",
                        },
                        "text": {"type": "string", "minLength": 1, "description": "The note"},
                        "replaced_by": {
                            "type": "string",
                            "description": "The URL of the open GitHub issue or pull request \
                                            that makes the note needless once it ships",
                        },
                    },
                    "required": ["name", "type", "description", "text", "replaced_by"],
                    "additionalProperties": false,
                }),
            ),
        };
        Tool::new(self.as_str(), description, Arc::new(schema))
    }
}

/// `watch_pull_request`'s arguments. The session it waits for is never one of them: it is the
/// calling session, as its client names it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchArguments {
    issue: String,
    item: Option<String>,
}

/// `create_item`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    title: String,
    #[serde(rename = "type")]
    kind: String,
    priority: String,
    affects: Vec<String>,
    broken: Option<bool>,
    needs: Vec<String>,
    problem: String,
    done_when: Vec<String>,
    design: Option<String>,
    details: Option<String>,
    request_id: Option<String>,
    tracker: Option<String>,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    parent: Option<String>,
    owner: Option<String>,
    #[serde(default)]
    differs: BTreeMap<String, String>,
}

/// `write_note`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteArguments {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    description: String,
    text: String,
    replaced_by: String,
}

impl NoteArguments {
    fn into_note(self) -> Result<Note> {
        Ok(Note::new(
            note::Name::parse(&self.name)?,
            note::Kind::parse(&self.kind)?,
            &self.description,
            &self.text,
            Replacement::parse(&self.replaced_by)?,
        )?)
    }
}

/// What Codex says of its session in a request's `_meta`.
#[derive(Deserialize)]
struct CodexMeta {
    #[serde(rename = "threadId")]
    thread: Option<Uuid>,
}

impl CreateArguments {
    /// The item these describe, filed by the session `filer`.
    fn into_creation(self, filer: Option<Handle>) -> Result<Creation> {
        Ok(Creation {
            tracker: self.tracker,
            request_id: self
                .request_id
                .as_deref()
                .map(Request::parse_id)
                .transpose()?,
            given: Given {
                title: Some(self.title),
                kind: Some(Kind::parse(&self.kind)?),
                priority: Some(Priority::parse(&self.priority)?),
                affects: self.affects,
                broken: self.broken,
                needs: self.needs,
                problem: Some(self.problem),
                done_when: self.done_when,
                design: self
                    .design
                    .as_deref()
                    .map(str::parse::<DesignArg>)
                    .transpose()?,
                details: self.details,
            },
            spelling: Spelling::Tool,
            declared: self
                .fields
                .into_iter()
                .map(|(name, value)| Ok((FieldName::parse(&name)?, value)))
                .collect::<Result<_>>()?,
            parent: self.parent,
            owner: self.owner,
            filer,
            differs: self
                .differs
                .into_iter()
                .map(|(item, why)| Differs { item, why })
                .collect(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    task: String,
    title: String,
    lane: String,
    reason: String,
    next: Option<String>,
}

impl Tools {
    /// The parts the main branch of the session's repository lists, which `create_item` names.
    /// None where they can't be read: the call then says why.
    fn parts(&self) -> Parts {
        // App clients cache this schema across chats and folder changes.
        // Validate against the calling chat's project when it invokes the tool.
        if self.app {
            return Parts::default();
        }
        self.invocation
            .directory()
            .ok()
            .and_then(|directory| Worktree::discover(directory).ok())
            .and_then(|worktree| Settings::read(&worktree).ok())
            .map_or_default(|settings| settings.parts().clone())
    }

    /// The calling conversation, where the client names it.
    fn conversation(&self, meta: &JsonObject) -> Result<Option<Handle>> {
        Ok(match self.client {
            Client::Codex => CodexMeta::deserialize(meta)
                .context("Codex's thread ID isn't a UUID")?
                .thread
                .map(|thread| Handle::new(Client::Codex, thread)),
            Client::Claude => self.invocation.caller.conversation(),
        })
    }

    /// What the installed `tj` answers to `call`.
    fn forward(&self, call: &CallToolRequestParams) -> Result<CallToolResult> {
        let installed = Installed {
            folder: self.invocation.directory()?,
            client: self.client,
            app: self.app,
        };
        Ok(installed.answer(call)?)
    }

    /// Run the tool `call` names for the calling session, whose conversation Codex names in the
    /// request's `_meta` and Claude in the server's environment, and say what happened. Where the
    /// tool updates TJ first, the new build answers.
    fn run(&self, call: CallToolRequestParams) -> Result<CallToolResult> {
        let tool = Name::parse(&call.name)
            .with_context(|| format!("TJ has no tool named {} any more", call.name))?;
        let meta = call.meta.clone().unwrap_or_default().0;
        let handle = self.conversation(&meta)?;
        if tool == Name::Handoff {
            handle.context("missing conversation ID for handoff")?;
        }
        let invocation = self.invocation(handle)?;
        if let Next::Restart(_) = tool.require_current(&invocation)? {
            return self.forward(&call);
        }
        let text = self.call(tool, call.arguments, &meta, handle, &invocation)?;
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
    }

    /// The command the calling conversation `handle` runs.
    fn invocation(&self, handle: Option<Handle>) -> Result<Invocation> {
        let mut invocation = Invocation {
            context: self.invocation.context.clone(),
            caller: handle.map_or_else(|| self.invocation.caller.clone(), Caller::from_handle),
            folders: self.invocation.folders.clone(),
            directory: Ok(self.invocation.directory()?.to_owned()),
        };
        if self.app {
            let session = Runtime::of(invocation.folders.state()?)
                .store()?
                .session(handle.context("missing conversation ID")?)?
                .context("reopen the conversation through TJ")?;
            if !matches!(session.state(), tj::domain::session::State::Active) {
                bail!("reopen the conversation through TJ");
            }
            invocation.directory = Ok(session.cwd().to_owned());
            invocation.context = tj::session::context::Context::recorded(session.host().cloned());
        }
        Ok(invocation)
    }

    fn call(
        &self,
        tool: Name,
        arguments: Option<JsonObject>,
        meta: &JsonObject,
        handle: Option<Handle>,
        invocation: &Invocation,
    ) -> Result<String> {
        match tool {
            Name::Handoff => {
                let Assignment {
                    task,
                    title,
                    lane,
                    reason,
                    next,
                } = tool.decode(arguments)?;
                super::handoff::Handoff::tool(invocation, task, title, lane, reason, next)
            }
            Name::Watch => {
                let WatchArguments { issue, item } = tool.decode(arguments)?;
                let thread = match self.client {
                    Client::Codex => Some(
                        CodexMeta::deserialize(meta)
                            .context("Codex's thread ID isn't a UUID")?
                            .thread
                            .context("Codex did not supply the calling thread ID")?,
                    ),
                    // Without it, the command's error would name a `--thread` the tool hasn't.
                    Client::Claude if invocation.caller.conversation().is_none() => bail!(
                        "Claude gave this server no conversation ID ({}), so TJ can't tell which conversation waits",
                        Caller::CLAUDE_SESSION
                    ),
                    Client::Claude => None,
                };
                let owner = Address {
                    host: Some(self.client),
                    thread,
                }
                .owner(invocation)?;
                let item = item.as_deref().unwrap_or(&issue);
                let mut store = Runtime::of(invocation.folders.state()?).store()?;
                self.service
                    .register(&mut store, &owner, item, &issue, invocation, false)
            }
            Name::Create => {
                let arguments: CreateArguments = tool.decode(arguments)?;
                arguments
                    .into_creation(handle)?
                    .create(invocation, credential(), chrono::Utc::now)
            }
            Name::Note => {
                let arguments: NoteArguments = tool.decode(arguments)?;
                let note = arguments.into_note()?;
                let directory = invocation.directory()?;
                let folders = &invocation.folders;
                let trust = Trust::new(folders.state()?, folders.home(), agents::files());
                if let Some(refusal) = trust.refusal(directory)? {
                    bail!(
                        "you haven't trusted {}, so TJ copies and saves no memory note here.\n{}",
                        refusal.untrusted,
                        refusal.remedy
                    );
                }
                let worktree = Worktree::discover_if_in_git(directory)?;
                let notes =
                    notes::session::folder(worktree.as_ref(), directory, &invocation.folders)?;
                // Nothing stops this read early but its own time limit.
                let written = note::service::write(
                    &notes,
                    &Replacements::new(&AtomicBool::new(false)),
                    &note,
                    chrono::Utc::now(),
                )?;
                let saved = format!(
                    "Saved {} until {} ships.",
                    written.file.display(),
                    note.replacement()
                );
                Ok(match written.unchecked {
                    None => saved,
                    Some(reason) => format!(
                        "{saved} TJ couldn't check that it is open, and asks again when the next \
                         session starts: {reason}"
                    ),
                })
            }
        }
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("tj", env!("CARGO_PKG_VERSION")))
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send {
        let parts = self.0.parts();
        std::future::ready(Ok(ListToolsResult::with_all_items(
            Name::ALL
                .into_iter()
                .map(|tool| tool.tool(&parts))
                .collect(),
        )))
    }

    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if Name::parse(&request.name).is_none() {
            return Err(ErrorData::invalid_params(
                format!("TJ has no tool named {}", request.name),
                None,
            ));
        }
        let tools = Arc::clone(&self.0);
        request.meta = Some(context.meta);
        // The tools wait on the store, Git and the trackers, so they run off the server's
        // thread, which keeps reading requests meanwhile.
        let answer =
            tokio::task::spawn_blocking(move || tools.forward(&request).unwrap_or_else(failed))
                .await
                .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(answer.into())
    }
}

/// The answer of a tool that failed with `error`: the model reads why, as `tj` would print it.
#[expect(
    clippy::needless_pass_by_value,
    reason = "`unwrap_or_else` passes the error"
)]
fn failed(error: anyhow::Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))])
}
