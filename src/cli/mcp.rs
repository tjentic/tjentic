//! The hidden `mcp` command: TJ's tools, served over MCP on standard input and output to the
//! client that starts it. Each tool runs the use case of the command it stands for, `tj register`,
//! `tj item create`, `tj lane` or `tj handoff`, or saves a memory note, in the calling session's
//! project and host context.

use std::{
    collections::BTreeMap,
    io::{self, Write as _},
    pin::pin,
    process::ChildStdin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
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
    agents::{self, mcp::Host, trust::Trust},
    domain::{
        client::Client,
        item::{FieldName, Kind, Request, handoff::TabTitle},
        lane::Lane,
        note::{self, Note, Replacement},
        part::Parts,
        priority::Priority,
        session::{self, Caller, Handle},
    },
    github::replacements::Replacements,
    ipc::runtime::{Runtime, tokio},
    notes,
    processes::signals::refuse_other_agents,
    project::parts::Settings,
    sqlite::Store,
    update::{
        Next, gate,
        installed::{Answering, Installed},
    },
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Address, Invocation, Service, client, credential,
    handoff::Handoff,
    items::{Creation, DesignArg, Differs, Given, Spelling},
    lane::{self, Reply},
    subagent,
};

/// `tj mcp`'s arguments.
#[derive(Args)]
pub(crate) struct Mcp {
    /// Serve an app's chats, which one server may share.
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
                    let (call, gone) = asked()?;
                    tools.run(&call, &gone)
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
            host: if self.app { Host::App } else { Host::Terminal },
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
    /// What shows the sessions it serves.
    host: Host,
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

/// What follows it where the session is asked who does the work of an item of its own.
const CREATE_ASKS: &str = " For an item of this session's own, the first call creates nothing: it \
                           returns what to judge the work by, and the same call with that \
                           judgement and your answer creates it, on the model and effort TJ sets \
                           from the lane.";

/// `handoff`'s description.
const HANDOFF: &str = "Hand a separate task or work item to a new conversation on the chosen \
                       lane. For a tracked item, supply its name as task and its next action as \
                       next.";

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
    /// Offer a task on the chosen lane.
    Handoff,
}

impl Name {
    /// The answer to a judgement among this tool's `arguments`, and the others.
    fn reply(self, arguments: JsonObject) -> Result<(Reply, JsonObject)> {
        let (reply, others) = arguments
            .into_iter()
            .partition(|(name, _)| Reply::FIELDS.contains(&name.as_str()));
        Ok((self.decode(Some(reply))?, others))
    }

    /// This tool's arguments, refusing any its schema doesn't name.
    fn decode<T: DeserializeOwned>(self, arguments: Option<JsonObject>) -> Result<T> {
        serde_json::from_value(Value::Object(arguments.unwrap_or_default()))
            .with_context(|| format!("invalid arguments for {}", self.as_str()))
    }

