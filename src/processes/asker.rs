//! Who asked this `tj` to end, and whether it does. An agent may end only what belongs to its own
//! session, and the user anything. Linux says which process sent a signal; the variables of that
//! process, or of one it runs under, say which session's agent it works for.

use chrono::{DateTime, Utc};
use newtype_uuid::{GenericUuid, TypedUuid};
use uuid::Uuid;

use crate::domain::{
    message::{Body, Message},
    session::Handle,
};

/// The namespace of the IDs of the messages that tell an agent it was refused.
const REFUSALS: Uuid = Uuid::from_u128(0x6b0f_2f0a_91d4_4c1b_8a5e_643c_10de_71aa);

/// The agent of a session, as the processes it started show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Agent {
    /// Its conversation, when a process names it.
    pub session: Option<Handle>,
    /// The process ID of the `tj` that runs its client, when it runs under one.
    pub tj: Option<u32>,
}

/// What a `tj` that keeps running is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kept {
    /// The background runtime, which every session uses.
    Runtime,
    /// The `tj` that runs a session's client, or a command of its agent.
    Session {
        /// The session's agent.
        agent: Agent,
        /// The agent whose command started the `tj` that runs the client, when one did.
        starter: Option<Agent>,
    },
    /// A command outside any session.
    Command,
}

/// An agent's request to end a `tj` of another session, which was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Refusal {
    /// The agent that asked.
    pub asker: Agent,
    /// What it asked to end.
    pub kept: Kept,
}

impl Refusal {
    /// What tells the session `asker` that it was refused at `now`, where `kept` names what keeps
    /// running. Repeats within a minute have one ID, since `pkill` reaches several processes of a
    /// session at once.
    pub(crate) fn message(asker: Handle, kept: &str, now: DateTime<Utc>) -> Message {
        let minute = now.timestamp().div_euclid(60);
        let id = Uuid::new_v5(&REFUSALS, format!("{asker}\0{kept}\0{minute}").as_bytes());
        let text = format!(
            "TJ kept {kept} running. A command of this session asked it to end, and only its own \
             agent or the user may. If it has to end, ask the user."
        );
        Message::new(
            TypedUuid::from_untyped_uuid(id),
            asker,
            Body::new(text).expect("the text is never blank"),
        )
    }
}

/// Reading who asked from Linux's `/proc`, and the answer.
#[cfg(target_os = "linux")]
pub(super) mod linux {
    use std::{
        ffi::OsStr,
        io::ErrorKind,
        ops::Range,
        thread,
        time::{Duration, Instant},
    };

    use nix::sys::signal::Signal;
    use sysinfo::Pid;

    use super::{Agent, Kept, Refusal};
    use crate::{
        domain::session::{Caller, Handle},
        processes::{OsStrExt as _, proc_file},
    };

    /// The name of this program, as Linux gives it.
    const TJ: &str = "tj";

    /// How often the programs above a process are read again when one ends meanwhile, which gives
    /// the ones below it another parent.
    const READS: usize = 5;

    /// How long a program has to show all its variables, or to have ended.
    const SETTLES_WITHIN: Duration = Duration::from_millis(500);

