//! GNOME's own hold on suspend. Its power daemon suspends an idle computer unless its session
//! manager lists an inhibitor, and never asks logind, whose `idle` lock covers other desktops.

// WORKAROUND(keepawake 0.6.1, https://github.com/segevfiner/keepawake-rs): it asks GNOME only by
// keeping the screen on too. Remove this module and `zbus` once it can hold off suspend alone.

use std::time::Duration;

use zbus::{blocking::connection, proxy};

/// How long GNOME gets to answer, so that one that hangs keeps no work from starting or ending.
pub(super) const ANSWER: Duration = Duration::from_secs(2);

/// GNOME's flag for an inhibitor of suspend, which lets the screen still turn off.
const SUSPEND: u32 = 4;

#[proxy(
    interface = "org.gnome.SessionManager",
    default_service = "org.gnome.SessionManager",
    default_path = "/org/gnome/SessionManager",
    gen_async = false
)]
trait SessionManager {
    fn inhibit(&self, app: &str, window: u32, reason: &str, flags: u32) -> zbus::Result<u32>;

    fn uninhibit(&self, cookie: u32) -> zbus::Result<()>;
}

/// GNOME kept from suspending until this is dropped. It also ends with this process, whose
/// connection GNOME watches.
pub struct Suspend {
    manager: SessionManagerProxy<'static>,
    cookie: u32,
}

impl Suspend {
    /// Fails where no GNOME session runs.
    pub(super) fn inhibit(reason: &str) -> zbus::Result<Self> {
        let connection = connection::Builder::session()?
            .method_timeout(ANSWER)
            .build()?;
        let manager = SessionManagerProxy::new(&connection)?;
        let cookie = manager.inhibit("io.github.tjentic.tj", 0, reason, SUSPEND)?;
        Ok(Self { manager, cookie })
    }
}

impl Drop for Suspend {
    fn drop(&mut self) {
        // A failure means that GNOME, and its inhibitor, are gone.
        let _ = self.manager.uninhibit(self.cookie);
    }
}
