/// Which agent asked a process to end, and whether it may.
pub mod asker;
/// Children a session starts, each in a process group or job of its own.
pub mod child;
/// Processes that outlive whoever started them, such as TJ's background runtime.
pub(crate) mod detached;
/// Ending a session's process groups, and those of a session process that died.
pub mod ending;
/// The terminal's foreground, handed to the interactive client and taken back.
#[cfg(unix)]
pub mod foreground;
/// The signals that ask a session process to end.
pub mod signals;

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::Path,
};

use chrono::{DateTime, Datelike as _, Utc};
use easy_ext::ext;
#[cfg(unix)]
use nix::unistd::getpgid;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, ThreadKind, UpdateKind};
use thiserror::Error;
use uuid::Uuid;

#[cfg(unix)]
use crate::domain::session::Group;
use crate::domain::session::{
    Wrapper,
    ports::{ProcessTableError, Processes},
};

/// The first year a time from sysinfo can be in. On Linux it counts every process's start from the
/// boot time, and takes the machine's uptime for that when it can't read `/proc/stat`, as when
/// this process is out of file handles, which gives times just after 1970.
const EARLIEST_YEAR: i32 = 2000;

/// Seconds since the Unix epoch at which sysinfo saw a process start; zero means it could not
/// inspect the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StartTime(u64);

impl StartTime {
    fn time(self) -> Result<DateTime<Utc>, ProcessTableError> {
        i64::try_from(self.0)
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .filter(|at| at.year() >= EARLIEST_YEAR)
            .ok_or_else(|| ProcessTableError("unknown process start time".into()))
    }
}

/// What the process table says about one process.
#[ext(ProcessExt)]
impl sysinfo::Process {
    /// Whether it has exited; a zombie waits only for its parent to collect it.
    fn has_exited(&self) -> bool {
        matches!(
            self.status(),
            sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
        )
    }

    /// When it started.
    #[cfg(unix)]
    fn started_at(&self) -> Result<DateTime<Utc>, ProcessTableError> {
        StartTime(self.start_time()).time()
    }

    /// Whether it is a TJ runtime, `tj runtime`, which every session of a state folder shares: a
    /// client's `tj` command may have started it, but ending that session never ends it. Its
    /// command line must have been asked for.
    #[cfg(unix)]
    fn is_runtime(&self) -> Result<bool, ProcessTableError> {
        Ok(matches!(&self.command()?[..], [_, command] if command == "runtime"))
    }

    /// Its command line, which must have been asked for. sysinfo leaves one it couldn't read
    /// empty, as a kernel thread's is, so on Linux an empty one is read again.
    fn command(&self) -> Result<Vec<OsString>, ProcessTableError> {
        #[cfg(target_os = "linux")]
        if self.cmd().is_empty() {
            use std::os::unix::ffi::OsStringExt as _;

            let text = proc_file(self.pid(), "cmdline")
                .map_err(|e| ProcessTableError(Box::new(e)))?
                .unwrap_or_default();
            return Ok(text
                .split(|byte| *byte == 0)
                .filter(|argument| !argument.is_empty())
                .map(|argument| OsString::from_vec(argument.to_vec()))
                .collect());
        }
        Ok(self.cmd().to_vec())
    }

    /// The ID of its process group, or `None` once it has gone.
    #[cfg(unix)]
    fn group(&self) -> Option<u32> {
        let pid = i32::try_from(self.pid().as_u32()).ok()?;
        let group = getpgid(Some(nix::unistd::Pid::from_raw(pid))).ok()?;
        u32::try_from(group.as_raw()).ok()
    }
}

/// The file `name` of the process `pid` in Linux's `/proc`, or `None` when no process has the ID,
/// or only another user's, which `/proc` can be mounted to hide (`hidepid`).
#[cfg(target_os = "linux")]
fn proc_file(pid: Pid, name: &str) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(format!("/proc/{pid}/{name}")) {
        Ok(text) => Ok(Some(text)),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            )
                // It ended between the opening and the reading.
                || error.raw_os_error() == Some(nix::errno::Errno::ESRCH as i32) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The group's ID as the system calls take it.
