//! The hidden `mcp` command: TJ's tools, served over MCP on standard input and output to the
//! client session that starts it. Each tool runs the use case of the command it stands for, `tj
//! register`, `tj item create` or `tj lane`, or saves a memory note, for the calling session, from the
//! folder the client started it in.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
    agents::codex::driver::Driver,
    domain::{
        client::Client,
        item::{FieldName, Kind, Request, handoff::TabTitle},
        lane::Lane,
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
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Address, Invocation, Service, client, credential,
    items::{Creation, DesignArg, Given, Spelling},
    lane::{self, Reply},
    subagent,
};

/// `tj mcp`'s arguments.
#[derive(Args)]
pub(crate) struct Mcp {
    /// The client that starts the server, when its environment doesn't say. Codex passes its
    /// servers only the variables it is told to, and none of its session's markers.
    #[arg(long, value_parser = Client::parse)]
    host: Option<Client>,
}

impl Mcp {
    /// Serve TJ's tools until the client closes standard input.
    pub(crate) fn run(self, service: Service, invocation: &Invocation) -> Result<()> {
        // A server that can't tell its client fails here, where the client shows it, rather
        // than on the first call.
        let client = client(&invocation.caller, self.host)?;
        refuse_other_agents(Store::refusing(invocation.folders.state()?))?;
        let server = Server(Arc::new(Tools {
            client,
            service,
            closed: AtomicBool::new(false),
            invocation: Invocation {
                context: invocation.context.clone(),
                caller: invocation.caller.clone(),
                folders: invocation.folders.clone(),
                directory: Ok(invocation.directory()?.to_path_buf()),
            },
        }));
        let tools = Arc::clone(&server.0);
        tokio()?.block_on(async {
            let served = server
                .serve(stdio())
                .await
                .context("cannot start the MCP session")?
                .waiting()
                .await;
            // A call that still waits would otherwise keep this process.
            tools.closed.store(true, Ordering::Release);
            served.context("the MCP session failed")?;
            Ok(())
        })
    }
}

/// The MCP server for one client session.
struct Server(Arc<Tools>);

/// TJ's tools for one session: who they act for, and how.
struct Tools {
    /// The client that started the server.
    client: Client,
    service: Service,
    invocation: Invocation,
    /// Whether the client has closed the session.
    closed: AtomicBool,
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
                      that owns its work, which TJ tells. For an item of this session's own, the \
                      first call creates nothing: it returns what to judge the work by, and the \
                      same call with that judgement and your answer creates it, on the model and \
                      effort TJ sets from the lane. Repeating the same request returns its \
                      recorded result. If a write was interrupted, the tool reports how to check \
                      its outcome before retrying.";

/// `write_note`'s description.
const NOTE: &str = "Save or update a memory note for later sessions in this repository, in place \
                    of writing to the memory folder. A note is temporary: it stands in for a \
                    change to a skill, an instruction file or code, and names the open GitHub \
                    issue or pull request, in any repository, that will make it. TJ keeps the \
                    index and moves the note out once that ships.";

/// `lane`'s description.
const LANE: &str = "Call this before starting separate work, to judge who does it and the lane it \
                    needs. The first call, with only `work`, starts nothing and returns what to \
                    judge it by. The second, with that judgement and your answer, does it, on \
                    the model and effort TJ sets from the lane: `here` keeps the work in this \
                    conversation, which restarts on them once your turn ends, `agents:l1` to \
                    `agents:l6` start a subagent, whose answer `wait` returns, and `tab` opens a \
                    new tab whose session does it.";

/// `wait`'s description.
const WAIT: &str = "Wait for a subagent that `lane` started, and return what it said, with each \
                    call it was refused because it needed the user's yes. Call it when you can't \
                    go on without the answer; several subagents work at the same time.";

/// `stop`'s description.
const STOP: &str = "Stop a subagent that `lane` started, when its work isn't needed any more.";

/// One of TJ's tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name {
    /// Judge a piece of work before it starts.
    Lane,
    /// Wait for a subagent.
    Wait,
    /// Stop a subagent.
    Stop,
    /// Wait for the pull request that closes an item.
    Watch,
    /// Create a tracker item.
    Create,
    /// Save a memory note.
    Note,
}

impl Name {
    /// The answer to a judgement among this tool's `arguments`, and the others.
    fn reply(self, arguments: Option<JsonObject>) -> Result<(Reply, JsonObject)> {
        let (reply, others) = arguments
            .unwrap_or_default()
            .into_iter()
            .partition(|(name, _)| Reply::FIELDS.contains(&name.as_str()));
        Ok((self.decode(Some(reply))?, others))
    }