    /// Whose command a program is, by its variables.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Marks {
        /// They name no agent. An exited program's have gone, and another user's can't be read.
        None,
        /// An agent's, and its conversation when they name one.
        Agent(Option<Handle>),
    }

    /// What Linux says of one process.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Program {
        pid: u32,
        /// Its program's name.
        name: String,
        /// Its parent's ID, 0 for the first process.
        parent: u32,
        /// The ID of the session its terminal or `setsid` gave it, which it shares with what it
        /// starts.
        session: u32,
        /// Whether it has exited, or is about to and has lost its variables.
        exited: bool,
        /// Whose command it is.
        marks: Marks,
    }

    impl Marks {
        /// Those of the variables `environment`, each ended by a zero byte.
        fn read(environment: &[u8]) -> Self {
            use std::os::unix::ffi::OsStrExt as _;

            let value = |name: &str| {
                environment
                    .split(|byte| *byte == 0)
                    .filter_map(|variable| OsStr::from_bytes(variable).assignment())
                    .find(|(set, _)| set == name)
                    .map(|(_, value)| value.to_string_lossy().into_owned())
            };
            match Caller::new(value) {
                Ok(caller) if caller.client().is_none() => Self::None,
                Ok(caller) => Self::Agent(caller.conversation()),
                // Markers that contradict each other are still an agent's.
                Err(_) => Self::Agent(None),
            }
        }
    }

    /// What `/proc/<pid>/stat` says of a process.
    struct Stat {
        name: String,
        parent: u32,
        session: u32,
        /// Whether it has exited, and waits only for its parent to collect it.
        exited: bool,
        /// Where its variables are in its memory, which another program has elsewhere.
        variables: Range<usize>,
    }

    impl Stat {
        /// That of the process `id`, or `None` when Linux knows none.
        fn read(id: Pid) -> Option<Self> {
            let stat = proc_file(id, "stat").ok()??;
            let stat = String::from_utf8_lossy(&stat);
            // The name is in brackets, and may hold any character itself.
            let (start, rest) = stat.rsplit_once(')')?;
            let (_, name) = start.split_once('(')?;
            // `proc_pid_stat(5)` numbers the fields: the state is 3, the parent 4, the session 6,
            // and the variables start at 50 and end at 51.
            let mut fields = rest.split_ascii_whitespace();
            let exited = matches!(fields.next()?, "Z" | "X" | "x");
            let parent = fields.next()?.parse().ok()?;
            let session = fields.nth(1)?.parse().ok()?;
            let variables = fields.nth(43)?.parse().ok()?..fields.next()?.parse().ok()?;
            Some(Self {
                name: name.to_owned(),
                parent,
                session,
                exited,
                variables,
            })
        }
    }

    /// Whether the process `id` runs as another user than this one, or `None` when it has gone, or
    /// has lost its memory as it ends.
    fn is_another_user_s(id: Pid) -> Option<bool> {
        let own = nix::unistd::Uid::effective().to_string();
        let status = proc_file(id, "status").ok()??;
        let status = String::from_utf8_lossy(&status);
        let field = |name| status.lines().find_map(|line| line.strip_prefix(name));
        field("VmSize:")?;
        let ids = field("Uid:")?;
        // The real user's ID comes first, then the effective one's.
        Some(ids.split_ascii_whitespace().nth(1)? != own)
    }

    impl Program {
        /// The process `pid`, or `None` when Linux knows none.
        ///
        /// While a program ends, and for a moment as it starts another in its place, as a shell
        /// does with its last command, Linux shows none of its variables, only some, or refuses to
        /// show them. So it is read again until all of them were there or it has ended. One that
        /// still shows none counts as exited.
        fn read(pid: u32) -> Option<Self> {
            let deadline = Instant::now() + SETTLES_WITHIN;
            let (mut program, mut settled) = Self::glimpse(pid)?;
            while !settled && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(1));
                let Some(next) = Self::glimpse(pid) else {
                    // It ended and was collected meanwhile, and what started it is still known.
                    program.exited = true;
                    break;
                };
                (program, settled) = next;
            }
            Some(program)
        }

        /// The process `pid` as Linux shows it now, and whether that is more than a moment's.
        fn glimpse(pid: u32) -> Option<(Self, bool)> {
            let id = Pid::from_u32(pid);
            let before = Stat::read(id)?;
            let mut program = Self {
                pid,
                name: before.name.clone(),
                parent: before.parent,
                session: before.session,
                exited: before.exited,
                marks: Marks::None,
            };
            if before.exited {
                return Some((program, true));
            }
            let settled = match std::fs::read(format!("/proc/{id}/environ")) {
                Ok(environment) => {
                    program.exited = environment.is_empty();
                    program.marks = Marks::read(&environment);
                    // The same program before and after, and all of its variables. While bash
                    // starts, it splits each into its name and value in its own memory in turn.
                    let unsplit = environment
                        .split(|byte| *byte == 0)
                        .all(|variable| variable.is_empty() || variable.contains(&b'='));
                    !program.exited
                        && unsplit
                        && before.variables.len() == environment.len()
                        // One that has ended since had shown them all.
                        && Stat::read(id).is_none_or(|after| {
                            after.exited || after.variables == before.variables
                        })
                }
                // Another user's stay hidden, which says nothing of whether it runs, and so do
                // those of the user's `systemd`. One that ends as it is read hides them too, and
                // can be gone before its user is known, which doesn't make it another user's.
                Err(error) if error.kind() == ErrorKind::PermissionDenied => {
                    if program.is_the_system_s() {
                        return Some((program, true));
                    }
                    let is_another_s = is_another_user_s(id);
                    program.exited = is_another_s.is_none();
                    is_another_s != Some(false)
                }
                Err(_) => {
                    program.exited = true;
                    false
                }
            };
            Some((program, settled))
        }

        fn is_tj(&self) -> bool {
            self.name == TJ
        }

        /// Whether it is the first process or the user's `systemd`, whose variables Linux always
        /// hides.
        fn is_the_system_s(&self) -> bool {
            self.pid == 1 || self.name == "systemd"
        }

        /// Whether it is a `tj` that runs as long as a session does.
        fn serves_a_session(&self) -> bool {
            let command = || {
                let line = proc_file(Pid::from_u32(self.pid), "cmdline").ok()??;
                let command = line.split(|byte| *byte == 0).nth(1)?;
                Some(
                    ["claude", "codex", "watch", "mcp"]
                        .map(str::as_bytes)
                        .contains(&command),
                )
            };
            self.is_tj() && command() == Some(true)
        }
    }

    /// A process and the ones it runs under, nearest first.
    struct Line(Vec<Program>);

    impl Line {
        /// The line of `pid`, as `read` gives each process, or `None` when there is no such
        /// process, or its line kept changing.
        fn of(pid: u32, read: &impl Fn(u32) -> Option<Program>) -> Option<Self> {
            let mut missing = None;
            let mut first = read(pid)?;
            for _ in 0..READS {
                let mut line = vec![first];
                loop {
                    let parent = line.last()?.parent;
                    // A reused ID could name a process under itself.
                    if parent == 0 || line.iter().any(|program| program.pid == parent) {
                        return Some(Self(line));
                    }
                    if let Some(program) = read(parent) {
                        line.push(program);
                    } else if missing == Some(parent) {
                        // It still is the parent, so it hasn't ended: `/proc` can be mounted to
                        // hide another user's processes (`hidepid`).
                        return Some(Self(line));
                    } else {
                        missing = Some(parent);
                        break;
                    }
                }
                // One that has gone meanwhile is known as it was.
                first = read(pid).unwrap_or_else(|| line.swap_remove(0));
            }
            None
        }

        /// The agent whose command the first process is, or is started by. The nearest program
        /// that shows one counts: one with an agent's variables, or a `tj` reached from a client
        /// it runs, whose variables say only what that `tj` was started by.
        fn agent(&self) -> Option<Agent> {
            let runs_a_client = |at: usize| at > 0 && self.0[at].is_tj() && !self.0[at - 1].is_tj();
            self.0.iter().enumerate().find_map(|(at, program)| {
                if runs_a_client(at) {
                    return Some(Agent {
                        session: None,
                        tj: Some(program.pid),
                    });
                }
                let Marks::Agent(session) = program.marks else {
                    return None;
                };
                let above = (at + 1..self.0.len()).find(|above| self.0[*above].is_tj());
                Some(Agent {
                    session,
                    tj: above.map(|above| self.0[above].pid),
                })
            })
        }
    }

    /// Who sent a signal that asks a `tj` to end.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Asker {
        /// Linux itself, as when a tab closes, or nobody it names.
        System,
        /// Another `tj`, which ends what a dead session left.
        Tj,
        /// A session's agent.
        Agent(Agent),
        /// A program of no agent's.
        Other,
        /// A program that Linux no longer knows, or that has exited with nothing left of what
        /// started it, so whose it was can't be told.
        Unseen,
    }

    impl Asker {
        /// Who the process `sender` is, or `None` when the signal named none, as `read` gives each
        /// process.
        fn find(sender: Option<u32>, read: &impl Fn(u32) -> Option<Program>) -> Self {
            let Some(sender) = sender else {
                return Self::System;
            };
            let Some(line) = Line::of(sender, read) else {
                return Self::Unseen;
            };
            if line.0[0].is_tj() {
                return Self::Tj;
            }
            if let Some(agent) = line.agent() {
                return Self::Agent(agent);
            }
            // Linux gives a program whose parent has gone another one, which says nothing of what
            // started it. Only one in the same session can be that.
            for (at, program) in line.0.iter().enumerate() {
                if at > 0 && program.session != line.0[at - 1].session {
                    break;
                }
                if !program.exited {
                    return Self::Other;
                }
            }
            Self::Unseen
        }

        /// Whether the `tj` that `own` describes ends at this asker's `signal`.
        fn answer(self, signal: Signal, own: &Own, agent: Option<Agent>) -> Answer {
            match self {
                Self::System | Self::Tj | Self::Other => Answer::End,
                // A terminal that quits hangs up on its tabs, and may be gone at once.
                Self::Unseen if signal == Signal::SIGHUP || own.is_left => Answer::End,
                Self::Unseen => Answer::Stay(None),
                Self::Agent(asker) if own.belongs_to(asker, agent) => Answer::End,
                Self::Agent(asker) => Answer::Stay(Some(Refusal {
                    asker,
                    kept: own.kept(agent),
                })),
            }
        }
    }

    /// Whether a `tj` ends when asked to.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(in crate::processes) enum Answer {
        /// It ends.
        End,
        /// It keeps running, and the agent that asked is told, if that is known.
        Stay(Option<Refusal>),
    }

    /// The `tj` that is asked: this process.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(in crate::processes) struct Own {
        /// Its process ID.
        pub(in crate::processes) pid: u32,
        /// The conversation of the client it runs, once known.
        pub(in crate::processes) runs: Option<Handle>,
        /// Whether it runs a client.
        pub(in crate::processes) has_client: bool,
        /// Whether it is the background runtime.
        pub(in crate::processes) is_runtime: bool,
        /// Whether the session it served has gone.
        pub(in crate::processes) is_left: bool,
    }

    impl Own {
        /// Whether this process ends at the `signal` that the process `sender` sent, or `None`
        /// when it named none.
        pub(in crate::processes) fn answer(&self, signal: Signal, sender: Option<u32>) -> Answer {
            // Asked now, since the command that started the runtime makes it its agent's only
            // while that command still runs. One that runs as long as its session doesn't make it
            // that session's, since every session uses it.
            let agent = || {
                let line = Line::of(self.pid, &Program::read)?;
                if self.is_runtime && line.0.get(1)?.serves_a_session() {
                    return None;
                }
                line.agent()
            };
            match Asker::find(sender, &Program::read) {
                asker @ Asker::Agent(_) => asker.answer(signal, self, agent()),
                asker => asker.answer(signal, self, None),
            }
        }

        /// Whether it belongs to `asker`'s session, where `agent` is the one whose command it is:
        /// it was started in that session, or runs under its client, or runs that client.
        fn belongs_to(&self, asker: Agent, agent: Option<Agent>) -> bool {
            let same_session = asker.session.is_some()
                && (asker.session == self.runs
                    || asker.session == agent.and_then(|agent| agent.session));
            let same_tj = asker.tj.is_some()
                && (asker.tj == Some(self.pid) || asker.tj == agent.and_then(|agent| agent.tj));
            same_session || same_tj
        }

        /// What it is, where `agent` is the one whose command it is.
        fn kept(&self, agent: Option<Agent>) -> Kept {
            if self.is_runtime {
                Kept::Runtime
            } else if self.has_client {
                Kept::Session {
                    agent: Agent {
                        session: self.runs,
                        tj: Some(self.pid),
                    },
                    starter: agent,
                }
            } else {
                agent.map_or(Kept::Command, |agent| Kept::Session {
                    agent,
                    starter: None,
                })
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const A: &str = "claude:019a0000-0000-7000-8000-00000000000a";
        const B: &str = "codex:019a0000-0000-7000-8000-00000000000b";

        fn handle(text: &str) -> Handle {
            Handle::parse(text).unwrap()
        }

        /// A running program without variables, in the one session of the terminal, unless it is
        /// the system's own.
        fn program(pid: u32, name: &str, parent: u32) -> Program {
            Program {
                pid,
                name: name.to_owned(),
                parent,
                session: if pid < 9 { pid } else { 9 },
                exited: false,
                marks: Marks::None,
            }
        }

        /// The same program, exited.
        fn exited(program: Program) -> Program {
            Program {
                exited: true,
                ..program
            }
        }

        /// The same program, with the variables of the session `session`.
        fn of(session: &str, program: Program) -> Program {
            Program {
                marks: Marks::Agent(Some(handle(session))),
                ..program
            }
        }

        /// The first process, a desktop's `systemd`, and session A's `tj` 10 with its client 11.
        fn session() -> Vec<Program> {
            vec![
                program(1, "init", 0),
                program(2, "systemd", 1),
                program(9, "bash", 2),
                program(10, "tj", 9),
                program(11, "claude", 10),
            ]
        }

        /// Who asks when `sender` does, among [`session`]'s programs and `others`.
        fn asker(sender: u32, others: &[Program]) -> Asker {
            let programs = [session(), others.to_vec()].concat();
            Asker::find(Some(sender), &|pid| {
                programs.iter().find(|program| program.pid == pid).cloned()
            })
        }

        fn agent(session: Option<&str>, tj: Option<u32>) -> Asker {
            let session = session.map(handle);
            Asker::Agent(Agent { session, tj })
        }

        #[test]
        fn an_agent_is_known_by_the_nearest_program_that_shows_one() {
            let shell = || of(A, program(20, "bash", 11));

            assert_eq!(asker(20, &[shell()]), agent(Some(A), Some(10)));
            // `/usr/bin/kill` has often exited before it is read, and may have been its shell.
            let kill = exited(program(21, "kill", 20));
            assert_eq!(asker(21, &[shell(), kill]), agent(Some(A), Some(10)));
            let kill = exited(program(21, "kill", 11));
            assert_eq!(asker(21, &[kill]), agent(None, Some(10)));
            // Another user's program, as `pkexec` starts, whose variables can't be read.
            let root = program(21, "kill", 20);
            assert_eq!(asker(21, &[shell(), root]), agent(Some(A), Some(10)));
            // Left in the background, with its shell gone.
            let left = of(A, program(22, "sleep", 2));
            assert_eq!(asker(22, &[left]), agent(Some(A), None));
            // A reviewer's own command, which `tj review` of the session started.
            let review = [
                shell(),
                of(A, program(30, "tj", 20)),
                program(31, "claude", 30),
                of(B, program(32, "bash", 31)),
            ];
            assert_eq!(asker(32, &review), agent(Some(B), Some(30)));
            // The `tj` a session's command started runs the client that asks here.
            assert_eq!(asker(31, &review), agent(None, Some(30)));
        }

        #[test]
        fn a_program_of_no_agent_s_is_known_while_it_or_what_started_it_runs() {
            let shell = program(20, "bash", 2);

            assert_eq!(asker(20, std::slice::from_ref(&shell)), Asker::Other);
            let kill = exited(program(21, "kill", 20));
            assert_eq!(asker(21, &[shell, kill]), Asker::Other);
            // `systemd` ends each program at logout, and its variables can't be read.
            assert_eq!(asker(1, &[]), Asker::Other);
            assert_eq!(asker(2, &[]), Asker::Other);
            assert_eq!(asker(21, &[exited(program(21, "kill", 2))]), Asker::Unseen);
            assert_eq!(asker(21, &[exited(program(21, "kill", 1))]), Asker::Unseen);
            assert_eq!(asker(99, &[]), Asker::Unseen);
            // Adopted by another program than `systemd`, which didn't start it.
            let relay = program(3, "relay", 1);
            let left = exited(program(21, "kill", 3));
            assert_eq!(asker(21, &[relay, left]), Asker::Unseen);
            // Its parent is hidden, as another user's can be.
            assert_eq!(asker(21, &[program(21, "kill", 98)]), Asker::Other);
            let gone = exited(program(21, "kill", 98));
            assert_eq!(asker(21, &[gone]), Asker::Unseen);
            assert_eq!(asker(10, &[]), Asker::Tj);
            assert_eq!(Asker::find(None, &|_| None), Asker::System);
        }

        #[test]
        fn a_tj_ends_for_its_own_session_and_for_no_other_agent() {
            let asker = |session: Option<&str>, tj| Agent {
                session: session.map(handle),
                tj,
            };
            let runs = |pid, session: Option<&str>| Own {
                pid,
                runs: session.map(handle),
                has_client: true,
                is_runtime: false,
                is_left: false,
            };
            let command = Own {
                has_client: false,
                ..runs(40, None)
            };
            let ends = |own: &Own, agent, asker| {
                Asker::Agent(asker).answer(Signal::SIGTERM, own, agent) == Answer::End
            };

            // The `tj` that runs the agent's client.
            assert!(ends(&runs(10, None), None, asker(Some(A), Some(10))));
            assert!(ends(&runs(10, Some(A)), None, asker(Some(A), None)));
            assert!(!ends(&runs(10, Some(A)), None, asker(Some(B), Some(50))));
            assert!(!ends(&runs(10, None), None, asker(None, None)));
            // One its command started, or its client, as `tj mcp`, whose variables Codex keeps.
            let started = Some(asker(Some(A), Some(10)));
            assert!(ends(&command, started, asker(Some(A), None)));
            assert!(ends(
                &command,
                Some(asker(None, Some(10))),
                asker(Some(A), Some(10))
            ));
            assert!(!ends(&command, started, asker(Some(B), Some(50))));
            assert!(!ends(&command, None, asker(Some(A), Some(10))));
        }

        #[test]
        fn what_can_t_be_seen_ends_a_tj_only_by_hanging_up() {
            let own = Own {
                pid: 10,
                runs: Some(handle(A)),
                has_client: true,
                is_runtime: false,
                is_left: false,
            };
            let answer = |asker: Asker, signal| asker.answer(signal, &own, None);

            assert_eq!(answer(Asker::Unseen, Signal::SIGHUP), Answer::End);
            for signal in [Signal::SIGTERM, Signal::SIGINT, Signal::SIGQUIT] {
                assert_eq!(answer(Asker::Unseen, signal), Answer::Stay(None));
                assert_eq!(answer(Asker::Other, signal), Answer::End);
                assert_eq!(answer(Asker::System, signal), Answer::End);
                assert_eq!(answer(Asker::Tj, signal), Answer::End);
            }
            let asker = Agent {
                session: Some(handle(B)),
                tj: None,
            };
            let kept = Kept::Session {
                agent: Agent {
                    session: Some(handle(A)),
                    tj: Some(10),
                },
                starter: None,
            };
            let refusal = Some(Refusal { asker, kept });
            for signal in [Signal::SIGTERM, Signal::SIGHUP] {
                assert_eq!(answer(Asker::Agent(asker), signal), Answer::Stay(refusal));
            }
            // A `tj watch` whose session has gone has nobody left to end it.
            let left = Own {
                has_client: false,
                is_left: true,
                ..own
            };
            let answer = Asker::Unseen.answer(Signal::SIGTERM, &left, None);
            assert_eq!(answer, Answer::End);
        }

        #[test]
        fn a_program_s_variables_name_its_session() {
            let id = "019a0000-0000-7000-8000-00000000000a";
            let marks = |text: String| Marks::read(text.as_bytes());

            assert_eq!(marks(String::new()), Marks::None);
            assert_eq!(marks("HOME=/h\0CLAUDECODE=\0".into()), Marks::None);
            assert_eq!(marks("CLAUDECODE=1\0".into()), Marks::Agent(None));
            assert_eq!(
                marks(format!("A=b\0CLAUDE_CODE_SESSION_ID={id}\0")),
                Marks::Agent(Some(handle(A)))
            );
            let both = format!("CLAUDECODE=1\0CODEX_THREAD_ID={id}\0");
            assert_eq!(marks(both), Marks::Agent(None));
        }

        #[test]
        fn this_process_is_read_with_what_it_runs_under() {
            let line = Line::of(std::process::id(), &Program::read).unwrap();

            assert_eq!(line.0[0].pid, std::process::id());
            assert_eq!(line.0[0].parent, std::os::unix::process::parent_id());
            assert!(!line.0[0].exited);
            assert!(line.0.len() > 1);
        }

        /// Start a program of session A, in a session of its own, that ends once its input does.
        fn sender() -> std::process::Child {
            let sender = std::process::Command::new("setsid")
                .args(["sh", "-c", "read -r go"])
                .stdin(std::process::Stdio::piped())
                .env("CLAUDE_CODE_SESSION_ID", handle(A).native_id().to_string())
                .env("CLAUDECODE", "1")
                .env_remove("CODEX_THREAD_ID")
                .spawn()
                .unwrap();
            // Until it runs `sh`, it shows this process's variables and session.
            let is_ready = |program: Program| {
                program.name == "sh"
                    && program.session == program.pid
                    && program.marks == Marks::Agent(Some(handle(A)))
            };
            while !Program::read(sender.id()).is_some_and(is_ready) {}
            sender
        }

        #[test]
        fn a_program_that_has_gone_is_not_taken_for_another_user_s() {
            let mut gone = sender();
            let id = Pid::from_u32(gone.id());
            assert_eq!(is_another_user_s(id), Some(false));
            drop(gone.stdin.take());
            gone.wait().unwrap();

            assert_eq!(is_another_user_s(id), None);
        }

        #[test]
        fn a_running_program_that_hides_its_variables_is_not_taken_as_ended() {
            use std::os::unix::fs::PermissionsExt as _;

            if nix::unistd::Uid::effective().is_root() {
                return; // Linux hides nothing from root.
            }
            // Linux hides those of a program whose file the user can't read.
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("sleep");
            std::fs::copy(which::which("sleep").unwrap(), &program).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o111)).unwrap();
            let mut hidden = std::process::Command::new(&program)
                .arg("600")
                .spawn()
                .unwrap();

            let read = Program::read(hidden.id()).unwrap();
            let shown = std::fs::read(format!("/proc/{}/environ", hidden.id()));
            hidden.kill().unwrap();
            hidden.wait().unwrap();

            assert_eq!(shown.unwrap_err().kind(), ErrorKind::PermissionDenied);
            assert!(!read.exited, "{read:?}");
            assert_eq!(read.marks, Marks::None);
        }

        #[test]
        fn a_sender_known_before_a_hidden_parent_stays_known_once_it_has_gone() {
            // With `hidepid`, no user can read the first process.
            let reads = std::cell::Cell::new(0);
            let read = |pid| {
                if pid != 20 {
                    return None;
                }
                reads.set(reads.get() + 1);
                (reads.get() == 1).then(|| of(A, program(20, "kill", 1)))
            };

            assert_eq!(Asker::find(Some(20), &read), agent(Some(A), None));
        }

        #[test]
        fn a_sender_that_ends_as_it_is_read_never_looks_like_another_user_s() {
            // Linux hides its variables for only a moment as it ends, so many have to.
            let ends = || {
                for _ in 0..250 {
                    let mut sender = sender();
                    let pid = sender.id();
                    drop(sender.stdin.take());
                    let collected = thread::spawn(move || sender.wait().unwrap());
                    loop {
                        let gone = collected.is_finished();
                        let sender = Program::read(pid);
                        assert!(
                            sender.as_ref().is_none_or(|sender| {
                                sender.exited || sender.marks == Marks::Agent(Some(handle(A)))
                            }),
                            "{sender:?}"
                        );
                        if gone {
                            break;
                        }
                    }
                }
            };
            thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(ends);
                }
            });
        }

        #[test]
        fn a_program_that_starts_another_in_its_place_is_still_its_agent_s() {
            // A shell that puts another in its place, again and again, once it is told to.
            let script = r#"[ "$1" = 0 ] || exec sh -c "$0" "$0" $(($1 - 1))"#;
            let waits = format!("read -r go; {script}");
            let mut shell = std::process::Command::new("sh")
                .args(["-c", &waits, script, "400"])
                .stdin(std::process::Stdio::piped())
                .env("CLAUDE_CODE_SESSION_ID", handle(A).native_id().to_string())
                .env("CLAUDECODE", "1")
                .env_remove("CODEX_THREAD_ID")
                .spawn()
                .unwrap();

            // Until it runs its first program, it shows this one's variables. It then waits, so it
            // can't have ended before it is seen, however busy the computer is.
            let its_own = Marks::Agent(Some(handle(A)));
            while Program::read(shell.id()).unwrap().marks != its_own {}
            drop(shell.stdin.take());
            let mut seen = 0;
            loop {
                let program = Program::read(shell.id()).expect("nobody has collected it");
                if program.exited {
                    break;
                }
                assert_eq!(program.marks, its_own, "after {seen}");
                seen += 1;
            }

            // It really had.
            let ended = shell.try_wait().unwrap();
            assert!(ended.is_some(), "after {seen}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_within_a_minute_are_one_message() {
        let asker = Handle::parse("claude:019a0000-0000-7000-8000-00000000000a").unwrap();
        let at = |second| DateTime::from_timestamp(second, 0).unwrap();
        let id = |kept: &str, second| Refusal::message(asker, kept, at(second)).id();

        assert_eq!(id("session b", 60), id("session b", 119));
        assert_ne!(id("session b", 60), id("session b", 120));
        assert_ne!(id("session b", 60), id("session c", 60));
        let message = Refusal::message(asker, "session b", at(0));
        assert_eq!(message.recipient(), asker);
        assert!(
            message
                .body()
                .as_str()
                .starts_with("TJ kept session b running.")
        );
    }
}