#[cfg(unix)]
impl TryFrom<Group> for nix::unistd::Pid {
    type Error = std::num::TryFromIntError;

    fn try_from(group: Group) -> Result<Self, Self::Error> {
        i32::try_from(group.leader()).map(Self::from_raw)
    }
}

/// A variable as a process's environment holds it, `NAME=value`.
#[ext(OsStrExt)]
impl std::ffi::OsStr {
    /// Its name and value.
    #[cfg(unix)]
    fn assignment(&self) -> Option<(OsString, OsString)> {
        use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
        let bytes = self.as_bytes();
        let at = bytes.iter().position(|byte| *byte == b'=')?;
        let part = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
        (at > 0).then(|| (part(&bytes[..at]), part(&bytes[at + 1..])))
    }

    /// Its name and value. A name that starts with `=` is one of Windows' own.
    #[cfg(windows)]
    fn assignment(&self) -> Option<(OsString, OsString)> {
        let (name, value) = self.to_str()?.split_once('=')?;
        (!name.is_empty()).then(|| (name.into(), value.into()))
    }
}

/// A process this one runs under, or itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    /// Its ID.
    pub pid: u32,
    /// Its program's name.
    pub name: OsString,
}

impl Ancestor {
    /// This process and the ones it runs under, nearest first, or none when they can't be read.
    pub fn all() -> Vec<Self> {
        Self::of(std::process::id())
    }

    /// The process `pid` and the ones it runs under, nearest first, or none when they can't be
    /// read.
    pub fn of(pid: u32) -> Vec<Self> {
        let mut table = Self::table();
        let mut found = Vec::new();
        let mut next = pid;
        // Taken out as it is found, since a reused ID could name a process under itself.
        while let Some((parent, name)) = table.remove(&next) {
            found.push(Self { pid: next, name });
            next = parent;
        }
        found
    }

    /// The program that started the process `pid`, which can have done so in a shell, as Node does
    /// on Windows.
    pub fn starter(pid: u32) -> Option<Self> {
        Self::past_shells(Self::of(pid).into_iter().skip(1).collect())
    }

    /// The nearest of `above` that is no shell, or the nearest when only the system is.
    fn past_shells(above: Vec<Self>) -> Option<Self> {
        let program = above
            .iter()
            .position(|process| !process.is_shell())
            .filter(|at| above[*at].pid > 1);
        above.into_iter().nth(program.unwrap_or(0))
    }

    fn is_shell(&self) -> bool {
        let name = Path::new(&self.name).file_stem().unwrap_or_default();
        let name = name.to_string_lossy().to_ascii_lowercase();
        // A login shell's name starts with a dash.
        matches!(
            name.trim_start_matches('-'),
            "sh" | "bash" | "dash" | "zsh" | "ksh" | "fish" | "cmd" | "powershell" | "pwsh"
        )
    }

