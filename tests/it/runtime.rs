//! The background runtime, its socket, lock and lifecycle, against real runtime processes.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use tempfile::TempDir;

use super::Reaper;

/// Run `tj` with `arguments` against the scratch state folder `state`, with `environment` added.
fn tj(state: &Path, arguments: &[&str], environment: &[(&str, &Path)]) -> Command {
    let mut command = super::tj_at(state);
    command.args(arguments);
    for (name, value) in environment {
        command.env(name, value);
    }
    command
}

fn succeeded(output: &Output) -> bool {
    if !output.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    }
    output.status.success()
}

/// The runtimes that logged a start in `state`.
fn starts(state: &Path) -> usize {
    fs::read_to_string(state.join("store-runtime.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(" started on "))
        .count()
}

#[test]
fn two_sessions_starting_at_once_share_one_runtime() {
    let root = TempDir::new().unwrap();
    let _reaper = Reaper(root.path());
    let state = super::state(root.path());
    let runtime = root.path().join("run");
    fs::create_dir(&runtime).unwrap();

    let sessions: Vec<_> = (0..2)
        .map(|_| {
            tj(&state, &["ensure"], &[("XDG_RUNTIME_DIR", &runtime)])
                .spawn()
                .unwrap()
        })
        .collect();
    for session in sessions {
        assert!(succeeded(&session.wait_with_output().unwrap()));
    }

    // Each start that lost the lock exited before logging one.
    assert_eq!(starts(&state), 1);
}

#[test]
fn reading_ensure_s_output_to_its_end_does_not_wait_for_the_runtime_it_started() {
    let root = TempDir::new().unwrap();
    let _reaper = Reaper(root.path());
    let state = super::state(root.path());
    let runtime = root.path().join("run");
    fs::create_dir(&runtime).unwrap();

    let asked = std::time::Instant::now();
    // Piped, and read to their end: a runtime that inherited them would hold them open for its
    // 30-second grace (#391).
    let ensured = tj(&state, &["ensure"], &[("XDG_RUNTIME_DIR", &runtime)])
        .output()
        .unwrap();
    assert!(succeeded(&ensured));
    // The runtime stays for its 30-second grace.
    assert!(asked.elapsed() < std::time::Duration::from_secs(20));
    let log = fs::read_to_string(state.join("store-runtime.log")).unwrap();
    assert!(!log.contains(" exited"), "{log}");
}

/// On Windows a session that never lets go of its end keeps the pipe of a runtime that has gone.
#[cfg(windows)]
#[test]
fn a_new_runtime_answers_while_a_session_holds_the_pipe_of_the_one_before_it() {
    use tj::{
        domain::session::Wrapper,
        ipc::{
            link::{Connector, Link},
            runtime::Runtime,
        },
        processes::Table,
    };

    let root = TempDir::new().unwrap();
    let _reaper = Reaper(root.path());
    let state = super::state(root.path());
    let ensure = || {
        let ensured = tj(&state, &["ensure"], &[]).output().unwrap();
        assert!(succeeded(&ensured));
    };
    let tokio = super::tokio();
    let connect = || -> Link {
        // It only connects: a runtime this process started would have its folders, not the test's.
        let connector = Connector::new(
            Runtime::of(&state).endpoint().unwrap(),
            root.path().join("no-such-program"),
            Vec::new(),
            fs::canonicalize(&state).unwrap(),
        );
        tokio.block_on(connector.connect(None)).unwrap()
    };
    ensure();
    let first = connect();
    let ended = Wrapper::running(first.process(), &Table).unwrap().unwrap();
    Table.end_runtime(ended).unwrap();
    while ended.is_running(&Table).unwrap() {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    ensure();

    let second = connect();
    assert_ne!(second.process(), first.process());
    assert_eq!(starts(&state), 2);
}

#[cfg(unix)]
mod unix {
    use std::{
        ffi::OsString,
        os::unix::fs::{MetadataExt, PermissionsExt},
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };

    use newtype_uuid::{GenericUuid, TypedUuid};
    use tj::{
        domain::{
            message::{Body, Message, ports::Messages},
            session::Handle,
        },
        ipc::{
            endpoint::Endpoint,
            link::{ConnectError, Connector, Link},
        },
        sqlite::{Store, worker::Worker},
    };
    use tokio::time::timeout;
    use uuid::Uuid;

    use super::*;
    use crate::THREAD;

    /// A state folder, a runtime folder of its own, and connectors to its runtime.
    struct Rig {
        root: TempDir,
        endpoint: Endpoint,
    }

    impl Rig {
        fn new() -> Self {
            let root = TempDir::new().unwrap();
            fs::create_dir_all(super::super::state(root.path())).unwrap();
            fs::create_dir(root.path().join("run")).unwrap();
            let user = fs::metadata(root.path()).unwrap().uid();
            let state = fs::canonicalize(super::super::state(root.path())).unwrap();
            let endpoint = Endpoint::locate(
                Some(&root.path().join("run")),
                &std::env::temp_dir(),
                user,
                &state,
            )
            .unwrap();
            Self { root, endpoint }
        }

        /// A script that runs `program` with this rig's runtime and state folders and no client's
        /// markers, since the connector passes its own environment on. `exec` keeps the process
        /// and its program.
        fn wrapped(&self, program: &Path) -> PathBuf {
            let name = Uuid::new_v5(&Uuid::NAMESPACE_URL, program.as_os_str().as_encoded_bytes());
            let script = self.root.path().join(format!("start-{}", name.simple()));
            fs::write(
                &script,
                format!(
                    "#!/bin/sh\nunset {}\nXDG_RUNTIME_DIR='{}' XDG_STATE_HOME='{}' exec '{}' \"$@\"\n",
                    super::super::Caller::MARKERS.join(" "),
                    self.root.path().join("run").display(),
                    self.root.path().join("state").display(),
                    program.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            script
        }

        fn state(&self) -> PathBuf {
            fs::canonicalize(super::super::state(self.root.path())).unwrap()
        }

        /// Starts runtimes from `program` that exit after `grace` seconds without a session.
        fn connector_from(&self, program: &Path, grace: u64) -> Connector {
            let state = self.state();
            let arguments: Vec<OsString> =
                vec!["runtime".into(), "--grace".into(), grace.to_string().into()];
            Connector::new(
                self.endpoint.clone(),
                self.wrapped(program),
                arguments,
                state,
            )
        }

        fn connector(&self) -> Connector {
            self.connector_from(Path::new(env!("CARGO_BIN_EXE_tj")), 30)
        }

        fn worker(&self) -> Worker {
            Worker::spawn(Store::open(&self.state()).unwrap()).unwrap()
        }

        /// A copy of `tj` that the test can replace as an update does.
        fn installed(&self) -> PathBuf {
            let folder = self.root.path().join("installed");
            fs::create_dir_all(&folder).unwrap();
            let program = folder.join("tj");
            crate::copy_of_tj(&program);
            program
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            // The runtimes are detached, so end each one this test started.
            drop(Reaper(self.root.path()));
        }
    }

    fn tokio() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn session() -> Handle {
        Handle::parse(&format!("codex:{THREAD}")).unwrap()
    }

    fn message(n: u128, body: &str) -> Message {
        Message::new(
            TypedUuid::from_untyped_uuid(Uuid::from_u128(n)),
            session(),
            Body::new(body.to_owned()).unwrap(),
        )
    }

    fn kill(process: u32) {
        assert!(
            Command::new("kill")
                .arg("-9")
                .arg(process.to_string())
                .status()
                .unwrap()
                .success()
        );
    }

    /// Whether `process` runs. A runtime this test started and killed stays a zombie, its child,
    /// until the test exits, so a zombie counts as gone.
    fn alive(process: u32) -> bool {
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p"])
            .arg(process.to_string())
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&state.stdout);
        !state.trim().is_empty() && !state.trim_start().starts_with('Z')
    }

    fn gone_within(process: u32, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if !alive(process) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// The bodies the runtime delivers before it falls quiet, each acknowledged.
    async fn delivered(link: &mut Link) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Ok(Some(message)) = timeout(Duration::from_millis(500), link.message()).await {
            let message = message.unwrap();
            link.acknowledge(message.id()).await.unwrap();
            bodies.push(message.body().as_str().to_owned());
        }
        bodies
    }

    #[test]
    fn a_killed_runtime_leaves_its_socket_and_the_next_session_replaces_it() {
        let rig = Rig::new();
        let tokio = tokio();
        let first = tokio.block_on(rig.connector().connect(None)).unwrap();
        let killed = first.process();

        kill(killed);
        assert!(gone_within(killed, Duration::from_secs(5)));
        assert!(rig.endpoint.socket().as_path().exists());
        let second = tokio.block_on(rig.connector().connect(None)).unwrap();
        // A third session joins the live runtime rather than replacing its socket.
        let third = tokio.block_on(rig.connector().connect(None)).unwrap();

        assert_ne!(second.process(), killed);
        assert_eq!(third.process(), second.process());
        assert!(alive(second.process()));
    }

    #[test]
    fn without_a_runtime_folder_the_runtime_listens_in_a_private_temporary_one() {
        let root = TempDir::new().unwrap();
        let temp = crate::shallow_temp();
        let _reaper = Reaper(root.path());
        let state = super::super::state(root.path());
        let user = fs::metadata(root.path()).unwrap().uid();

        let ensured = tj(&state, &["ensure"], &[("TMPDIR", temp.path())])
            .env_remove("XDG_RUNTIME_DIR")
            .output()
            .unwrap();

        let folder = temp.path().join(format!("tjentic-{user}"));
        assert!(succeeded(&ensured));
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        let sockets = fs::read_dir(&folder)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".sock")
            })
            .count();
        assert_eq!(sockets, 1);
    }

    #[test]
    fn a_temporary_runtime_folder_others_can_open_is_refused_naming_it() {
        let root = TempDir::new().unwrap();
        let temp = crate::shallow_temp();
        let _reaper = Reaper(root.path());
        let user = fs::metadata(root.path()).unwrap().uid();
        let folder = temp.path().join(format!("tjentic-{user}"));
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

        let refused = tj(
            &super::super::state(root.path()),
            &["ensure"],
            &[("TMPDIR", temp.path())],
        )
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .unwrap();

        assert!(!refused.status.success());
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(error.contains(&folder.display().to_string()), "{error}");
        assert!(error.contains("chmod 700"), "{error}");
    }

    #[test]
    fn a_runtime_leaves_once_its_store_is_replaced() {
        use std::{io::Write, os::unix::net::UnixStream};

        let rig = Rig::new();
        let link = tokio().block_on(rig.connector().connect(None)).unwrap();
        // The poller opens the store after the runtime answers, and says this once it has. Opened
        // any later, it would be the new store, which nothing replaces.
        let polling = || {
            fs::read_to_string(rig.state().join("store-runtime.log"))
                .is_ok_and(|log| log.contains("Codex review notices stay pending"))
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !polling() {
            assert!(
                Instant::now() < deadline,
                "the poller never opened the store"
            );
            thread::sleep(Duration::from_millis(20));
        }
        crate::stores::outdate(&rig.state());
        Store::open(&rig.state()).unwrap();

        // A session of that build's own has it poll, and doesn't end it.
        let mut stream = UnixStream::connect(rig.endpoint.socket().as_path()).unwrap();
        stream
            .write_all(b"{\"hello\":{\"protocol\":2,\"build\":\"0.1.0\",\"session\":null}}\n")
            .unwrap();

        assert!(gone_within(link.process(), Duration::from_secs(10)));
    }

    #[test]
    fn a_runtime_that_fails_in_silence_is_not_given_an_earlier_one_s_reason() {
        use std::{fs::File, io::Write};

        let rig = Rig::new();
        let mut log = File::create(rig.state().join("store-runtime.log")).unwrap();
        for process in 1..100_000 {
            writeln!(log, "runtime {process} failed: long ago").unwrap();
        }
        let connector = Connector::new(
            rig.endpoint.clone(),
            PathBuf::from("/bin/sh"),
            vec!["-c".into(), "exit 3".into()],
            rig.state(),
        );

        let failed = tokio().block_on(connector.connect(None)).err().unwrap();

        assert!(failed.to_string().contains("exit status: 3"), "{failed}");
    }

    #[test]
    fn a_runtime_that_cannot_start_shows_its_own_error_in_the_terminal() {
        let rig = Rig::new();
        // Its lock can't be opened, which only a runtime does.
        let lock = rig.endpoint.lock();
        fs::create_dir_all(lock).unwrap();

        let refused = tj(
            &super::super::state(rig.root.path()),
            &["ensure"],
            &[("XDG_RUNTIME_DIR", &rig.root.path().join("run"))],
        )
        .output()
        .unwrap();

        assert!(!refused.status.success());
        let error = String::from_utf8_lossy(&refused.stderr);
        let log = fs::read_to_string(rig.state().join("store-runtime.log")).unwrap();
        let (_, reason) = log.lines().next().unwrap().split_once(" failed: ").unwrap();
        assert!(
            error.contains(&format!("runtime failed to start: {reason}")),
            "{error}\n{log}"
        );
    }

    #[test]
    fn replacing_the_program_retires_the_runtime_for_the_next_session() {
        let rig = Rig::new();
        let program = rig.installed();
        let tokio = tokio();
        let mut first = tokio
            .block_on(rig.connector_from(&program, 30).connect(None))
            .unwrap();
        let old = first.process();
        // The same file carries on.
        let same = tokio
            .block_on(rig.connector_from(&program, 30).connect(None))
            .unwrap();
        assert_eq!(same.process(), old);

        let next = program.with_extension("next");
        crate::copy_of_tj(&next);
        fs::rename(&next, &program).unwrap();
        let upgraded = tokio
            .block_on(rig.connector_from(&program, 30).connect(None))
            .unwrap();

        assert_ne!(upgraded.process(), old);
        assert!(gone_within(old, Duration::from_secs(5)));
        // The session already connected hears that the old runtime left.
        assert!(tokio.block_on(first.message()).is_none());
    }

    #[test]
    fn a_runtime_whose_install_was_removed_retires_for_a_session_of_another() {
        let rig = Rig::new();
        let program = rig.installed();
        let tokio = tokio();
        let old = tokio
            .block_on(rig.connector_from(&program, 30).connect(None))
            .unwrap()
            .process();

        fs::remove_file(&program).unwrap();
        let other = tokio.block_on(rig.connector().connect(None)).unwrap();

        assert_ne!(other.process(), old);
        assert!(gone_within(old, Duration::from_secs(5)));
    }

    #[test]
    fn a_replaced_runtime_retires_for_a_greeting_it_cannot_read() {
        use std::{
            io::{BufRead, BufReader, Write},
            os::unix::net::UnixStream,
        };

        let rig = Rig::new();
        let program = rig.installed();
        let tokio = tokio();
        let old = tokio
            .block_on(rig.connector_from(&program, 30).connect(None))
            .unwrap()
            .process();
        let next = program.with_extension("next");
        crate::copy_of_tj(&next);
        fs::rename(&next, &program).unwrap();

        // A later build might name a host this one doesn't know.
        let mut stream = UnixStream::connect(rig.endpoint.socket().as_path()).unwrap();
        stream
            .write_all(
                b"{\"hello\":{\"protocol\":2,\"build\":\"later\",\"session\":\"elsewhere:x\"}}\n",
            )
            .unwrap();
        let mut answer = String::new();
        BufReader::new(&stream).read_line(&mut answer).unwrap();

        assert_eq!(answer.trim(), "\"retiring\"");
        assert!(gone_within(old, Duration::from_secs(5)));
    }

    #[test]
    fn a_session_of_another_protocol_is_refused_and_starts_nothing() {
        use std::{
            io::{BufRead, BufReader, Write},
            os::unix::net::UnixListener,
        };

        let rig = Rig::new();
        let socket = UnixListener::bind(rig.endpoint.socket().as_path()).unwrap();
        let fake = thread::spawn(move || {
            let (stream, _) = socket.accept().unwrap();
            let mut hello = String::new();
            BufReader::new(&stream).read_line(&mut hello).unwrap();
            writeln!(
                &stream,
                r#"{{"hello":{{"protocol":99,"build":"9.9.9","process":1}}}}"#
            )
            .unwrap();
        });

        let Err(refused) = tokio().block_on(rig.connector().connect(None)) else {
            panic!("connected to a runtime of protocol 99");
        };

        fake.join().unwrap();
        assert!(matches!(
            refused,
            ConnectError::Protocol {
                ours: 2,
                theirs: 99
            }
        ));
        assert!(refused.to_string().contains("restart for updates"));
        assert_eq!(starts(&rig.state()), 0);
    }

    #[test]
    fn with_no_session_and_no_wait_the_runtime_exits_after_its_grace() {
        let rig = Rig::new();
        let tokio = tokio();
        let link = tokio
            .block_on(
                rig.connector_from(Path::new(env!("CARGO_BIN_EXE_tj")), 1)
                    .connect(None),
            )
            .unwrap();
        let process = link.process();
        thread::sleep(Duration::from_secs(2));
        assert!(alive(process), "it left while a session was connected");

        drop(link);

        assert!(gone_within(process, Duration::from_secs(5)));
        assert!(!rig.endpoint.socket().as_path().exists());
        let lock = fs::File::open(rig.endpoint.lock()).unwrap();
        assert!(lock.try_lock().is_ok());
    }

    #[test]
    fn a_runtime_whose_folder_is_removed_listens_again_and_keeps_its_sessions() {
        let rig = Rig::new();
        let tokio = tokio();
        let connector = rig.connector();
        let first = tokio.block_on(connector.connect(None)).unwrap().process();
        let socket = rig.endpoint.socket().as_path().to_path_buf();

        // As a login session's end removes the runtime folder.
        fs::remove_dir_all(socket.parent().unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !socket.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }

        assert!(socket.exists(), "the runtime never listened again");
        let next = tokio.block_on(connector.connect(None)).unwrap();
        assert_eq!(next.process(), first);
        kill(first);
    }

    #[test]
    fn a_runtime_whose_runtime_folder_is_gone_listens_in_the_temporary_one_and_records_it() {
        let rig = Rig::new();
        let tokio = tokio();
        let connector = rig.connector();
        let first = tokio.block_on(connector.connect(None)).unwrap().process();
        let user = fs::metadata(rig.root.path()).unwrap().uid();
        let moved = std::env::temp_dir()
            .join(format!("tjentic-{user}"))
            .join(rig.endpoint.socket().as_path().file_name().unwrap());

        // As a logout without lingering removes the whole runtime folder.
        fs::remove_dir_all(rig.root.path().join("run")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        // It listens there a moment before it records where.
        let mut recorded = String::new();
        while recorded != moved.to_str().unwrap() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
            recorded = fs::read_to_string(rig.endpoint.lock()).unwrap();
        }
        let next = tokio.block_on(connector.connect(None));
        kill(first);
        let _ = fs::remove_file(&moved);

        assert_eq!(recorded, moved.to_str().unwrap());
        // The session's own socket is gone, so it reaches the runtime where it recorded.
        assert_eq!(next.unwrap().process(), first);
    }

    #[test]
    fn a_runtime_whose_state_folder_is_made_again_leaves() {
        let rig = Rig::new();
        let tokio = tokio();
        let first = tokio
            .block_on(rig.connector().connect(None))
            .unwrap()
            .process();

        let state = rig.state();
        fs::rename(&state, state.with_file_name("state-before")).unwrap();
        // The runtime's poller may make it first, opening the store.
        fs::create_dir_all(&state).unwrap();

        assert!(gone_within(first, Duration::from_secs(5)));
    }

    #[test]
    fn a_runtime_whose_state_folder_is_removed_leaves_and_removes_its_socket() {
        let rig = Rig::new();
        let tokio = tokio();
        let first = tokio
            .block_on(rig.connector().connect(None))
            .unwrap()
            .process();

        // The poller's first round opens the store, which would make the folder again; the next
        // is 15 seconds on.
        thread::sleep(Duration::from_secs(3));
        let state = rig.state();
        fs::rename(&state, state.with_file_name("state-before")).unwrap();

        assert!(gone_within(first, Duration::from_secs(5)));
        assert!(!rig.endpoint.socket().as_path().exists());
    }

    #[test]
    fn sessions_whose_environments_name_different_runtime_folders_share_one_runtime() {
        let root = TempDir::new().unwrap();
        let _reaper = Reaper(root.path());
        let state = super::super::state(root.path());
        let (first, second) = (root.path().join("run-1"), root.path().join("run-2"));
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();

        let ensured = [&first, &second].map(|runtime| {
            tj(&state, &["ensure"], &[("XDG_RUNTIME_DIR", runtime)])
                .output()
                .unwrap()
        });

        assert!(ensured.iter().all(succeeded));
        assert_eq!(starts(&state), 1);
        assert!(!second.join("tjentic").read_dir().unwrap().any(|_| true));
    }

    // macOS refuses a file name that isn't Unicode.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_runtime_in_a_folder_that_is_not_unicode_is_found_from_another_runtime_folder() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let root = TempDir::new().unwrap();
        let _reaper = Reaper(root.path());
        let state = super::super::state(root.path());
        let first = root.path().join(OsStr::from_bytes(b"run-\xff"));
        let second = root.path().join("run-2");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();

        let ensured = [&first, &second].map(|runtime| {
            tj(&state, &["ensure"], &[("XDG_RUNTIME_DIR", runtime)])
                .output()
                .unwrap()
        });

        assert!(ensured.iter().all(succeeded));
        assert_eq!(starts(&state), 1);
    }

    #[test]
    fn a_session_that_leaves_at_once_restarts_the_grace() {
        let rig = Rig::new();
        let tokio = tokio();
        let connector = rig.connector_from(Path::new(env!("CARGO_BIN_EXE_tj")), 4);
        let process = tokio.block_on(connector.connect(None)).unwrap().process();

        thread::sleep(Duration::from_secs(2));
        drop(tokio.block_on(connector.connect(None)).unwrap());
        thread::sleep(Duration::from_secs(3));

        assert!(
            alive(process),
            "it left less than its grace after a session"
        );
        assert!(gone_within(process, Duration::from_secs(5)));
    }

    #[test]
    fn the_runtime_and_its_poller_run_beside_a_build_whose_store_is_workflows_sqlite3() {
        let rig = Rig::new();
        let tokio = tokio();
        // That build's runtime holds its own lock, and its poller its own.
        let theirs: Vec<fs::File> = ["runtime.lock", "pr-listener.lock"]
            .into_iter()
            .map(|name| {
                let file = fs::File::create(rig.state().join(name)).unwrap();
                file.lock().unwrap();
                file
            })
            .collect();

        let link = tokio.block_on(rig.connector().connect(None)).unwrap();

        let earlier = fs::File::create(rig.state().join("store-poller.lock")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while earlier.try_lock().is_ok() {
            earlier.unlock().unwrap();
            assert!(
                Instant::now() < deadline,
                "the runtime never took the poller's lock"
            );
            thread::sleep(Duration::from_millis(50));
        }
        kill(link.process());
        drop(theirs);
    }

    #[test]
    fn a_session_reconnecting_after_a_restart_gets_each_undelivered_message_once() {
        let rig = Rig::new();
        let tokio = tokio();
        let worker = rig.worker();
        tokio.block_on(async {
            worker.send(&message(1, "first")).await.unwrap();
            worker.send(&message(2, "second")).await.unwrap();
        });

        let mut link = tokio
            .block_on(rig.connector().connect(Some(session())))
            .unwrap();
        assert_eq!(tokio.block_on(delivered(&mut link)), ["first", "second"]);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !tokio
            .block_on(worker.pending(session()))
            .unwrap()
            .is_empty()
        {
            assert!(
                Instant::now() < deadline,
                "the receipts were never recorded"
            );
            thread::sleep(Duration::from_millis(20));
        }
        kill(link.process());
        tokio.block_on(worker.send(&message(3, "third"))).unwrap();

        let mut again = tokio
            .block_on(rig.connector().connect(Some(session())))
            .unwrap();

        assert_ne!(again.process(), link.process());
        assert_eq!(tokio.block_on(delivered(&mut again)), ["third"]);
    }

    /// A process that started a runtime waits for it once it exits, so a caller that lives as
    /// long as its session, such as `tj mcp`, leaves no zombie behind.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_runtime_that_exits_is_reaped_by_the_process_that_started_it() {
        let rig = Rig::new();
        // A "runtime" that exits at once, under a name no other test starts.
        let program = rig.root.path().join("exits-at-once");
        fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();

        let outcome = tokio().block_on(rig.connector_from(&program, 30).connect(None));

        assert!(
            matches!(outcome, Err(ConnectError::Timeout)),
            "{:?}",
            outcome.err()
        );
        let ours = std::process::id().to_string();
        let zombies = || {
            fs::read_dir("/proc")
                .unwrap()
                .filter_map(|entry| fs::read_to_string(entry.ok()?.path().join("stat")).ok())
                .filter(|stat| {
                    // `pid (comm) state ppid ...`
                    let Some((name, rest)) = stat.split_once(") ") else {
                        return false;
                    };
                    let mut fields = rest.split_whitespace();
                    name.ends_with("(exits-at-once")
                        && fields.next() == Some("Z")
                        && fields.next() == Some(ours.as_str())
                })
                .count()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while zombies() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(zombies(), 0);
    }
}
