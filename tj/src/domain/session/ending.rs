use std::fmt;

use strum::{IntoStaticStr, VariantArray};
use thiserror::Error;

/// How a launch ended, as its session process saw it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ending {
    /// An ending TJ records.
    Recorded(Cause),
    /// Ended without a recorded cause, as every launch did before endings were recorded, or with a
    /// name this build doesn't know. Holds the stored name, such as `closed`.
    Unrecorded(String),
}

/// Why a launch ended, under the name launchers give and the store keeps.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, IntoStaticStr, VariantArray, strum::VariantNames,
)]
#[strum(serialize_all = "kebab-case")]
pub enum Cause {
    /// The client exited with status 0 while its terminal stayed up: you quit it.
    Quit,
    /// The terminal hung up while the terminal process ran on, and nothing was stopping.
    TabClosed,
    /// Any other hangup: the terminal went too, or the system or login session was stopping.
    #[strum(serialize = "hangup")]
    HungUp,
    /// A terminate signal reached the session process.
    Terminated,
    /// The client exited non-zero or by a signal, with no hangup.
    Crashed,
    /// TJ ended it because its work finished.
    Finished,
    /// The client never started.
    NotStarted,
}

/// A launcher named an ending TJ doesn't record.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "`{name}` is not a launch ending: expected {expected}",
    name = .0,
    expected = <Cause as strum::VariantNames>::VARIANTS.join(", ")
)]
pub struct UnknownName(pub String);

impl Cause {
    /// The cause with this name. Looked up in `strum`'s list, because its `EnumString` would add
    /// a public `FromStr` and `TryFrom<&str>` that no caller needs.
    fn named(name: &str) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|cause| <&str>::from(cause) == name)
    }
}

impl Ending {
    /// The name every launcher recorded before endings were recorded.
    const CLOSED: &str = "closed";

    /// Accept the name a launcher gives. `closed`, which launchers started before endings were
    /// recorded still send, is [`Ending::Unrecorded`]; any other unknown name is refused.
    pub fn parse(name: &str) -> Result<Self, UnknownName> {
        match Cause::named(name) {
            Some(cause) => Ok(Self::Recorded(cause)),
            None if name == Self::CLOSED => Ok(Self::Unrecorded(name.to_owned())),
            None => Err(UnknownName(name.to_owned())),
        }
    }

    /// Read a stored name. An ended launch is never written again, so a name this build doesn't
    /// know is kept as [`Ending::Unrecorded`].
    pub(crate) fn read(name: &str) -> Self {
        Cause::named(name).map_or_else(|| Self::Unrecorded(name.to_owned()), Self::Recorded)
    }

    /// The recorded name.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Recorded(cause) => cause.into(),
            Self::Unrecorded(name) => name,
        }
    }

    /// The tab this ending leaves, or `None` for a client that never started, whose launch leaves
    /// the tab to the launch before it. A launch unended when endings began to be recorded
    /// belongs to the cutover: its old launcher can't tell a close from a stop, so however it ends,
    /// its tab stopped while open.
    pub(super) fn tab(&self, cutover: bool) -> Option<Tab> {
        Some(match self {
            Self::Recorded(Cause::NotStarted) => return None,
            _ if cutover => Tab::Stopped(Stop::Cutover),
            Self::Recorded(Cause::Quit | Cause::TabClosed) => Tab::Closed(Closer::You),
            Self::Recorded(Cause::Finished) => Tab::Closed(Closer::Tj),
            Self::Recorded(Cause::HungUp) => Tab::Stopped(Stop::HungUp),
            Self::Recorded(Cause::Terminated) => Tab::Stopped(Stop::Terminated),
            Self::Recorded(Cause::Crashed) => Tab::Stopped(Stop::Crashed),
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
    /// Stopped while it was open: nobody closed it, so `tj recover --open` reopens it.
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
        assert_eq!(Ending::read("hangup"), Ending::Recorded(Cause::HungUp));
    }

    #[test]
    fn every_cause_is_parsed_and_read_back_from_its_own_name() {
        for &cause in Cause::VARIANTS {
            let ending = Ending::Recorded(cause);
            assert_eq!(Ending::parse(ending.as_str()), Ok(ending.clone()));
            assert_eq!(Ending::read(ending.as_str()), ending);
        }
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
        assert_eq!(Ending::Recorded(Cause::NotStarted).tab(true), None);
    }
}
