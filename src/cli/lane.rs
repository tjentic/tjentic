//! `tj lane` and the `lane` tool: an agent judges a piece of work before it starts, and TJ acts
//! on its answer; and what every other way of starting work shares with them.

mod listing;

use std::{ops::ControlFlow, path::Path};

use anyhow::{Context as _, Result, bail};
use chrono::Utc;
use clap::Args;
use display_full_error::DisplayFullErrorExt as _;
use newtype_uuid::{GenericUuid as _, TypedUuid};
use serde::Deserialize;
use serde_json::json;
use tj::{
    agents::{records::Last, usage::Accounts},
    app, config,
    domain::{
        client::Client,
        item::handoff::{Decision, TabTitle},
        lane::{
            self, Lane, Reason,
            judgement::{Answer, Call, Context, Judgement, Outcome, Place, State, Work},
            ports::Judgements,
            service::{self, Asked, Given},
        },
        session::{
            Handle, Role,
            restart::{self, Restart, ports::Restarts},
        },
        subagent::{self, Subagent, ports::Subagents},
        usage,
    },
    folders::Folders,
    gates::{items::ownership::Change, lanes::code},
    ipc::runtime::Runtime,
    processes::Table,
    project::lanes::Guide,
    session::{open::Session, startup},
    sqlite::Store,
    worktree::Worktree,
};
use uuid::Uuid;

use super::{
    Invocation,
    handoff::{Assignment, Opener, Terms},
};

/// What every way of starting work does with the session that starts it.
#[easy_ext::ext(SessionExt)]
pub(super) impl Session {
    /// Have its agent judge `work`, which `call` would start, and start nothing: what the agent
    /// reads, ending with what `next` says to call with the judgement.
    fn judge(
        &self,
        folders: &Folders,
        store: &mut Store,
        work: Work,
        call: Call,
        next: impl FnOnce(TypedUuid<Judgement>) -> String,
    ) -> Result<String> {
        self.may_start(folders)?;
        self.refuse_while_due(store)?;
        let guide = self.guide(folders)?;
        let asked = service::ask(store, &guide, self.conversation(), work, call, Utc::now())?;
        let next = next(asked.judgement);
        self.told(store, &asked, &next)
    }

    /// Give its agent what to judge the work of `judgement` by, which a notice named or it lost
    /// again: what it reads, ending with what `next` says to do then. An item given to a
    /// conversation its tab had open before, as `/clear` leaves one, becomes this one's.
    fn show(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        next: impl FnOnce(&Work) -> String,
    ) -> Result<String> {
        let folders = &invocation.folders;
        self.may_start(folders)?;
        self.refuse_while_due(store)?;
        let (by, now) = (self.conversation(), Utc::now());
        let asker = Judgements::find(store, judgement)?.map(|found| found.asker());
        let left = match asker {
            Some(asker) if asker != by && self.follows(asker, folders, store)? => Some(asker),
            _ => None,
        };
        let guide = self.guide(folders)?;
        let (judged, asked) = service::show(store, &guide, judgement, by, left, now)?;
        if let Work::Given(item) = judged.work() {
            let owner = self.acts_as(item, folders, store)?;
            if store.item_owner(item)? != Some(owner) {
                bail!("this session doesn't own {item} any more, so there is nothing to judge");
            }
            if owner != by {
                let change =
                    Change::check(store, folders, by, item.clone(), Role::owner(), Some(owner))?;
                store.register_in_host(
                    by,
                    invocation.directory()?,
                    invocation.context.host(),
                    now,
                )?;
                change.record(store, now)?;
            }
        }
        self.told(store, &asked, &next(judged.work()))
    }

    /// Where its launch loaded what it judges by.
    fn guide(&self, folders: &Folders) -> Result<Guide> {
        let state = folders.state()?;
        let launch = self.launch_id();
        Ok(Guide::new(
            launch.map(|launch| startup::folder(state, launch)),
        ))
    }

