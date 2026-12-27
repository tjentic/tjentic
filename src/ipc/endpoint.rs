//! Where the runtime listens and where the lock that lets only one run is.
//!
//! There is one runtime for each state folder, so each socket and lock name carries a key made
//! from the state folder's path: a scratch state folder gets a runtime of its own, never yours.

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use thiserror::Error;
use uuid::Uuid;

/// The longest socket path the platform takes, in bytes, counting the closing zero byte on Unix.
#[cfg(target_os = "linux")]
const LIMIT: usize = 108;
#[cfg(all(unix, not(target_os = "linux")))]
const LIMIT: usize = 104;
#[cfg(windows)]
const LIMIT: usize = 256;

/// The namespace of the key a state folder's runtime is named by. Builds whose store is
/// `workflows.sqlite3`, in the same state folder, name theirs in another namespace, so neither
/// build reaches the other's runtime, which serves another database.
const KEYS: Uuid = Uuid::from_u128(0x1595_43d8_f029_4632_93fe_a2d3_914f_b2b9);

/// A socket's path, short enough for the platform to bind: a file on Unix, `\\.\pipe\…` on
/// Windows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SocketPath(PathBuf);

/// The path is longer than the platform lets a socket have.
#[derive(Debug, Error)]
#[error("the socket path {} is longer than the {limit} bytes this platform allows", path.display())]
pub struct PathTooLong {
    /// The path refused.
    pub path: PathBuf,
    /// The platform's limit.
    pub limit: usize,
}

impl SocketPath {
    /// Check that the platform can bind `path`. Codex silently remaps a socket path that is too
    /// long, so TJ refuses one rather than hand it on.
    pub fn new(path: PathBuf) -> Result<Self, PathTooLong> {
        #[cfg(unix)]
        let length = path.as_os_str().len() + 1;
        #[cfg(windows)]
        let length = path.as_os_str().encode_wide().count();
        if length > LIMIT {
            return Err(PathTooLong { path, limit: LIMIT });
        }
        Ok(Self(path))
    }

    /// The path.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// The path as the runtime records it, which [`Endpoint::recorded`] reads back: its own
    /// bytes, because a Unix path needn't be Unicode.
    pub(super) fn as_bytes(&self) -> &[u8] {
        #[cfg(unix)]
        let bytes = self.0.as_os_str().as_bytes();
        // A pipe's name is a security identifier and a key, so these bytes are ASCII.
        #[cfg(windows)]
        let bytes = self.0.as_os_str().as_encoded_bytes();
        bytes
    }
}

/// The runtime's socket and its lock, for one state folder. The lock is in the state folder, so
/// one runtime runs for it whichever runtime folder each session's environment names, and the
/// runtime records its socket in the lock file for a session whose environment names another.
#[derive(Debug, Clone)]
pub struct Endpoint {
    socket: SocketPath,
    lock: PathBuf,
    /// The user the runtime must run as, and whose runtime folder a recorded socket must be in.
    #[cfg(unix)]
    user: u32,
    /// The security identifier of the user the runtime must run as, the only one its pipe admits.
    #[cfg(windows)]
    user: String,
}