    /// This tool's arguments, refusing any its schema doesn't name.
    fn decode<T: DeserializeOwned>(self, arguments: Option<JsonObject>) -> Result<T> {
        serde_json::from_value(Value::Object(arguments.unwrap_or_default()))
            .with_context(|| format!("invalid arguments for {}", self.as_str()))
    }

    const ALL: [Self; 6] = [
        Self::Lane,
        Self::Wait,
        Self::Stop,
        Self::Watch,
        Self::Create,
        Self::Note,
    ];

    /// The tool's name, which clients show as `mcp__<server>__<name>`.
    fn as_str(self) -> &'static str {
        match self {
            Self::Lane => "lane",
            Self::Wait => "wait",
            Self::Stop => "stop",
            Self::Watch => "watch_pull_request",
            Self::Create => "create_item",
            Self::Note => "write_note",
        }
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
        let agent = serde_json::json!({
            "type": "string",
            "format": "uuid",
            "description": "The subagent, as `lane` named it",
        });
        let (description, schema) = match self {
            Self::Lane => {
                let subagents = <Lane as strum::VariantArray>::VARIANTS;
                let places = subagents.iter().map(|lane| lane.subagent());
                let mut properties = reply_properties(
                    places,
                    "Who does the work: `here`, this conversation, which restarts on the lane's \
                     model once your turn ends; `agents:l1` to `agents:l6`, a subagent on that \
                     lane; or `tab`, a new session in a tab of its own",
                );
                properties.extend(rmcp::object!({
                    "work": {
                        "type": "string",
                        "minLength": 1,
                        "description": "First call only: the task, as the agent that does it \
                                        would be told",
                    },
                }));
                (
                    LANE,
                    rmcp::object!({
                        "type": "object",
                        "properties": properties,
                        "additionalProperties": false,
                    }),
                )
            }
            Self::Wait => (
                WAIT,
                rmcp::object!({
                    "type": "object",
                    "properties": {
                        "agent": agent,
                        "seconds": {
                            "type": "integer",
                            "minimum": 0,
                            "maximum": subagent::Wait::LONGEST,
                            "description": format!(
                                "How long to wait, {} when left out. If it still works then, \
                                 call again.",
                                subagent::Wait::SECONDS
                            ),
                        },
                    },
                    "required": ["agent"],
                    "additionalProperties": false,
                }),
            ),
            Self::Stop => (
                STOP,
                rmcp::object!({
                    "type": "object",
                    "properties": {"agent": agent},
                    "required": ["agent"],
                    "additionalProperties": false,
                }),
            ),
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
            Self::Create => {
                let mut properties = reply_properties(
                    [],
                    "Second call, for an item of this session's own: who does the work, `here`, \
                     this conversation, which restarts on the lane's model once your turn ends, or \
                     `tab`, a new session in a tab of its own, which then owns the item",
                );
                properties.extend(rmcp::object!({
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
                }));
                (
                    CREATE,
                    rmcp::object!({
                        "type": "object",
                        "properties": properties,
                        "required": [
                            "title", "type", "priority", "affects", "needs", "problem", "done_when"
                        ],
                        "additionalProperties": false,
                    }),
                )
            }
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

/// What a tool's schema says of the fields of an answer to a judgement: the place is `here`,
/// `tab` or one of `subagents`, which `place` describes.
fn reply_properties(subagents: impl IntoIterator<Item = String>, place: &str) -> JsonObject {
    let mut places = vec!["here".to_owned()];
    places.extend(subagents);
    places.push("tab".to_owned());
    rmcp::object!({
        "judgement": {
            "type": "string",
            "format": "uuid",
            "description": "Second call: the judgement the first one returned, or a notice named",
        },
        "place": {"type": "string", "enum": places, "description": place},
        "lane": {
            "type": "string",
            "enum": <Lane as strum::VariantNames>::VARIANTS,
            "description": format!(
                "The capability the work needs: {}. Leave it out for a subagent, whose name says it",
                Lane::purposes()
            ),
        },
        "reason": {
            "type": "string",
            "minLength": 1,
            "description": "Why the work has that place and lane",
        },
        "tab_title": {
            "type": "string",
            "description": format!(
                "For `tab`: what the work is, in at most {} words and {} characters",
                TabTitle::WORDS,
                TabTitle::CHARACTERS
            ),
        },
        "fork": {
            "type": "boolean",
            "description": "For a subagent or `tab`: start it as a copy of this conversation, \
                            when the work needs what was said here. Without it, it knows only the \
                            work",
        },
    })
}

/// `lane`'s arguments, beside the answer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaneArguments {
    work: Option<String>,
}

/// `watch_pull_request`'s arguments. The session it waits for is never one of them: it is the
/// calling session, as its client names it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchArguments {
    issue: String,
    item: Option<String>,
}