    /// What its agent reads once it has `asked`, ending with what it does `next`.
    fn told(&self, store: &mut Store, asked: &Asked, next: &str) -> Result<String> {
        let mut told = json!({
            "judgement": asked.judgement.to_string(),
            "skill": asked.skill,
            "next": next,
        });
        if let Some(launch) = self.launch_id()
            && let Some(why) = store.take_failure(launch)?
        {
            told["restart"] = format!("This session didn't restart, as it was to: {why}").into();
        }
        Ok(told.to_string())
    }

    /// Refuse what starts no work this way: a subagent, since only the session that a person sees
    /// does, and a conversation TJ didn't open in its tab.
    fn may_start(&self, folders: &Folders) -> Result<()> {
        if self.is_subagent() {
            bail!(
                "a subagent starts no other work: do your task yourself, and say in your last \
                 message what else should be started"
            );
        }
        Ok(self.refuse_inside(folders)?)
    }

    /// Refuse new work while a restart waits for the turn to end: it belongs after it.
    fn refuse_while_due(&self, store: &mut Store) -> Result<()> {
        let Some(launch) = self.launch_id() else {
            return Ok(());
        };
        if store.due(launch)?.is_some() {
            bail!(
                "this session restarts once your turn ends, so nothing new starts before it: end \
                 your turn, and go on after the restart"
            );
        }
        Ok(())
    }

    /// Take its agent's `answer` to `judgement`, given with `call`. Where that is a tab, `offer` is
    /// what it would be given, unless its item is still to be created.
    fn answer(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        call: Call,
        answer: Answer,
        offer: Option<Assignment>,
    ) -> Result<Taken> {
        let folders = &invocation.folders;
        self.may_start(folders)?;
        // The same answer given again starts nothing new.
        let found = Judgements::find(store, judgement)?;
        if let Some(found) = &found {
            found.work().check(&answer.place)?;
        }
        let new = found
            .as_ref()
            .is_some_and(|found| matches!(found.state(), State::Asked { .. }));
        if new {
            self.refuse_while_due(store)?;
            // Whatever would refuse it does so before the answer is saved, so it can still be
            // another.
            if let Some(offer) = offer {
                offer.refuse(folders, store)?;
            }
        }
        let client = self.conversation().client();
        let ladder = config::File::new(folders.config()?).ladder()?;
        let mut setting = ladder.setting(answer.lane, client).clone();
        let (running, moves) = match answer.place {
            Place::Here => {
                let running = self.running(folders)?;
                let moves = running.as_ref() != Some(&setting);
                (running, moves)
            }
            Place::Subagent { .. } => (None, true),
            // An offer chooses its own, on either client.
            Place::Tab { .. } => (None, false),
        };
        let mut notes = Vec::new();
        if new && moves {
            let asked = usage::Asked {
                client,
                lane: answer.lane,
                own_model: false,
                own_client: true,
            };
            let place = asked.place_now(folders, invocation.directory()?)?;
            notes = place.notes("TJ chose");
            setting = place.setting;
        }
        if moves && running.as_ref() != Some(&setting) {
            let launch = self.tab(store)?.id();
            if answer.place == Place::Here
                && self.is_relayed()
                && !app::is_open_to(folders.state()?, launch)
            {
                bail!(
                    "this chat's app lets TJ set no model, so the work can't go on here on \
                     {setting}: {}",
                    match found.as_ref().map(Judgement::work) {
                        Some(Work::Given(_)) =>
                            "ask the user to pick that model here, then answer again",
                        Some(Work::Code(_)) =>
                            "call `lane` with the code as a task, for a subagent or a tab to write \
                             it, or ask the user to pick that model here, then answer again",
                        _ => "give it to a subagent or a tab, or ask the user to pick that model",
                    }
                );
            }
        }
        let given = Given {
            by: self.conversation(),
            running: running.as_ref(),
            setting: &setting,
            call,
            answer,
        };
        let (judged, outcome) = service::answer(store, judgement, &given, Utc::now())?;
        Ok(Taken {
            judged,
            outcome,
            notes,
            opener: None,
        })
    }

