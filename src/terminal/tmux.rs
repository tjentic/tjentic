//! Opens handoffs in tmux windows and manages their titles through the session's tmux server.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};
#[cfg(unix)]
use std::{
    fs, io,
    os::unix::{fs::MetadataExt as _, net::UnixStream},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};

#[cfg(unix)]
use thiserror::Error;
use uuid::Uuid;

use super::{Called, Renames, TIMEOUT, Tab, Terminal};
#[cfg(unix)]
use crate::folders::PathExt as _;
use crate::{command::Group, processes::Ancestor};

/// tmux, whose windows are its tabs, for a command that runs in one of its panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tmux {
    pane: OsString,
}

impl Tmux {
    /// tmux, when the pane of the `TMUX_PANE` that `variable` reads runs one of `ancestors`.
    /// The `tmux` command reads that variable and `TMUX` itself, for the server to ask and the
    /// window the new one follows, so it is given the `TMUX` that `variable` reads.
    pub fn detect(
        variable: impl Fn(&str) -> Option<OsString>,
        ancestors: &[Ancestor],
    ) -> Option<Self> {
        let server = variable("TMUX").filter(|server| !server.is_empty())?;
        let pane = variable("TMUX_PANE")?;
        let mut command = Command::new("tmux");
        command
            .args(["display-message", "-p", "-t"])
            .arg(&pane)
            .arg("#{pane_pid}")
            .env("TMUX", server)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let output = Group::new(command)
            .spawn()
            .ok()?
            .output_until(TIMEOUT, &AtomicBool::new(false))
            .ok()??;
        let shell: u32 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .ok()?;
        ancestors
            .iter()
            .any(|ancestor| ancestor.pid == shell)
            .then_some(Self { pane })
    }

    /// `title` as a word tmux takes as it is: it expands `#` in a name, `#(...)` by running it,
    /// and ends a command at a word's last `;`.
    pub(super) fn word(title: &str) -> String {
        let mut title = title.replace('#', "##");
        if title.ends_with(';') {
            title.insert(title.len() - 1, '\\');
        }
        title
    }
}

impl Terminal for Tmux {
    fn name(&self) -> &'static str {
        "tmux"
    }

    fn command(&self, tab: Tab<'_>) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = vec![
            "new-window".into(),
            "-a".into(),
            "-n".into(),
            Self::word(tab.title).into(),
        ];
        arguments.extend(tab.script.words());
        ("tmux".into(), arguments)
    }
}

impl Renames for Tmux {
    fn asks(&self) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = ["display-message", "-p", "-t"].map(Into::into).into();
        arguments.extend([
            self.pane.clone(),
            "#{automatic-rename} #{window_name}".into(),
        ]);
        ("tmux".into(), arguments)
    }

    fn read(&self, said: &str) -> Option<Called> {
        let (automatic, name) = said.lines().next()?.split_once(' ')?;
        Some(Called {
            name: name.to_owned(),
            given: automatic != "1",
            // The window takes its name from the command, not from what the client says.
            window: None,
        })
    }

    fn renames(&self, name: &str) -> (OsString, Vec<OsString>) {
        let arguments = vec![
            "rename-window".into(),
            "-t".into(),
            self.pane.clone(),
            // A name may start with `-`.
            "--".into(),
            Self::word(name).into(),
        ];
        ("tmux".into(), arguments)
    }

    fn releases(&self) -> (OsString, Vec<OsString>) {
        let mut arguments: Vec<OsString> = ["set-option", "-w", "-u", "-t"].map(Into::into).into();
        arguments.extend([self.pane.clone(), "automatic-rename".into()]);
        ("tmux".into(), arguments)
    }
}

/// How often a session's `tj` looks whether its tmux folder is still there.
#[cfg(unix)]
const KEPT_EVERY: Duration = Duration::from_millis(250);

/// The folder that holds the sockets of one session's own tmux servers, which TJ gives its client
/// in [`Self::VARIABLE`]. Without it, a client that isn't told of the user's server finds it by
/// itself. One that sessions shared would give every window its first session's ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFolder(PathBuf);

