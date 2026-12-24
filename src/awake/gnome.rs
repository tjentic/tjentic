//! GNOME's own hold on suspend. Its power daemon suspends an idle computer unless its session
//! manager lists an inhibitor, and never asks logind, whose `idle` lock covers other desktops.

// WORKAROUND(keepawake 0.6.1, https://github.com/segevfiner/keepawake-rs): it asks GNOME only by
// keeping the screen on too. Remove this module and `zbus` once it can hold off suspend alone.

use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use zbus::{blocking::Connection, proxy};

/// How long work waits for GNOME as it starts and ends.
const ANSWER: Duration = Duration::from_secs(2);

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

/// GNOME kept from suspending until this is dropped, by a thread of its own, so that one that
/// hangs holds up nothing else. The hold also ends with this process, whose connection GNOME
/// watches.
pub struct Suspend {
    /// Dropped to end the hold.
    release: Option<Sender<()>>,
    /// Answers once GNOME holds, and closes when the thread has ended.
    held: Receiver<()>,
}

impl Suspend {
    /// Ask GNOME, whose answer counts whenever it comes. Without a GNOME session nothing is held.
    pub(super) fn ask(reason: &'static str) -> Self {
        let (release, released) = mpsc::channel();
        let (answer, held) = mpsc::channel();
        thread::spawn(move || {
            let Ok((manager, cookie)) = Self::inhibit(reason) else {
                return;
            };
            // Whoever asked may be gone, which `released` then says.
            let _ = answer.send(());
            let _ = released.recv();
            // A failure means that GNOME, and its inhibitor, are gone.
            let _ = manager.uninhibit(cookie);
        });
        Self {
            release: Some(release),
            held,
        }
    }

    fn inhibit(reason: &str) -> zbus::Result<(SessionManagerProxy<'static>, u32)> {
        let manager = SessionManagerProxy::new(&Connection::session()?)?;
        let cookie = manager.inhibit("io.github.tjentic.tj", 0, reason, SUSPEND)?;
        Ok((manager, cookie))
    }

    /// Wait for GNOME to hold, for as long as [`ANSWER`], and say whether it does.
    pub(super) fn is_held(&self) -> bool {
        self.held.recv_timeout(ANSWER).is_ok()
    }
}

impl Drop for Suspend {
    fn drop(&mut self) {
        drop(self.release.take());
        // Until the thread has let go, or GNOME takes too long to.
        while self.held.recv_timeout(ANSWER).is_ok() {}
    }
}