    /// Take its agent's `answer` to `judgement`, as [`SessionExt::answer`] does, to do what it says
    /// with [`Taken::finish`].
    fn take(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        call: Call,
        answer: Answer,
        offer: Option<Assignment>,
    ) -> Result<Taken> {
        // What can't open a tab here is found before the answer is taken.
        let opener = matches!(answer.place, Place::Tab { .. })
            .then(|| Opener::find(invocation, store, Some(self.conversation())))
            .transpose()?;
        let taken = self.answer(invocation, store, judgement, call, answer, offer)?;
        Ok(Taken { opener, ..taken })
    }

    /// What the session of the tab that `place` is would be given: `task`, or with `next` the item
    /// of that name and what to do with it.
    fn offer(
        &self,
        invocation: &Invocation,
        place: &Place,
        task: String,
        next: Option<String>,
    ) -> Result<Option<Assignment>> {
        let Place::Tab { title, context } = place else {
            return Ok(None);
        };
        let own = self.conversation();
        let is_copy = *context == Context::Conversation;
        let folder = self.copied_in().filter(|_| is_copy).map(Path::to_path_buf);
        Ok(Some(Assignment {
            item: task,
            next,
            to: None,
            copy_of: is_copy.then_some(own),
            title: Some(title.clone()),
            client: own.client(),
            sender: Some(own),
            tree: Worktree::discover(invocation.directory()?)?,
            folder,
        }))
    }

    /// Have its agent judge the item called `name`, which `call` would make this session's, or take
    /// the answer `reply` holds: what the agent reads, while there is none. `next` is what to do
    /// with the item, once it exists.
    fn take_on(
        &self,
        invocation: &Invocation,
        store: &mut Store,
        name: &str,
        next: Option<&str>,
        call: Call,
        reply: &Reply,
    ) -> Result<ControlFlow<String, Taken>> {
        let Some(judgement) = reply.judgement() else {
            let work = Work::Item(name.to_owned());
            let asked = self.judge(&invocation.folders, store, work, call, |_| {
                "Nothing was created or linked. Judge the item's work by `skill`, then repeat this \
                 call with the same arguments and this judgement, the place `here` or `tab`, a lane \
                 and a reason, for `tab` a tab title, and `fork` if its session needs what was said \
                 here."
                    .to_owned()
            })?;
            return Ok(ControlFlow::Break(asked));
        };
        let answer = reply.answer()?;
        let offer = match next {
            Some(next) => {
                let (name, next) = (name.to_owned(), Some(next.to_owned()));
                self.offer(invocation, &answer.place, name, next)?
            }
            None => None,
        };
        let taken = self.take(invocation, store, judgement, call, answer, offer)?;
        Ok(ControlFlow::Continue(taken))
    }

    /// Have it go on with the work of `judgement` on `decision`'s model, once its turn ends:
    /// what its agent is told.
    fn move_onto(
        &self,
        folders: &Folders,
        store: &mut Store,
        judgement: TypedUuid<Judgement>,
        decision: &Decision,
    ) -> Result<String> {
        let launch = self.tab(store)?.id();
        let setting = decision.setting.clone();
        let restart = Restart::judged(judgement, launch, self.conversation(), setting);
        let restart = store.ask(&restart, Utc::now())?;
        // A tab's `tj` sees for itself that it is due, while an app opens its chat again, and takes
        // that only from the turn that runs now.
        if self.is_relayed()
            && store.state(restart.id())? == Some(restart::State::Due)
            && let Err(error) = app::go_on(folders.state()?, launch, restart.id())
        {
            let failed = restart::State::Failed(error.display_full().to_string());
            Restarts::end(store, restart.id(), &failed, Utc::now())?;
            // Its agent reads why below, so not again with its next judgement.
            store.take_failure(launch)?;
        }
        Ok(match store.state(restart.id())? {
            Some(restart::State::Failed(why)) => {
                format!("This conversation didn't restart on {decision}: {why}")
            }
            Some(restart::State::Done | restart::State::Replaced) => {
                format!("This conversation restarted on {decision}")
            }
            Some(restart::State::Due) | None => {
                format!("End your turn: this conversation restarts on {decision}")
            }
        })
    }
}