/// The folder of a session's tmux servers couldn't be created.
#[cfg(unix)]
#[derive(Debug, Error)]
#[error("cannot create {} for the session's tmux", .path.display())]
pub struct ServerFolderError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

impl ServerFolder {
    /// The variable in which tmux takes the folder of its sockets. It goes back to `/tmp`, where
    /// the user's server is, when the folder is missing.
    pub(crate) const VARIABLE: &str = "TMUX_TMPDIR";

    /// How many of an ID's hexadecimal digits name a folder: tmux refuses a socket whose path is
    /// over 107 characters.
    const DIGITS: usize = 12;

    /// The folder that [`Self::VARIABLE`] names for this process, when TJ, whose state folder is
    /// `state`, made it for a session: this process then runs under that session's client, or in
    /// a tmux of its agent's. TJ makes none on Windows.
    pub fn of_this_process(state: &Path) -> Option<Self> {
        Self::named(Path::new(&std::env::var_os(Self::VARIABLE)?), state)
    }

    /// The folder `path`, when TJ, whose state folder is `state`, made it for a session.
    fn named(path: &Path, state: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let folder = path.parent()?;
        let digits = if folder == state.join("tmux") {
            name
        } else {
            name.strip_prefix("tmux-")
                .filter(|_| folder.file_name().is_some_and(|name| name == "tjentic"))?
        };
        (digits.len() == Self::DIGITS && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .then(|| Self(path.to_owned()))
    }

    /// Whether it is the folder of the session that TJ named one for by `id`: the conversation or
    /// the launch the session started with.
    pub fn is_of(&self, id: Uuid) -> bool {
        let name = self.0.file_name().unwrap_or_default().to_string_lossy();
        name.ends_with(&Self::digits(id))
    }

    /// The digits of `id` that name a folder. The last ones are random in every ID, while a Codex
    /// thread's first ones are the time.
    fn digits(id: Uuid) -> String {
        let id = id.simple().to_string();
        id[id.len() - Self::DIGITS..].to_owned()
    }
}

#[cfg(unix)]
impl ServerFolder {
    /// Create the folder of the session `id`, the same each time, in `runtime`, the user's
    /// folder for running programs, or in TJ's `state` folder where that is no use.
    pub(crate) fn create(
        id: Uuid,
        runtime: Option<&Path>,
        state: &Path,
    ) -> Result<Self, ServerFolderError> {
        let name = Self::digits(id);
        // One that another user owns, as after `sudo -E` keeps the caller's variables, is no use.
        let is_own = |folder: &&Path| {
            fs::metadata(folder).is_ok_and(|found| {
                found.is_dir() && found.uid() == nix::unistd::Uid::effective().as_raw()
            })
        };
        if let Some(runtime) = runtime.filter(|folder| folder.is_absolute()).filter(is_own) {
            let path = runtime.join("tjentic").join(format!("tmux-{name}"));
            if path.create_private().is_ok() {
                return Ok(Self(path));
            }
        }
        let path = state.join("tmux").join(name);
        match path.create_private() {
            Ok(()) => Ok(Self(path)),
            Err(source) => Err(ServerFolderError { path, source }),
        }
    }

    /// Its path.
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Make the folder again whenever it goes, until `ended` hears that the client has ended or
    /// that nobody will say: tmux would go to the user's server without it.
    pub(crate) fn keep(&self, ended: &Receiver<()>) {
        while ended.recv_timeout(KEPT_EVERY) == Err(RecvTimeoutError::Timeout) {
            if !self.0.is_dir() {
                // Tried again next time.
                let _ = self.0.create_private();
            }
        }
    }