    /// Every process's parent and name, by its ID, or none when they can't be read.
    fn table() -> HashMap<u32, (u32, OsString)> {
        let Ok(mut system) = System::new() else {
            return HashMap::new();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let table = system.processes().iter().map(|(pid, process)| {
            let parent = process.parent().map_or(0, Pid::as_u32);
            (pid.as_u32(), (parent, process.name().to_owned()))
        });
        // sysinfo gives no parent for another user's process on macOS, such as the `login` that
        // terminals there start a shell under, and `ps` does.
        #[cfg(target_os = "macos")]
        let table = table.chain(Self::listed());
        table.collect()
    }

    /// Every process's ID, parent and name as macOS's `ps` lists them, or none when it can't
    /// run, as in a sandbox.
    #[cfg(target_os = "macos")]
    fn listed() -> Vec<(u32, (u32, OsString))> {
        let listing = std::process::Command::new("/bin/ps")
            .args(["-ax", "-o", "pid=", "-o", "ppid=", "-o", "ucomm="])
            .stdin(std::process::Stdio::null())
            .output()
            .map_or_default(|output| output.stdout);
        String::from_utf8_lossy(&listing)
            .lines()
            .filter_map(|line| {
                let (pid, rest) = line.trim().split_once(' ')?;
                let (parent, name) = rest.trim().split_once(' ')?;
                let name = name.trim().into();
                Some((pid.parse().ok()?, (parent.parse().ok()?, name)))
            })
            .collect()
    }
}

/// Whether the process `pid` started this one. On Windows an update runs the new `tj` under the
/// old one, which counts as the same command.
pub(crate) fn started_by(pid: u32) -> bool {
    #[cfg(unix)]
    return std::os::unix::process::parent_id() == pid;
    #[cfg(windows)]
    return Ancestor::all()
        .iter()
        .skip(1)
        .find(|above| !above.name.eq_ignore_ascii_case("tj.exe"))
        .is_some_and(|above| above.pid == pid);
}

/// The operating system's process table.
#[derive(Debug, Default)]
pub struct Table;

impl Processes for Table {
    fn started_at(&self, pid: u32) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
        let mut entry = Entry::new(pid)?;
        let first = entry.start_time()?;
        started_at_from(first, || entry.start_time())
    }
}

/// One PID's entry in the process table, read as often as asked.
struct Entry {
    system: System,
    pid: Pid,
}

impl Entry {
    fn new(pid: u32) -> Result<Self, ProcessTableError> {
        Ok(Self {
            system: System::new().map_err(|e| ProcessTableError(Box::new(e)))?,
            pid: Pid::from_u32(pid),
        })
    }

    /// What the table says of the process that now has the PID, or `None` when it was read and
    /// doesn't list the PID.
    fn read(&mut self) -> Result<Option<&sysinfo::Process>, ProcessTableError> {
        let me = Pid::from_u32(std::process::id());
        // Asked to remove dead processes, sysinfo drops a PID no longer listed from `system`, so
        // a later read sees it go. It drops a repeated ID from the list first, so `self.pid` may be
        // `me`.
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[self.pid, me]),
            true,
            ProcessRefreshKind::nothing(),
        );
        // sysinfo leaves out what it can't read and doesn't say so. This process, which runs,
        // shows whether there was a table to read; on Linux, where each process is a read of its
        // own, only reading this one again shows why it is missing.
        if self.system.process(self.pid).is_none() {
            self.system.process(me).ok_or_else(unread)?;
            #[cfg(target_os = "linux")]
            if proc_file(self.pid, "stat")
                .map_err(|e| ProcessTableError(Box::new(e)))?
                .is_some()
            {
                return Err(unread());
            }
        }
        // Asked for an ID, sysinfo also gives a thread that has it, with the thread's start time.
        Ok(self
            .system
            .process(self.pid)
            .filter(|process| process.thread_kind() != Some(ThreadKind::Userland)))
    }

    /// The start time of the process that now has the PID, or `None` when none runs: the table
    /// no longer lists the PID, or its process has exited.
    fn start_time(&mut self) -> Result<Option<StartTime>, ProcessTableError> {
        Ok(self
            .read()?
            .filter(|process| !process.has_exited())
            .map(|process| StartTime(process.start_time())))
    }
}

/// sysinfo left out a process that runs.
fn unread() -> ProcessTableError {
    ProcessTableError("a running process is missing from it".into())
}

/// When a process started, from `first`, its start time in a read of the table, or `None` when
/// it isn't running. On Windows sysinfo lists processes and only then opens each for its start
/// time, which reads zero when it can't: for one that ends in between, as a killed job's do
/// (#518), and for a live one this account can't open. So after a zero, `again` reads the table
/// once more: a process no longer listed has gone, and one still listed is unknown.
fn started_at_from(
    first: Option<StartTime>,
    again: impl FnOnce() -> Result<Option<StartTime>, ProcessTableError>,
) -> Result<Option<DateTime<Utc>>, ProcessTableError> {
    match first {
        Some(StartTime(0)) => again()?.map(StartTime::time).transpose(),
        start => start.map(StartTime::time).transpose(),
    }
}