/// An answer that was taken.
pub(super) struct Taken {
    /// The judgement, with it.
    judged: Judgement,
    /// What TJ does.
    outcome: Outcome,
    /// What to tell of the model it chose, one line each.
    notes: Vec<String>,
    /// How its tab opens, where it is one.
    opener: Option<Opener>,
}

impl Taken {
    /// Whether another session does the work, in a tab of its own.
    pub(super) fn opens_a_tab(&self) -> bool {
        matches!(self.outcome, Outcome::Tab { .. })
    }

    /// The work that was judged, in words.
    pub(super) fn work(&self) -> String {
        self.judged.work().to_string()
    }

    /// Do what `session`'s agent answered, once: what it reads. A tab's session gets `task`, or
    /// with `next` the item of that name and what to do with it.
    pub(super) fn finish(
        self,
        session: &Session,
        invocation: &Invocation,
        store: &mut Store,
        task: String,
        next: Option<String>,
    ) -> Result<String> {
        let folders = &invocation.folders;
        let conversation = session.conversation();
        let judgement = self.judged.id();
        let State::Answered { answer, .. } = self.judged.state() else {
            unreachable!("only an answered judgement is taken");
        };
        let (lane, reason) = (answer.lane, answer.reason.clone());
        let decided = |setting| Decision {
            lane,
            setting,
            reason: reason.as_str().to_owned(),
        };
        let mut notes = self.notes;
        let said = match self.outcome {
            Outcome::Tab { context, .. } => {
                let copied = match context {
                    Context::Conversation => format!(
                        " It may do without asking what this one may: {}.",
                        Last::of(conversation, folders)?.permissions
                    ),
                    Context::Task => String::new(),
                };
                let offer = session.offer(invocation, &answer.place, task, next)?;
                let offer = offer.context("the answer isn't a tab")?;
                let terms = Terms {
                    lane,
                    reason,
                    own_model: false,
                };
                let opener = self.opener.context("no way to open the tab was found")?;
                let opened = opener.offer_judged(folders, store, offer, judgement, &terms)?;
                notes.extend_from_slice(opened.notes());
                format!("{opened}{copied}")
            }
            Outcome::Stay(setting) => format!(
                "Go on: this conversation is already on {}",
                decided(setting)
            ),
            Outcome::Move(setting) => {
                session.move_onto(folders, store, judgement, &decided(setting))?
            }
            Outcome::Subagent { setting, context } => {
                let tab = session.tab(store)?.wrapper();
                let folder = invocation.directory()?.to_path_buf();
                let subagent = Subagent::new(&self.judged, tab, folder);
                let mut subagent = Subagents::add(store, &subagent, Utc::now())?;
                let (lane, id) = (lane.subagent(), subagent.id());
                // A tab's `tj` sees for itself that one waits.
                if session.is_relayed() && *subagent.state() == subagent::State::Waiting {
                    let launch = session.tab(store)?.id();
                    if let Err(error) = app::start(folders.state()?, launch, id) {
                        let why = error.display_full().to_string();
                        let failed = subagent::State::Failed(why.clone());
                        Subagents::end(store, id, &failed, Utc::now())?;
                        bail!("{lane} didn't start: {why}");
                    }
                    subagent = Subagents::find(store, id)?.unwrap_or(subagent);
                }
                let copy = match context {
                    Context::Conversation => ", as a copy of this conversation",
                    Context::Task => "",
                };
                if subagent.state().ended() || !subagent.tab().is_running(&Table).unwrap_or(true) {
                    format!(
                        "{lane} did this before, as subagent {id}: call `wait` with it for what \
                         came of it"
                    )
                } else {
                    format!(
                        "Started {lane} on {setting}{copy}: subagent {id}. Go on with your own \
                         work, or call `wait` with it for what it says. `stop` ends it."
                    )
                }
            }
        };
        notes.insert(0, said);
        Ok(notes.join("\n"))
    }
}