    /// Remove the folder, unless a server the session left running still listens in it.
    pub(crate) fn remove_unused(&self) -> io::Result<()> {
        for user in fs::read_dir(&self.0)? {
            let user = user?.path();
            for socket in fs::read_dir(&user)? {
                let socket = socket?.path();
                match UnixStream::connect(&socket) {
                    Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        fs::remove_file(socket)?;
                    }
                    _ => return Ok(()),
                }
            }
            fs::remove_dir(user)?;
        }
        fs::remove_dir(&self.0)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{os::unix::net::UnixListener, sync::mpsc, time::Instant};

    use super::{super::script::Script, *};

    #[test]
    fn a_session_s_server_folder_is_its_own_and_stays_while_a_server_listens_in_it() {
        // macOS's own temporary folder is too long for a socket's path.
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let (runtime, state) = (root.path().join("run"), root.path().join("state"));
        fs::create_dir(&runtime).unwrap();
        let id: Uuid = "019a0000-0000-7000-8000-000000000001".parse().unwrap();
        let next: Uuid = "019a0000-0000-7000-8000-000000000002".parse().unwrap();
        let create = |id, runtime| ServerFolder::create(id, runtime, &state).unwrap();

        let folder = create(id, Some(&runtime));

        assert!(folder.path().starts_with(&runtime) && folder.path().is_dir());
        assert_eq!(create(id, Some(&runtime)), folder);
        assert_ne!(create(next, Some(&runtime)), folder);
        let gone = root.path().join("gone");
        for unusable in [None, Some(Path::new("run")), Some(&*gone)] {
            assert!(create(id, unusable).path().starts_with(&state));
        }
        for made in [create(id, Some(&runtime)), create(id, None)] {
            let named = ServerFolder::named(made.path(), &state).unwrap();
            assert!(named.is_of(id) && !named.is_of(next));
        }
        for other in ["/tmp", "/tmp/tmux-019a00000001", "/run/tjentic/tmux-mine"] {
            assert_eq!(ServerFolder::named(Path::new(other), &state), None);
        }

        let sockets = folder.path().join("tmux-1");
        fs::create_dir(&sockets).unwrap();
        let server = UnixListener::bind(sockets.join("default")).unwrap();
        folder.remove_unused().unwrap();
        assert!(sockets.join("default").exists());
        drop(server);
        folder.remove_unused().unwrap();
        assert!(!folder.path().exists());
    }

    #[test]
    fn a_session_s_server_folder_comes_back_while_its_client_runs() {
        let root = tempfile::tempdir().unwrap();
        let id: Uuid = "019a0000-0000-7000-8000-000000000001".parse().unwrap();
        let folder = ServerFolder::create(id, None, root.path()).unwrap();
        let (running, ended) = mpsc::channel();

        std::thread::scope(|scope| {
            let kept = &folder;
            scope.spawn(move || kept.keep(&ended));
            fs::remove_dir(folder.path()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !folder.path().is_dir() {
                assert!(Instant::now() < deadline, "it never came back");
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(running);
        });
    }

    #[test]
    fn a_title_reaches_tmux_with_nothing_for_it_to_run_or_end_at() {
        let script = Script::at("/s x/id.command".into());
        let title = |title| {
            let (_, arguments) = Tmux { pane: "%1".into() }.command(Tab {
                title,
                script: &script,
            });
            arguments[3].clone()
        };

        assert_eq!(title("Fix #(touch /tmp/x)"), "Fix ##(touch /tmp/x)");
        assert_eq!(title("Fix; it;"), r"Fix; it\;");
    }
    #[test]
    fn its_own_window_is_renamed_with_its_items_as_they_are() {
        let tmux = Tmux { pane: "%1".into() };

        assert_eq!(
            tmux.renames("#620 Fix").1,
            ["rename-window", "-t", "%1", "--", "##620 Fix"].map(OsString::from)
        );
        let called = |name: &str, given| {
            let (name, window) = (name.to_owned(), None);
            Some(Called {
                name,
                given,
                window,
            })
        };
        assert_eq!(tmux.read("0 #620 Fix\n"), called("#620 Fix", true));
        assert_eq!(tmux.read("1 bash\n"), called("bash", false));
    }
}