/// A TJ runtime couldn't be ended.
#[derive(Debug, Error)]
pub enum EndRuntimeError {
    /// Whether it still runs can't be told.
    #[error(transparent)]
    Table(#[from] ProcessTableError),
    /// The process isn't a runtime.
    #[error("it isn't a runtime of tj's")]
    Another,
    /// The system refused.
    #[error("the system refused to end it")]
    Refused,
}

impl Table {
    /// End the TJ runtime `runtime`, unless it has gone. On Unix it is asked to, and leaves in its
    /// own time as it does for a build that replaces it; Windows gives a process with no window
    /// no such request, so there it ends at once.
    pub fn end_runtime(&self, runtime: Wrapper) -> Result<(), EndRuntimeError> {
        if !runtime.is_running(self)? {
            return Ok(());
        }
        let pid = Pid::from_u32(runtime.pid());
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        let Some(process) = system.process(pid) else {
            return Ok(());
        };
        if process
            .command()?
            .get(1)
            .is_none_or(|command| command != "runtime")
        {
            return Err(EndRuntimeError::Another);
        }
        if process
            .kill_with(sysinfo::Signal::Term)
            .unwrap_or_else(|| process.kill())
            // Another `tj` may have ended it since it was read.
            || !runtime.is_running(self)?
        {
            Ok(())
        } else {
            Err(EndRuntimeError::Refused)
        }
    }

    /// The variables `process` started with, or `None` when it has ended or they can't be read.
    pub fn environment(&self, process: Wrapper) -> Option<Vec<(OsString, OsString)>> {
        if !process.is_running(self).ok()? {
            return None;
        }
        let pid = Pid::from_u32(process.pid());
        let mut system = System::new().ok()?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
        );
        let variables: Vec<_> = system
            .process(pid)?
            .environ()
            .iter()
            .filter_map(|variable| variable.assignment())
            .collect();
        (!variables.is_empty()).then_some(variables)
    }

    /// The name of the program `process` runs, or `None` when it has ended or can't be read.
    pub(crate) fn program(&self, process: Wrapper) -> Option<OsString> {
        if !process.is_running(self).ok()? {
            return None;
        }
        let pid = Pid::from_u32(process.pid());
        let mut system = System::new().ok()?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        Some(system.process(pid)?.name().to_owned())
    }

    /// When the machine last booted, as the process table gives it.
    pub fn booted_at(&self) -> Result<DateTime<Utc>, ProcessTableError> {
        let seconds = System::boot_time().map_err(|e| ProcessTableError(Box::new(e)))?;
        StartTime(seconds).time()
    }

    /// Every process that could be read, with its command line, which [`ProcessExt::command`]
    /// gives, and the first failure when one that runs couldn't be. One that Linux's `/proc` is
    /// mounted to hide (`hidepid`) isn't a failure, nor is one on macOS, where sysinfo doesn't
    /// tell it from one that has ended.
    fn all() -> Result<(System, Result<(), ProcessTableError>), ProcessTableError> {
        let mut system = System::new().map_err(|e| ProcessTableError(Box::new(e)))?;
        // Listed first, so that each of them sysinfo then leaves out has ended or wasn't read. The
        // entries would each keep the folder open, so only the IDs are kept.
        #[cfg(target_os = "linux")]
        let running = std::fs::read_dir("/proc").and_then(|entries| {
            entries
                .filter_map(|entry| match entry {
                    Ok(entry) => entry.file_name().to_str()?.parse().ok().map(Ok),
                    Err(error) => Some(Err(error)),
                })
                .collect::<std::io::Result<Vec<Pid>>>()
        });
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        let complete = system
            .process(Pid::from_u32(std::process::id()))
            .map(|_| ())
            .ok_or_else(unread);
        #[cfg(target_os = "linux")]
        let complete = complete.and_then(|()| {
            running
                .map_err(|e| ProcessTableError(Box::new(e)))?
                .into_iter()
                .filter(|pid| system.process(*pid).is_none())
                .try_for_each(|pid| match proc_file(pid, "stat") {
                    Ok(None) => Ok(()),
                    Ok(Some(_)) => Err(unread()),
                    Err(error) => Err(ProcessTableError(Box::new(error))),
                })
        });
        Ok((system, complete))
    }