/// Where work opens as the accounts are now.
#[easy_ext::ext(AskedExt)]
pub(super) impl usage::Asked {
    /// Where this opens in `folder`.
    fn place_now(&self, folders: &Folders, folder: &Path) -> Result<usage::Place> {
        // Without its own profile, the client the work is asked from couldn't open it.
        match self.client {
            Client::Claude => folders.claude()?,
            Client::Codex => folders.codex()?,
        };
        let ladder = config::File::new(folders.config()?).ladder()?;
        let accounts = Accounts { folders, folder };
        Ok(self.place(&ladder, &accounts)?)
    }
}

/// What whoever asked is told of where work opens.
#[easy_ext::ext(PlaceExt)]
pub(super) impl usage::Place {
    /// Why a client can't be chosen, and `chose` with the model TJ took where that isn't the
    /// lane's own, one line each.
    fn notes(&self, chose: &str) -> Vec<String> {
        let unusable = self.unusable.as_ref();
        let unusable = unusable.map(|unusable| unusable.display_full().to_string());
        let chosen = self.notice().map(|notice| format!("{chose} {notice}"));
        unusable.into_iter().chain(chosen).collect()
    }
}

/// The lane `name` names.
pub(super) fn parse(name: &str) -> Result<lane::Lane> {
    <lane::Lane as strum::VariantArray>::VARIANTS
        .iter()
        .copied()
        .find(|lane| lane.to_string() == name)
        .with_context(|| format!("unknown lane {name:?}: expected one of L1 to L6"))
}

/// An agent's answer to a judgement, as each way of starting work that lets it choose the place
/// takes it. Without the judgement it isn't one, whatever else is given.
#[derive(Args, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Reply {
    /// The judgement this answers, which the first call printed.
    #[arg(long, value_name = "ID")]
    judgement: Option<Uuid>,
    /// Who does the work: `here`, this conversation, `agents:l1` to `agents:l6`, a subagent on
    /// that lane, or `tab`, a new tab. A subagent does no whole item.
    #[arg(long)]
    place: Option<String>,
    /// The capability the work needs, from L1, the most capable, to L6. A subagent's name says it.
    #[arg(long)]
    lane: Option<String>,
    /// Why the work has that place and lane.
    #[arg(long)]
    reason: Option<String>,
    /// What the work is, to name its tab.
    #[arg(long, value_name = "TITLE")]
    tab_title: Option<String>,
    /// Start the subagent or the tab as a copy of this conversation, which knows what was said.
    #[arg(long)]
    fork: bool,
}

impl Reply {
    /// The place that is a tab.
    const TAB: &str = "tab";

    /// What a tool calls each of its fields.
    pub(super) const FIELDS: [&str; 6] =
        ["judgement", "place", "lane", "reason", "tab_title", "fork"];

    /// The judgement it answers.
    pub(super) fn judgement(&self) -> Option<TypedUuid<Judgement>> {
        self.judgement.map(TypedUuid::from_untyped_uuid)
    }

    /// Whether it opens a tab, which waits for an update of TJ as a handoff does.
    pub(super) fn opens_a_tab(&self) -> bool {
        self.place.as_deref() == Some(Self::TAB)
    }

    /// Whether it holds nothing beside the judgement, so its agent wants what to judge by.
    fn is_bare(&self) -> bool {
        self.place.is_none() && self.lane.is_none() && self.reason.is_none()
    }

    /// The answer.
    fn answer(&self) -> Result<Answer> {
        let (Some(place), Some(reason)) = (self.place.as_deref(), self.reason.as_deref()) else {
            bail!("an answer needs a place and a reason");
        };
        let lane = self.lane.as_deref().map(parse).transpose()?;
        let context = if self.fork {
            Context::Conversation
        } else {
            Context::Task
        };
        if let Some(own) = Lane::of_subagent(place) {
            if lane.is_some_and(|lane| lane != own) {
                bail!("`{place}` is on {own}: leave the lane out");
            }
            return Ok(Answer {
                place: Place::Subagent { context },
                lane: own,
                reason: Reason::new(reason)?,
            });
        }
        let who = match place {
            "here" if self.fork => bail!("`here` is this conversation itself, so it takes no fork"),
            "here" => Place::Here,
            Self::TAB => Place::Tab {
                title: TabTitle::new(
                    self.tab_title
                        .as_deref()
                        .context("`tab` needs a tab title")?,
                )?,
                context,
            },
            other => bail!(
                "unknown place {other:?}: expected here, {} to {}, or tab",
                Lane::L1.subagent(),
                Lane::L6.subagent()
            ),
        };
        Ok(Answer {
            place: who,
            lane: lane.with_context(|| format!("`{place}` needs a lane"))?,
            reason: Reason::new(reason)?,
        })
    }
}