    /// The tools offered to the sessions that `host` shows.
    fn all(host: Host) -> &'static [Self] {
        match host {
            Host::Terminal => &[
                Self::Lane,
                Self::Wait,
                Self::Stop,
                Self::Watch,
                Self::Create,
                Self::Note,
            ],
            // A chat can't restart on another model or run a subagent yet, so it only hands work
            // on, at a lane its agent names.
            Host::App => &[Self::Watch, Self::Create, Self::Note, Self::Handoff],
        }
    }

    /// The tool's name, which clients show as `mcp__<server>__<name>`.
    fn as_str(self) -> &'static str {
        match self {
            Self::Lane => "lane",
            Self::Wait => "wait",
            Self::Stop => "stop",
            Self::Watch => "watch_pull_request",
            Self::Create => "create_item",
            Self::Note => "write_note",
            Self::Handoff => "handoff",
        }
    }

    /// Update TJ first where this tool needs the newest build: one that `starts` a session always
    /// does, and one that asks the repository's gates does where this build doesn't know them all.
    fn require_current(self, starts: bool, invocation: &Invocation) -> Result<Next> {
        let folders = &invocation.folders;
        let next = match self {
            _ if starts => gate::require_for_tool(folders, self.as_str()),
            Self::Lane | Self::Create | Self::Watch => {
                gate::require_known_for_tool(folders, invocation.directory()?, self.as_str())
            }
            Self::Wait | Self::Stop | Self::Note | Self::Handoff => Ok(Next::Start),
        };
        next.map_err(anyhow::Error::msg)
    }

    fn parse(name: &str, host: Host) -> Option<Self> {
        let mut offered = Self::all(host).iter().copied();
        offered.find(|tool| tool.as_str() == name)
    }

    /// The tool as `tools/list` describes it to a client in `host`, naming the repository's
    /// `parts` where it takes them.
    fn tool(self, parts: &Parts, host: Host) -> Tool {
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
                    LANE.to_owned(),
                    rmcp::object!({
                        "type": "object",
                        "properties": properties,
                        "additionalProperties": false,
                    }),
                )
            }
            Self::Wait => (
                WAIT.to_owned(),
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
                STOP.to_owned(),
                rmcp::object!({
                    "type": "object",
                    "properties": {"agent": agent},
                    "required": ["agent"],
                    "additionalProperties": false,
                }),
            ),
            Self::Watch => (
                WATCH.to_owned(),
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
                let (asks, mut properties) = match host {
                    Host::Terminal => (
                        CREATE_ASKS,
                        reply_properties(
                            [],
                            "Second call, for an item of this session's own: who does the work, \
                             `here`, this conversation, which restarts on the lane's model once \
                             your turn ends, or `tab`, a new session in a tab of its own, which \
                             then owns the item",
                        ),
                    ),
                    Host::App => ("", JsonObject::new()),
                };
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
                    "differs": {
                        "type": "object",
                        "additionalProperties": {"type": "string", "minLength": 1},
                        "description": "Only after TJ refuses the item as a likely duplicate \
                                        and it is other work: each item TJ named, such as #42, \
                                        with how this one differs from it",
                    },
                }));
                (
                    format!("{CREATE}{asks}"),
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
            Self::Handoff => (
                HANDOFF.to_owned(),
                rmcp::object!({
                    "type": "object",
                    "properties": {
                        "task": {"type": "string", "minLength": 1},
                        "title": {"type": "string", "minLength": 1},
                        "lane": {
                            "type": "string",
                            "enum": <Lane as strum::VariantNames>::VARIANTS,
                        },
                        "reason": {"type": "string", "minLength": 1},
                        "next": {"type": "string", "minLength": 1},
                    },
                    "required": ["task", "title", "lane", "reason"],
                    "additionalProperties": false,
                }),
            ),
            Self::Note => (
                NOTE.to_owned(),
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

/// `handoff`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoffArguments {
    task: String,
    title: String,
    lane: String,
    reason: String,
    next: Option<String>,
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
            differs: self
                .differs
                .into_iter()
                .map(|(item, why)| Differs { item, why })
                .collect(),
            reply,
        })
    }
}

impl Tools {
    /// The parts the main branch of the session's repository lists, which `create_item` names.
    /// None where they can't be read: the call then says why.
    fn parts(&self) -> Parts {
        // An app keeps this schema across chats and folder changes, so the call itself checks
        // against the calling chat's project.
        if self.host == Host::App {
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

    /// Have the installed `tj` answer `call`. What comes with it is to stay open while its caller
    /// listens for the answer.
    fn ask(&self, call: &CallToolRequestParams) -> Result<(Answering, ChildStdin)> {
        let installed = Installed {
            folder: self.invocation.directory()?,
            client: self.client,
            host: self.host,
        };
        Ok(installed.ask(call)?)
    }

    /// Run the tool `call` names for the calling session, whose conversation Codex names in the
    /// request's `_meta` and Claude in the server's environment, and say what happened. Its caller
    /// stops listening once `gone` is set. Where the tool updates TJ first, the new build answers.
    fn run(&self, call: &CallToolRequestParams, gone: &AtomicBool) -> Result<CallToolResult> {
        let tool = Name::parse(&call.name, self.host)
            .with_context(|| format!("TJ has no tool named {} any more", call.name))?;
        let meta = call.meta.clone().unwrap_or_default().0;
        let caller = self.conversation(&meta)?;
        let invocation = self.invocation(caller)?;
        let arguments = call.arguments.clone().unwrap_or_default();
        let (reply, others) = match (tool, self.host) {
            (Name::Lane, _) | (Name::Create, Host::Terminal) => tool.reply(arguments)?,
            _ => (Reply::default(), arguments),
        };
        let starts = tool == Name::Handoff || reply.opens_a_tab();
        if let Next::Restart(_) = tool.require_current(starts, &invocation)? {
            let (answering, _open) = self.ask(call)?;
            return Ok(answering.answer()?);
        }
        let text = self.call(tool, reply, Some(others), &meta, &invocation, gone)?;
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]))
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