/// `create_item`'s arguments, beside the answer.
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
    /// The item these describe, filed by the session `filer`, with its answer `reply`.
    fn into_creation(self, filer: Option<Handle>, reply: Reply) -> Result<Creation> {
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
            reply,
        })
    }
}

impl Tools {
    /// The parts the main branch of the session's repository lists, which `create_item` names.
    /// None where they can't be read: the call then says why.
    fn parts(&self) -> Parts {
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

    /// The calling conversation, which the client must name for work to be somebody's.
    fn worker(&self, meta: &JsonObject) -> Result<Handle> {
        self.conversation(meta)?.with_context(|| {
            format!(
                "{} didn't say which conversation calls, so TJ can't tell whose work this is",
                self.client.product()
            )
        })
    }

    /// Run `tool` with `arguments` for the calling session, whose conversation Codex names in
    /// the request's `_meta` and Claude in the server's environment, and say what happened. The
    /// client stops listening for it once `gone` is set.
    fn call(
        &self,
        tool: Name,
        arguments: Option<JsonObject>,
        meta: &JsonObject,
        gone: &AtomicBool,
    ) -> Result<String> {
        match tool {
            Name::Lane => {
                let (reply, others) = tool.reply(arguments)?;
                let LaneArguments { work } = tool.decode(Some(others))?;
                lane::Arguments::new(work, reply).call(&self.invocation, self.worker(meta)?)
            }
            Name::Wait => {
                let arguments: subagent::Wait = tool.decode(arguments)?;
                let gone = || gone.load(Ordering::Acquire) || self.closed.load(Ordering::Acquire);
                arguments.call(&self.invocation, self.worker(meta)?, gone)
            }
            Name::Stop => {
                let arguments: subagent::Stop = tool.decode(arguments)?;
                arguments.call(&self.invocation, self.worker(meta)?)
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
                    Client::Claude if self.invocation.caller.conversation().is_none() => bail!(
                        "Claude gave this server no conversation ID ({}), so TJ can't tell which conversation waits",
                        Caller::CLAUDE_SESSION
                    ),
                    Client::Claude => None,
                };
                let owner = Address {
                    host: Some(self.client),
                    thread,
                }
                .owner(&self.invocation)?;
                let item = item.as_deref().unwrap_or(&issue);
                let mut store = Runtime::of(self.invocation.folders.state()?).store()?;
                let named = Handle::new(owner.client(), owner.thread());
                self.service.register(
                    &mut store,
                    &owner,
                    item,
                    &issue,
                    &self.invocation,
                    Some(named),
                )
            }
            Name::Create => {
                let (reply, others) = tool.reply(arguments)?;
                let arguments: CreateArguments = tool.decode(Some(others))?;
                let filer = self.conversation(meta)?;
                arguments.into_creation(filer, reply)?.create(
                    &self.invocation,
                    credential(),
                    chrono::Utc::now,
                )
            }
            Name::Note => {
                let arguments: NoteArguments = tool.decode(arguments)?;
                let note = arguments.into_note()?;
                let directory = self.invocation.directory()?;
                // Claude starts no session in a folder you don't trust, so only Codex's is asked.
                if self.client == Client::Codex {
                    let mut store = Runtime::of(self.invocation.folders.state()?).store()?;
                    let home = self.invocation.folders.codex()?;
                    if !Driver::trusts(home, &mut store, directory)? {
                        bail!(
                            "Codex doesn't trust this folder, so TJ copies and saves no memory \
                             note here: start `tj codex` here again and answer yes to trust it"
                        );
                    }
                }
                let worktree = Worktree::discover_if_in_git(directory)?;
                let notes =
                    notes::session::folder(worktree.as_ref(), directory, &self.invocation.folders)?;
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

    fn get_tool(&self, name: &str) -> Option<Tool> {
        Name::parse(name).map(|tool| tool.tool(&self.0.parts()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let tool = Name::parse(&request.name).ok_or_else(|| {
            ErrorData::invalid_params(format!("TJ has no tool named {}", request.name), None)
        })?;
        let tools = Arc::clone(&self.0);
        let meta = context.meta.0;
        // The tools wait on the store, Git and the trackers, so they run off the server's
        // thread, which keeps reading requests meanwhile.
        let gone = Arc::new(AtomicBool::new(false));
        let mut call = tokio::task::spawn_blocking({
            let gone = Arc::clone(&gone);
            move || tools.call(tool, request.arguments, &meta, &gone)
        });
        let outcome = tokio::select! {
            outcome = &mut call => outcome,
            () = context.ct.cancelled() => {
                gone.store(true, Ordering::Release);
                call.await
            }
        }
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        // A failure is the tool's answer, so the model reads why, as `tj` would print it.
        Ok(match outcome {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        }
        .into())
    }
}