/// `tj lane`'s arguments, which the `lane` tool takes too.
#[derive(Args)]
pub(crate) struct Arguments {
    /// The work to judge, in a few words: starts nothing, and prints what to judge it by.
    #[arg(value_name = "WORK", conflicts_with = "judgement")]
    work: Option<String>,
    #[command(flatten)]
    pub(super) reply: Reply,
    /// How far back the list goes that `tj lane` prints without WORK or a judgement.
    #[arg(long, default_value_t = Self::DAYS, conflicts_with_all = ["work", "judgement"])]
    days: u16,
}

impl Arguments {
    /// How many days the list goes back unless it is told.
    const DAYS: u16 = 7;

    /// The arguments of the `lane` tool.
    pub(super) fn new(work: Option<String>, reply: Reply) -> Self {
        Self {
            work,
            reply,
            days: Self::DAYS,
        }
    }

    /// `tj lane`, for the session that runs it, or on its own for anyone.
    pub(crate) fn run(self, invocation: &Invocation) -> Result<()> {
        if self.work.is_none() && self.reply.judgement().is_none() {
            if !self.reply.is_bare() {
                bail!("an answer needs the judgement it answers");
            }
            println!(
                "{}",
                listing::list(&invocation.folders, listing::ago(self.days))?
            );
            return Ok(());
        }
        let Some(named) = invocation.caller.conversation() else {
            bail!("tj lane runs inside a session, whose agent judges the work it would start");
        };
        println!("{}", self.call(invocation, named)?);
        Ok(())
    }

    /// Ask for a judgement, show what to judge one by, or act on its answer, for the session its
    /// client names `named`: what its agent reads.
    pub(super) fn call(self, invocation: &Invocation, named: Handle) -> Result<String> {
        let folders = &invocation.folders;
        let mut store = Runtime::of(folders.state()?).store()?;
        let session = Session::calling(named, folders, &mut store)?;
        let Some(judgement) = self.reply.judgement() else {
            let work = self.work.unwrap_or_default();
            if work.trim().is_empty() {
                bail!("say what the work is, in a few words");
            }
            return session.judge(folders, &mut store, Work::Task(work), Call::lane(), |_| {
                Self::next(&Work::Task(String::new()))
            });
        };
        if self.reply.is_bare() {
            return session.show(invocation, &mut store, judgement, Self::next);
        }
        let answer = self.reply.answer()?;
        let work = Judgements::find(&mut store, judgement)?
            .map_or_default(|judged| judged.work().to_string());
        let offer = session.offer(invocation, &answer.place, work, None)?;
        let call = Call::lane();
        let taken = session.take(invocation, &mut store, judgement, call, answer, offer)?;
        let work = taken.work();
        taken.finish(&session, invocation, &mut store, work, None)
    }

    /// What an agent that has the text to judge `work` by does next.
    fn next(work: &Work) -> String {
        match work {
            Work::Given(item) => format!(
                "Judge the lane {item} needs by `skill`, then call `lane` again with this \
                 judgement, the place `here`, since this session owns the item, that lane and a \
                 reason. Then do its work."
            ),
            Work::Code(_) => code::ANSWER.to_owned(),
            Work::Task(_) | Work::Item(_) => {
                "Nothing has started. Judge the work by `skill`, then call `lane` again with this \
                 judgement, a place, a lane unless the place is a subagent, a reason, for `tab` a \
                 tab_title, and `fork` if it needs what was said here."
                    .to_owned()
            }
        }
    }
}