    /// A running Codex process that names this session on its command line, such as a plain
    /// `codex resume <id>`. This process and its ancestors, such as the shell that ran `tj`, do
    /// not count.
    pub fn codex_holding(&self, id: Uuid) -> Result<Option<u32>, ProcessTableError> {
        let (screens, complete) = Self::codex()?;
        match screens.naming(id).find(|codex| !codex.ours) {
            Some(codex) => Ok(Some(codex.pid)),
            None => complete.map(|()| None),
        }
    }

    /// The Codex processes that run now.
    pub fn codex_screens(&self) -> Result<CodexScreens, ProcessTableError> {
        let (screens, complete) = Self::codex()?;
        complete.map(|()| screens)
    }

    /// Whether `pid` is this process or one of those it was started under.
    pub fn is_ours(&self, pid: u32) -> Result<bool, ProcessTableError> {
        let (system, _) = Self::all()?;
        Ok(ancestry(&system).contains(&Pid::from_u32(pid)))
    }

    /// The Codex processes that could be read, and the first failure when one that runs couldn't
    /// be.
    fn codex() -> Result<(CodexScreens, Result<(), ProcessTableError>), ProcessTableError> {
        let (system, mut complete) = Self::all()?;
        let ours = ancestry(&system);
        let mut screens = CodexScreens::default();
        for (pid, process) in system.processes() {
            if process.has_exited() {
                continue;
            }
            let command = match process.command() {
                Ok(command) => command,
                Err(error) => {
                    complete = complete.and(Err(error));
                    continue;
                }
            };
            let codex = process.name().to_string_lossy().contains("codex")
                || command
                    .iter()
                    .take(2)
                    .any(|arg| arg.to_string_lossy().contains("codex"));
            if codex {
                screens.0.push(Codex {
                    pid: pid.as_u32(),
                    arguments: command
                        .iter()
                        .map(|argument| argument.to_string_lossy().into_owned())
                        .collect(),
                    started_at: StartTime(process.start_time()).time().ok(),
                    ours: ours.contains(pid),
                });
            }
        }
        Ok((screens, complete))
    }
}

/// This process and those it was started under.
fn ancestry(system: &System) -> HashSet<Pid> {
    let mut ours = HashSet::new();
    let mut next = Some(Pid::from_u32(std::process::id()));
    while let Some(pid) = next {
        if !ours.insert(pid) {
            break;
        }
        next = system.process(pid).and_then(sysinfo::Process::parent);
    }
    ours
}

/// The Codex processes that ran at one moment.
#[derive(Debug, Default)]
pub struct CodexScreens(Vec<Codex>);

/// One running Codex process.
#[derive(Debug)]
struct Codex {
    pid: u32,
    arguments: Vec<String>,
    /// When it started, if that could be read.
    started_at: Option<DateTime<Utc>>,
    /// Whether it is this process or one of those it was started under.
    ours: bool,
}

impl CodexScreens {
    /// The processes that name `session` on their command line. One that opened a copy of it, with
    /// `codex fork <id>`, doesn't have it open.
    fn naming(&self, session: Uuid) -> impl Iterator<Item = &Codex> {
        let session = session.to_string();
        self.0.iter().filter(move |codex| {
            let mut before = None;
            codex.arguments.iter().any(|argument| {
                let copied = before
                    .replace(argument)
                    .is_some_and(|before| before == "fork");
                *argument == session && !copied
            })
        })
    }

    /// Whether one names `session` on its command line, such as a plain `codex resume <id>`.
    pub fn name(&self, session: Uuid) -> bool {
        self.naming(session).next().is_some()
    }

