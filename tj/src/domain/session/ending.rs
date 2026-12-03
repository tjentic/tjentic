use std::fmt;

use thiserror::Error;

/// How a launch ended, as its session process saw it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ending {
    /// The client exited with status 0 while its terminal stayed up: you quit it.
    Quit,
    /// The terminal hung up while the terminal process ran on, and nothing was stopping.
    TabClosed,
    /// Any other hangup: the terminal went too, or the system or login session was stopping.
    HungUp,
    /// A terminate signal reached the session process.
    Terminated,
    /// The client exited non-zero or by a signal, with no hangup.
    Crashed,
    /// TJ ended it because its work finished.
    Finished,
    /// The client never started.
    NotStarted,
    /// Ended without a recorded cause, as every launch did before endings were recorded, or with a
    /// name this build doesn't know. Holds the stored name, such as `closed`.
    Unrecorded(String),
}

/// A launcher named an ending TJ doesn't record.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "`{0}` is not a launch ending: expected quit, tab-closed, hangup, terminated, crashed, \
     finished or not-started"
)]
pub struct UnknownName(pub String);

impl Ending {
    /// The name every launcher recorded before endings were recorded.
    const CLOSED: &str = "closed";

    /// A recorded ending by name, or `None` for a name TJ doesn't record.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "quit" => Self::Quit,
            "tab-closed" => Self::TabClosed,
            "hangup" => Self::HungUp,
            "terminated" => Self::Terminated,
            "crashed" => Self::Crashed,
            "finished" => Self::Finished,
            "not-started" => Self::NotStarted,
            _ => return None,
        })
    }

    /// Accept the name a launcher gives. `closed`, which launchers started before endings were
    /// recorded still send, is [`Ending::Unrecorded`]; any other unknown name is refused.
    pub fn parse(name: &str) -> Result<Self, UnknownName> {
        match Self::named(name) {
            Some(ending) => Ok(ending),
            None if name == Self::CLOSED => Ok(Self::Unrecorded(name.to_owned())),
            None => Err(UnknownName(name.to_owned())),
        }
    }

    /// Read a stored name. An ended launch is never written again, so a name this build doesn't
    /// know is kept as [`Ending::Unrecorded`].
    pub(crate) fn read(name: &str) -> Self {
        Self::named(name).unwrap_or_else(|| Self::Unrecorded(name.to_owned()))
    }

    /// The recorded name.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Quit => "quit",
            Self::TabClosed => "tab-closed",
            Self::HungUp => "hangup",
            Self::Terminated => "terminated",
            Self::Crashed => "crashed",
            Self::Finished => "finished",
            Self::NotStarted => "not-started",
            Self::Unrecorded(name) => name,
        }
    }

    /// The tab this ending leaves, or `None` for a client that never started, whose launch leaves
    /// the tab to the launch before it. A launch unended when endings began to be recorded
    /// belongs to the cutover: its old launcher can't tell a close from a stop, so however it ends,
    /// its tab stopped while open.
    pub(super) fn tab(&self, cutover: bool) -> Option<Tab> {
        Some(match self {
            Self::NotStarted => return None,
            _ if cutover => Tab::Stopped(Stop::Cutover),
            Self::Quit | Self::TabClosed => Tab::Closed(Closer::You),
            Self::Finished => Tab::Closed(Closer::Tj),
            Self::HungUp => Tab::Stopped(Stop::HungUp),
            Self::Terminated => Tab::Stopped(Stop::Terminated),
            Self::Crashed => Tab::Stopped(Stop::Crashed),
            Self::Unrecorded(_) => Tab::Unknown,
        })
    }
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a session's tab was open, closed or stopped while open. Derived from its last started
/// launch whenever it is read, and never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    /// The launch is running.
    Open,
    /// Closed on purpose.
    Closed(Closer),
    /// Stopped while it was open: nobody closed it, so step 2k's `tj recover --open` is to
    /// reopen it.
    Stopped(Stop),
    /// Ended before TJ recorded how.
    Unknown,
}

/// Who closed a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Closer {
    /// You quit the client or closed its tab.
    You,
    /// TJ ended the session because its work finished.
    Tj,
}

/// Why a tab stopped while open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
    /// The terminal hung up, and it was not proven a closed tab.
    HungUp,
    /// A terminate signal reached the session process.
    Terminated,
    /// The client exited non-zero or by a signal.
    Crashed,
    /// No ending was recorded, and the session process is gone.
    Lost,
    /// A launch from before endings were recorded, ended by its old launcher.
    Cutover,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::HungUp => "its terminal hung up",
            Self::Terminated => "it was terminated",
            Self::Crashed => "the client crashed",
            Self::Lost => "its process is gone",
            Self::Cutover => "it was open when TJ began recording endings",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchers_name_only_recorded_endings_and_the_old_closed() {
        for name in [
            "quit",
            "tab-closed",
            "hangup",
            "terminated",
            "crashed",
            "finished",
            "not-started",
        ] {
            assert_eq!(Ending::parse(name).unwrap().as_str(), name);
        }
        assert_eq!(
            Ending::parse("closed").unwrap(),
            Ending::Unrecorded("closed".to_owned())
        );
        for refused in ["lost", "cutover", "Quit", "", "hung-up"] {
            assert_eq!(Ending::parse(refused), Err(UnknownName(refused.to_owned())));
        }
    }

    #[test]
    fn a_stored_name_this_build_does_not_know_keeps_its_text() {
        let stored = Ending::read("vanished");
        assert_eq!(stored, Ending::Unrecorded("vanished".to_owned()));
        assert_eq!(stored.as_str(), "vanished");
        assert_eq!(Ending::read("hangup"), Ending::HungUp);
    }

    #[test]
    fn only_a_quit_a_closed_tab_or_tj_closes_a_tab() {
        let tab = |name: &str| Ending::read(name).tab(false);
        assert_eq!(tab("quit"), Some(Tab::Closed(Closer::You)));
        assert_eq!(tab("tab-closed"), Some(Tab::Closed(Closer::You)));
        assert_eq!(tab("finished"), Some(Tab::Closed(Closer::Tj)));
        assert_eq!(tab("hangup"), Some(Tab::Stopped(Stop::HungUp)));
        assert_eq!(tab("terminated"), Some(Tab::Stopped(Stop::Terminated)));
        assert_eq!(tab("crashed"), Some(Tab::Stopped(Stop::Crashed)));
        assert_eq!(tab("closed"), Some(Tab::Unknown));
        assert_eq!(tab("not-started"), None);
    }

    #[test]
    fn a_cutover_launch_stopped_however_its_old_launcher_ended_it() {
        for name in ["closed", "quit", "tab-closed"] {
            assert_eq!(
                Ending::read(name).tab(true),
                Some(Tab::Stopped(Stop::Cutover))
            );
        }
        assert_eq!(Ending::NotStarted.tab(true), None);
    }
}