/// The runtime's folder can't be used, or its socket path is too long.
#[derive(Debug, Error)]
pub enum LocateError {
    /// The socket path is longer than the platform allows.
    #[error(transparent)]
    PathTooLong(PathTooLong),
    /// The folder couldn't be created or read.
    #[error("cannot create the runtime's folder {}", path.display())]
    Create {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// Something other than a folder, such as a symbolic link, is where the folder goes.
    #[error("{} is not a folder; remove it and run tj again", path.display())]
    NotFolder {
        /// What is there.
        path: PathBuf,
    },
    /// The folder belongs to another user, who could put a socket of their own in it.
    #[error("the runtime's folder {} belongs to user {owner}, not you; remove it and run tj again", path.display())]
    Owner {
        /// The folder.
        path: PathBuf,
        /// Its owner's user number.
        owner: u32,
    },
    /// Others can open the folder, so they could reach the socket.
    #[error("others can open the runtime's folder {} (mode {mode:o}); run chmod 700 on it", path.display())]
    Open {
        /// The folder.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
}

impl Endpoint {
    /// The endpoint of the runtime for `state`, for the user numbered `user`. The folder is
    /// `$XDG_RUNTIME_DIR/tjentic`, or `tjentic-<user>` in the temporary folder where that variable
    /// is unset, as `tmux` does, or names no folder; `/tmp` stands in for a temporary folder that
    /// is relative, gone, too deep for a socket or not writable. Either is created for the user
    /// alone, and one that someone else owns or others can open is refused, because anyone can
    /// create a folder in `/tmp` first.
    #[cfg(unix)]
    pub fn locate(
        runtime: Option<&Path>,
        temp: &Path,
        user: u32,
        state: &Path,
    ) -> Result<Self, LocateError> {
        use std::os::unix::fs::MetadataExt;

        let key = Self::key(state);
        let name = format!("runtime-{key}.sock");
        let private = |temp: &Path| temp.join(format!("tjentic-{user}"));
        let tmp = private(Path::new("/tmp"));
        let folder = match runtime {
            // A runtime folder another user owns, as after `su` keeps the caller's environment,
            // counts as unset too.
            Some(runtime)
                if runtime.is_absolute()
                    && std::fs::metadata(runtime)
                        .is_ok_and(|folder| folder.is_dir() && folder.uid() == user) =>
            {
                runtime.join("tjentic")
            }
            // A temporary folder that is relative, gone or too deep for a socket falls back to
            // `/tmp`: a relative one would name another folder for the runtime, which runs in the
            // state folder, than for the session.
            _ if temp.is_absolute()
                && temp.is_dir()
                && SocketPath::new(private(temp).join(&name)).is_ok() =>
            {
                private(temp)
            }
            _ => tmp.clone(),
        };
        let socket = SocketPath::new(folder.join(&name)).map_err(LocateError::PathTooLong)?;
        let socket = match Self::prepare(&folder, user) {
            Ok(()) => socket,
            // A temporary folder this user can't write in, as another user's kept across `su`.
            Err(LocateError::Create { .. }) if folder == private(temp) && folder != tmp => {
                Self::prepare(&tmp, user)?;
                SocketPath::new(tmp.join(&name)).map_err(LocateError::PathTooLong)?
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            socket,
            lock: state.join("store-runtime.lock"),
            user,
        })
    }

    /// The endpoint of the runtime for `state`, for the user whose security identifier is
    /// `user`: the named pipe `\\.\pipe\tjentic-<user>-runtime-<key>`, with its lock in `state`.
    #[cfg(windows)]
    pub fn locate(user: &str, state: &Path) -> Result<Self, LocateError> {
        let key = Self::key(state);
        let socket = SocketPath::new(PathBuf::from(format!(
            r"\\.\pipe\tjentic-{user}-runtime-{key}"
        )))
        .map_err(LocateError::PathTooLong)?;
        Ok(Self {
            socket,
            lock: state.join("store-runtime.lock"),
            user: user.to_owned(),
        })
    }

    /// The security descriptor, in Windows' string format, of a pipe only this user can open.
    #[cfg(windows)]
    pub(super) fn private_pipe(&self) -> String {
        format!("D:P(A;;GA;;;{})", self.user)
    }

    /// One relay's private chat socket, sharing the runtime's protected directory or pipe prefix.
    pub(crate) fn chat(&self, launch: Uuid) -> Result<SocketPath, PathTooLong> {
        let key = Self::key(Path::new(&launch.to_string()));
        #[cfg(unix)]
        let address = self.socket.0.with_file_name(format!("chat-{key}.sock"));
        #[cfg(windows)]
        let address = PathBuf::from(format!(r"\\.\pipe\tjentic-{}-chat-{key}", self.user));
        SocketPath::new(address)
    }

    /// Where the runtime listens.
    pub fn socket(&self) -> &SocketPath {
        &self.socket
    }

    /// The file whose exclusive lock the one runtime holds.
    pub fn lock(&self) -> &Path {
        &self.lock
    }

    /// The file the runtime records its socket in: its lock file, or one beside it on Windows,
    /// where nothing else can read a locked file.
    pub(super) fn record(&self) -> PathBuf {
        if cfg!(windows) {
            self.lock.with_extension("pipe")
        } else {
            self.lock.clone()
        }
    }

    /// Another name for this endpoint's pipe, which no pipe has yet. A pipe's own name stays taken
    /// for as long as any session holds its end of one a runtime that has gone made.
    #[cfg(windows)]
    pub(super) fn fresh_socket(&self) -> SocketPath {
        let mut name = self.socket.0.clone().into_os_string();
        name.push(format!("-{}", Uuid::new_v4().simple()));
        SocketPath(PathBuf::from(name))
    }

    /// The socket the runtime recorded, when it is another than this endpoint's: that runtime was
    /// started by a session whose environment names another runtime folder, or on Windows while
    /// sessions still held the pipe of the one before it.
    pub fn recorded(&self) -> Option<SocketPath> {
        let bytes = std::fs::read(self.record()).ok()?;
        let bytes = bytes.trim_ascii();
        if bytes.is_empty() {
            return None;
        }
        #[cfg(unix)]
        let path = std::ffi::OsStr::from_bytes(bytes);
        #[cfg(windows)]
        let path = std::str::from_utf8(bytes).ok()?;
        let recorded = SocketPath::new(PathBuf::from(path)).ok()?;
        // Its name carries the state folder's key, so a record copied from another state folder,
        // which names that folder's runtime, is ignored.
        #[cfg(unix)]
        let same_key = recorded.as_path().file_name() == self.socket.as_path().file_name();
        #[cfg(windows)]
        let same_key = path.starts_with(self.socket.as_path().to_str()?);
        // Named pipes have no folder to check; a session checks who runs whatever answers.
        #[cfg(unix)]
        let private = self.in_private_folder(&recorded);
        #[cfg(windows)]
        let private = true;
        (recorded != self.socket && same_key && private).then_some(recorded)
    }

    /// Whether a recorded socket is in a runtime folder that passes the check this endpoint's
    /// own folder passed: a folder in the temporary folder can be removed and remade by someone
    /// else after the runtime that recorded it has gone.
    #[cfg(unix)]
    fn in_private_folder(&self, socket: &SocketPath) -> bool {
        use std::os::unix::fs::MetadataExt;

        socket.as_path().parent().is_some_and(|folder| {
            std::fs::symlink_metadata(folder).is_ok_and(|found| {
                found.is_dir() && Self::check(folder, found.uid(), found.mode(), self.user).is_ok()
            })
        })
    }

    /// Whether `peer`, the process at the other end of a socket, runs as this endpoint's user:
    /// another user could make the pipe name first on Windows.
    #[cfg(unix)]
    pub(super) fn serves(&self, peer: interprocess::local_socket::PeerCreds) -> bool {
        peer.euid() == Some(self.user)
    }

    /// Whether `peer`, the process at the other end of a socket, runs as this endpoint's user:
    /// another user could make the pipe name first on Windows.
    #[cfg(windows)]
    pub(super) fn serves(&self, peer: interprocess::local_socket::PeerCreds) -> bool {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

        let Some(pid) = peer.pid().map(Pid::from_u32) else {
            return false;
        };
        let Ok(mut system) = System::new() else {
            return false;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing().with_user(UpdateKind::Always),
        );
        // A process this user can't read the owner of runs as someone else.
        system
            .process(pid)
            .and_then(sysinfo::Process::user_id)
            .is_some_and(|owner| owner.to_string() == self.user)
    }

    /// The key naming the runtime for `state`: stable across builds of this store, so each of
    /// them finds the same runtime. It also names the state folder's plugin copies in a Codex
    /// profile that other state folders share.
    pub fn key(state: &Path) -> String {
        let id = Uuid::new_v5(&KEYS, state.to_string_lossy().as_bytes());
        id.simple().to_string()[..16].to_owned()
    }

    /// Create `folder` for `user` alone, or accept it if it exists as such.
    #[cfg(unix)]
    fn prepare(folder: &Path, user: u32) -> Result<(), LocateError> {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};

        match std::fs::DirBuilder::new().mode(0o700).create(folder) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(LocateError::Create {
                    path: folder.to_path_buf(),
                    source: error,
                });
            }
            _ => {}
        }
        let found = std::fs::symlink_metadata(folder).map_err(|source| LocateError::Create {
            path: folder.to_path_buf(),
            source,
        })?;
        if !found.is_dir() {
            return Err(LocateError::NotFolder {
                path: folder.to_path_buf(),
            });
        }
        Self::check(folder, found.uid(), found.mode(), user)
    }

    /// Refuse a folder that `user` doesn't own, or that others can open.
    #[cfg(unix)]
    fn check(folder: &Path, owner: u32, mode: u32, user: u32) -> Result<(), LocateError> {
        if owner != user {
            return Err(LocateError::Owner {
                path: folder.to_owned(),
                owner,
            });
        }
        if mode & 0o077 != 0 {
            return Err(LocateError::Open {
                path: folder.to_owned(),
                mode: mode & 0o7777,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_at_the_limit_is_refused_and_one_under_it_is_kept() {
        #[cfg(unix)]
        let (fits, long) = ("/".repeat(LIMIT - 1), "/".repeat(LIMIT));
        #[cfg(windows)]
        let (fits, long) = ("p".repeat(LIMIT), "p".repeat(LIMIT + 1));

        assert!(SocketPath::new(PathBuf::from(fits)).is_ok());
        let refused = SocketPath::new(PathBuf::from(&long)).unwrap_err();
        assert_eq!(refused.path, PathBuf::from(long));
        assert_eq!(refused.limit, LIMIT);
    }

    #[test]
    fn each_state_folder_has_its_own_key_and_keeps_it() {
        let first = Endpoint::key(Path::new("/home/someone/.local/state/tjentic"));
        let scratch = Endpoint::key(Path::new("/tmp/scratch/tjentic"));

        assert_ne!(first, scratch);
        assert_eq!(first.len(), 16);
        // Another build of this store must find the same runtime, so the key never changes,
        // and a build whose store is `workflows.sqlite3`, whose key was this, must not.
        assert_eq!(first, "ca15c74f8ff15a42");
        assert_ne!(first, "5b0a9c6b20ed532c");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_another_user_owns_is_refused_naming_it() {
        let refused =
            Endpoint::check(Path::new("/tmp/tjentic-1000"), 0, 0o40700, 1000).unwrap_err();

        assert!(matches!(refused, LocateError::Owner { owner: 0, .. }));
        assert!(refused.to_string().contains("/tmp/tjentic-1000"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_others_can_open_is_refused_and_a_private_one_kept() {
        let refused =
            Endpoint::check(Path::new("/tmp/tjentic-1000"), 1000, 0o40755, 1000).unwrap_err();

        assert!(matches!(refused, LocateError::Open { mode: 0o755, .. }));
        assert!(Endpoint::check(Path::new("/tmp/tjentic-1000"), 1000, 0o40700, 1000).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_runtime_folder_that_does_not_exist_counts_as_unset() {
        let root = tempfile::tempdir().unwrap();
        let user = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(root.path()).unwrap());

        let endpoint = Endpoint::locate(
            Some(&root.path().join("gone")),
            root.path(),
            user,
            Path::new("/state"),
        )
        .unwrap();

        let folder = root.path().join(format!("tjentic-{user}"));
        assert_eq!(endpoint.socket().as_path().parent(), Some(folder.as_path()));
        assert!(!root.path().join("gone").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_recorded_socket_is_tried_only_from_a_private_folder() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let root = tempfile::tempdir().unwrap();
        let user = std::fs::metadata(root.path()).unwrap().uid();
        let state = root.path().join("state");
        let (own, other) = (root.path().join("own"), root.path().join("other"));
        for folder in [&state, &own, &other] {
            std::fs::create_dir(folder).unwrap();
        }
        let endpoint = Endpoint::locate(Some(&own), root.path(), user, &state).unwrap();
        let name = endpoint.socket().as_path().file_name().unwrap();
        let recorded = other.join("tjentic").join(name);
        std::fs::create_dir(recorded.parent().unwrap()).unwrap();
        std::fs::write(endpoint.lock(), recorded.to_str().unwrap()).unwrap();

        let folder = recorded.parent().unwrap();
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(endpoint.recorded(), None);
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(endpoint.recorded().unwrap().as_path(), recorded);
    }

    #[cfg(unix)]
    #[test]
    fn a_recorded_socket_of_another_state_folder_is_ignored() {
        use std::os::unix::fs::MetadataExt;

        let root = tempfile::tempdir().unwrap();
        let user = std::fs::metadata(root.path()).unwrap().uid();
        let (state, copied) = (root.path().join("state"), root.path().join("copied"));
        let own = root.path().join("own");
        for folder in [&state, &copied, &own] {
            std::fs::create_dir(folder).unwrap();
        }
        let original = Endpoint::locate(Some(&own), root.path(), user, &state).unwrap();
        let scratch = Endpoint::locate(None, root.path(), user, &copied).unwrap();
        // A state folder copied while its runtime ran carries that runtime's record.
        std::fs::write(
            scratch.lock(),
            original.socket().as_path().to_str().unwrap(),
        )
        .unwrap();

        assert_eq!(scratch.recorded(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_runtime_folder_another_user_owns_counts_as_unset() {
        let temp = tempfile::tempdir().unwrap();
        let user = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(temp.path()).unwrap());
        // `/` belongs to root, so this holds for any other user.
        if user == 0 {
            return;
        }

        let endpoint =
            Endpoint::locate(Some(Path::new("/")), temp.path(), user, Path::new("/state")).unwrap();

        assert_eq!(
            endpoint.socket().as_path().parent(),
            Some(temp.path().join(format!("tjentic-{user}")).as_path())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_folder_this_user_cannot_write_in_falls_back_to_tmp() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let root = tempfile::tempdir().unwrap();
        let user = std::fs::metadata(root.path()).unwrap().uid();
        // Root writes anywhere, so this holds for any other user.
        if user == 0 {
            return;
        }
        let closed = root.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o500)).unwrap();

        let endpoint = Endpoint::locate(None, &closed, user, Path::new("/state"));
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            endpoint.unwrap().socket().as_path().parent(),
            Some(Path::new("/tmp").join(format!("tjentic-{user}")).as_path())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_temporary_folder_that_is_gone_or_too_deep_falls_back_to_tmp() {
        let root = tempfile::tempdir().unwrap();
        let user = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(root.path()).unwrap());
        let deep = root.path().join("d".repeat(LIMIT));
        std::fs::create_dir(&deep).unwrap();
        let expected = Path::new("/tmp").join(format!("tjentic-{user}"));

        for temp in [root.path().join("gone"), deep] {
            let endpoint = Endpoint::locate(None, &temp, user, Path::new("/state")).unwrap();

            assert_eq!(
                endpoint.socket().as_path().parent(),
                Some(expected.as_path())
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_runtime_folder_too_deep_for_a_socket_is_refused_before_anything_is_created() {
        let root = tempfile::tempdir().unwrap();
        let deep = root.path().join("d".repeat(LIMIT));
        std::fs::create_dir(&deep).unwrap();

        let user = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(root.path()).unwrap());

        let refused = Endpoint::locate(Some(&deep), root.path(), user, Path::new("/state"));

        assert!(matches!(refused, Err(LocateError::PathTooLong(_))));
        assert!(!deep.join("tjentic").exists());
    }
}