    /// Whether one may show a session recorded at `recorded`, which ran at that moment: it
    /// started before then, or it resumed a session its command line doesn't name. Otherwise its
    /// command line and folder rule nothing out, since a screen can open another session.
    pub fn may_show(&self, recorded: DateTime<Utc>) -> bool {
        self.0.iter().any(|codex| {
            !codex.has("app-server")
                && (codex.resumed_unnamed()
                    || codex.started_at.is_none_or(|started| started <= recorded))
        })
    }
}

impl Codex {
    fn has(&self, argument: &str) -> bool {
        self.arguments.iter().any(|given| given == argument)
    }

    /// Whether it opened a saved session without its ID, such as `codex resume --last` or one
    /// picked from the list `codex resume` shows.
    fn resumed_unnamed(&self) -> bool {
        self.has("resume") && !self.arguments.iter().any(|a| Uuid::parse_str(a).is_ok())
    }
}

/// Make this process's standard input, output and error handles not inheritable, so a child
/// gets them only where its command names them: Rust's standard library duplicates those as
/// inheritable for the start alone. Otherwise every child inherits them, and a runtime that
/// outlives this `tj` keeps its output pipes open for whatever reads them to their end (#391).
/// Each is replaced by a duplicate that isn't inheritable, and the original closed. A missing
/// handle, as a program without a console has, stays missing.
#[cfg(windows)]
pub fn withhold_standard_handles() -> Result<(), WithholdError> {
    use std::{collections::HashSet, os::windows::io::IntoRawHandle as _};

    use filedescriptor::{AsRawFileDescriptor as _, FileDescriptor, StdioDescriptor};

    // Every copy is made before any original closes, since a parent may pass one handle as two
    // streams, as for merged output.
    let copies = [
        (
            StdioDescriptor::Stdin,
            FileDescriptor::dup(&std::io::stdin()),
        ),
        (
            StdioDescriptor::Stdout,
            FileDescriptor::dup(&std::io::stdout()),
        ),
        (
            StdioDescriptor::Stderr,
            FileDescriptor::dup(&std::io::stderr()),
        ),
    ];
    let mut originals = Vec::new();
    let mut failure = None;
    for (stream, copy) in copies {
        // `redirect_stdio` installs a duplicate of the copy, which isn't inheritable either, and
        // returns the original.
        match copy.and_then(|copy| FileDescriptor::redirect_stdio(&copy, stream)) {
            Ok(original) => originals.push(original),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    let mut closed = HashSet::new();
    for original in originals {
        if !closed.insert(original.as_raw_file_descriptor()) {
            // Another stream's original was the same handle, and closes it.
            let _ = original.into_raw_handle();
        }
    }
    failure.map_or(Ok(()), |error| Err(WithholdError(error)))
}

/// This process's standard handles couldn't be kept from its children.
#[cfg(windows)]
#[derive(Debug, thiserror::Error)]
#[error("cannot keep tj's standard handles from the programs it starts")]
pub struct WithholdError(#[source] filedescriptor::Error);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::Wrapper;

    #[test]
    fn a_program_that_starts_another_in_a_shell_is_the_one_that_started_it() {
        for (above, starter) in [
            (&["T3 Code", "launchd"][..], "T3 Code"),
            (&["cmd.exe", "node.exe", "explorer.exe"], "node.exe"),
            (&["-zsh", "sh", "node", "launchd"], "node"),
            (&["bash", "launchd"], "bash"),
        ] {
            let last = above.len();
            let above = above.iter().enumerate().map(|(at, name)| Ancestor {
                pid: u32::try_from(last - at).unwrap(),
                name: (*name).into(),
            });
            let found = Ancestor::past_shells(above.collect()).unwrap();
            assert_eq!(found.name, starter);
        }
    }

    #[test]
    fn a_codex_started_later_may_show_a_session_only_when_it_resumed_one_it_does_not_name() {
        let recorded = DateTime::from_timestamp(1_000_000_000, 0).unwrap();
        let named = "019a0000-0000-7000-8000-0000000000c7";
        for (arguments, may) in [
            (&["codex", "resume", "--last"][..], true),
            (&["codex", "resume"], true),
            (&["codex", "resume", "parser work"], true),
            (&["codex", "resume", named], false),
            (&["codex"], false),
            (&["codex", "app-server", "resume"], false),
        ] {
            let screens = CodexScreens(vec![Codex {
                pid: 1,
                arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
                started_at: Some(recorded + chrono::TimeDelta::days(1)),
                ours: false,
            }]);
            assert_eq!(screens.may_show(recorded), may, "{arguments:?}");
        }
    }

    #[test]
    fn a_codex_that_opened_a_copy_of_a_session_does_not_have_that_one_open() {
        let id = Uuid::from_u128(0xc7);
        let named = id.to_string();
        for (arguments, holds) in [
            (&["codex", "resume", "--cd", "/work", &named][..], true),
            (
                &["codex", "--cd", "/work", "fork", &named, "Read it"],
                false,
            ),
            (&["codex", "exec", "--json", "fork", &named], false),
            (&["codex", "resume"], false),
        ] {
            let screens = CodexScreens(vec![Codex {
                pid: 1,
                arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
                started_at: None,
                ours: false,
            }]);
            assert_eq!(screens.naming(id).count() == 1, holds, "{arguments:?}");
        }
    }

    #[test]
    fn this_process_is_running_and_a_shifted_start_time_is_not() {
        let me = Wrapper::running(std::process::id(), &Table)
            .unwrap()
            .unwrap();
        assert!(me.is_running(&Table).unwrap());
        let reused = Wrapper::new(me.pid(), me.started_at() - chrono::TimeDelta::minutes(5));
        assert!(!reused.is_running(&Table).unwrap());
    }

    #[test]
    fn an_uninspectable_process_is_unknown_not_stopped() {
        assert!(StartTime(0).time().is_err());
        // Two weeks of uptime, as sysinfo gives for the boot time it couldn't read.
        assert!(StartTime(1_209_600).time().is_err());
        assert!(StartTime(1_800_000_000).time().is_ok());
    }

    #[test]
    fn a_process_listed_without_a_start_time_has_gone_only_once_it_is_no_longer_listed() {
        let started = StartTime(1_800_000_000);
        let at = started.time().unwrap();
        let unread = StartTime(0);
        for (first, again, expected) in [
            (None, Some(unread), Some(None)),
            (Some(started), Some(unread), Some(Some(at))),
            // It ended between being listed and being opened, as a killed job's processes do (#518).
            (Some(unread), None, Some(None)),
            (Some(unread), Some(started), Some(Some(at))),
            // Still listed and still unread: unknown, never stopped.
            (Some(unread), Some(unread), None),
        ] {
            assert_eq!(
                started_at_from(first, || Ok(again)).ok(),
                expected,
                "{first:?} then {again:?}"
            );
        }
    }

    /// Only on Unix, where a collected process leaves the table at once: on Windows one stays
    /// listed while any process holds a handle to it (#526). sysinfo drops an unlisted PID in code
    /// both share.
    #[cfg(unix)]
    #[test]
    fn a_second_read_of_an_entry_sees_its_process_go() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let mut entry = Entry::new(child.id()).unwrap();
        assert!(entry.read().unwrap().is_some());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(entry.read().unwrap().is_none());
    }

    /// Up to the first process, past those of other users.
    #[cfg(unix)]
    #[test]
    fn the_ancestors_reach_from_this_process_to_the_first() {
        let ancestors = Ancestor::all();

        assert_eq!(ancestors[0].pid, std::process::id());
        assert_eq!(ancestors[1].pid, std::os::unix::process::parent_id());
        // A container may start a process under none of its own.
        #[cfg(target_os = "macos")]
        assert_eq!(ancestors.last().unwrap().pid, 1, "{ancestors:?}");
    }
}