    /// The invocation of the calling conversation `caller`: in an app, whose chats may share this
    /// server, from the chat's own folder and with its own host.
    fn invocation(&self, caller: Option<Handle>) -> Result<Invocation> {
        let own = &self.invocation;
        let mut invocation = Invocation {
            context: own.context.clone(),
            caller: caller.map_or_else(|| own.caller.clone(), Caller::from_handle),
            folders: own.folders.clone(),
            directory: Ok(own.directory()?.to_owned()),
        };
        if self.host == Host::App {
            let session = Runtime::of(invocation.folders.state()?)
                .store()?
                .session(caller.context("missing conversation ID")?)?
                .filter(|session| matches!(session.state(), session::State::Active))
                .context("reopen the conversation through TJ")?;
            invocation.directory = Ok(session.cwd().to_owned());
            invocation.context = tj::session::context::Context::recorded(session.host().cloned());
        }
        Ok(invocation)
    }

    /// What `tool` says to `arguments` and to `reply`, the answer to a judgement.
    fn call(
        &self,
        tool: Name,
        reply: Reply,
        arguments: Option<JsonObject>,
        meta: &JsonObject,
        invocation: &Invocation,
        gone: &AtomicBool,
    ) -> Result<String> {
        match tool {
            Name::Handoff => {
                let HandoffArguments {
                    task,
                    title,
                    lane,
                    reason,
                    next,
                } = tool.decode(arguments)?;
                Handoff::tool(invocation, task, title, lane, reason, next)
            }
            Name::Lane => {
                let LaneArguments { work } = tool.decode(arguments)?;
                lane::Arguments::new(work, reply).call(invocation, self.worker(meta)?)
            }
            Name::Wait => {
                let arguments: subagent::Wait = tool.decode(arguments)?;
                arguments.call(invocation, self.worker(meta)?, || {
                    gone.load(Ordering::Acquire)
                })
            }
            Name::Stop => {
                let arguments: subagent::Stop = tool.decode(arguments)?;
                arguments.call(invocation, self.worker(meta)?)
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
                let named = Handle::new(owner.client(), owner.thread());
                self.service
                    .register(&mut store, &owner, item, &issue, invocation, Some(named))
            }
            Name::Create => {
                let arguments: CreateArguments = tool.decode(arguments)?;
                arguments
                    .into_creation(self.conversation(meta)?, reply)?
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
                let notes = notes::session::folder(worktree.as_ref(), directory, folders)?;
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
            Name::all(self.0.host)
                .iter()
                .map(|tool| tool.tool(&parts, self.0.host))
                .collect(),
        )))
    }

    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if Name::parse(&request.name, self.0.host).is_none() {
            return Err(ErrorData::invalid_params(
                format!("TJ has no tool named {}", request.name),
                None,
            ));
        }
        let tools = Arc::clone(&self.0);
        request.meta = Some(context.meta);
        // The tools wait on the store, Git and the trackers, so they run off the server's
        // thread, which keeps reading requests meanwhile.
        let asked = blocking(move || tools.ask(&request)).await?;
        let (answering, open) = match asked {
            Ok(asked) => asked,
            Err(error) => return Ok(failed(error).into()),
        };
        let mut answer = pin!(blocking(move || answering.answer()));
        let answer = tokio::select! {
            answer = &mut answer => answer,
            () = context.ct.cancelled() => {
                drop(open);
                answer.await
            }
        }?;
        Ok(answer.unwrap_or_else(|error| failed(error.into())).into())
    }
}

/// The call on standard input, and whether its caller has stopped listening for the answer, which
/// the end of the input says.
fn asked() -> Result<(CallToolRequestParams, Arc<AtomicBool>)> {
    let call = serde_json::Deserializer::from_reader(io::stdin().lock())
        .into_iter()
        .next()
        .context("no tool was named")?
        .context("cannot read which tool to run")?;
    let gone = Arc::new(AtomicBool::new(false));
    thread::spawn({
        let gone = Arc::clone(&gone);
        move || {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            gone.store(true, Ordering::Release);
        }
    });
    Ok((call, gone))
}

/// What `work` returns, off the server's thread, which keeps reading requests meanwhile.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ErrorData> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))
}

/// The answer of a tool that failed with `error`: the model reads why, as `tj` would print it.
#[expect(
    clippy::needless_pass_by_value,
    reason = "`unwrap_or_else` passes the error"
)]
fn failed(error: anyhow::Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))])
}
