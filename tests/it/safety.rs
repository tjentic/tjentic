//! What an agent can do to other sessions: `tj claude` in a real tmux, with a stand-in `claude`
//! that runs what the case has its agent run.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use tempfile::TempDir;
use tj::{
    domain::{
        client::Client,
        session::{Caller, Handle},
    },
    sqlite::Store,
};
use uuid::Uuid;

use super::{
    Reaper,
    claude::{Rig, eventually},
    scratch, state,
};

/// How long a `tj` that would end at a signal has to, before it counts as still running.
const ENDS_WITHIN: Duration = Duration::from_secs(1);

/// The stand-in `claude`: it runs each script `N.sh` that appears in the session's folder, as
/// Claude runs its agent's commands, one after another, and writes what one said to `N.out`.
const STAND_IN: &str = r#"#!/bin/sh
# Asked for its usage, which it doesn't know.
case " $* " in *" --input-format=stream-json "*) exit 1 ;; esac
while [ "$1" != --session-id ]; do shift; done
printf '%s' "$2" > "$AGENT/id.part" && mv "$AGENT/id.part" "$AGENT/id"
at=1
while :; do
    if [ -e "$AGENT/$at.sh" ]; then
        CLAUDECODE=1 CLAUDE_CODE_SESSION_ID="$2" sh "$AGENT/$at.sh" > "$AGENT/$at.part" 2>&1
        mv "$AGENT/$at.part" "$AGENT/$at.out"
        at=$((at + 1))
    else
        sleep 0.05
    fi
done
"#;

/// A tmux of the case's own, whose windows carry no session's ID, as the user's terminal does.
struct Terminal<'a> {
    rig: &'a Rig,
    folder: TempDir,
}

impl<'a> Terminal<'a> {
    fn new(rig: &'a Rig) -> Self {
        rig.path_with(&["claude"], STAND_IN);
        // Without a login, but for the `tj review` that a case keeps waiting on it.
        rig.path_with(
            &["gh"],
            "#!/bin/sh\n[ -z \"$GH_WAITS\" ] || exec sleep 600\nexit 1\n",
        );
        // Kept short: a socket's path may be 107 characters.
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        let terminal = Self { rig, folder };
        terminal.tmux(&["new-session", "-d", "-s", "user", "sleep 600"]);
        terminal
    }

    /// What `tmux` says to `arguments`.
    fn tmux(&self, arguments: &[&str]) -> String {
        let mut command = Command::new("tmux");
        scratch(&mut command, self.rig.root.path());
        let output = command
            .env("TMUX_TMPDIR", self.folder.path())
            .args(["-f", "/dev/null"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn windows(&self) -> Vec<String> {
        let windows = self.tmux(&["list-windows", "-t", "user", "-F", "#{window_name}"]);
        windows.lines().map(str::to_owned).collect()
    }

    /// Run `script` in a new window called `name`, as the user would.
    fn window(&self, name: &str, script: &str) {
        let file = self.rig.path(&format!("{name}.sh"));
        fs::write(&file, script).unwrap();
        let file = file.to_str().unwrap();
        self.tmux(&["new-window", "-d", "-t", "user", "-n", name, "sh", file]);
    }

    /// `tj claude` in a window called `name`, once its agent is up.
    fn session(&self, name: &str) -> Session {
        let folder = self.rig.path(&format!("agent {name}"));
        fs::create_dir_all(&folder).unwrap();
        let mut tj = self.rig.command(&self.rig.project, None);
        // The case's own, since `tj` killed at its end leaves its tmux folder there.
        tj.env("XDG_RUNTIME_DIR", self.folder.path())
            .env("AGENT", &folder)
            .env("KITTY_LISTEN_ON", "unix:/kitty")
            .env("KITTY_PUBLIC_KEY", "1:key")
            .env("KITTY_WINDOW_ID", "3");
        let mut script = vec![format!("cd {}", quoted(&self.rig.project))];
        for (variable, value) in tj.get_envs() {
            let variable = variable.to_str().unwrap();
            // tmux sets its own in the window.
            if variable != "TMUX" {
                script.push(match value {
                    Some(value) => format!("export {variable}={}", quoted(value)),
                    None => format!("unset {variable}"),
                });
            }
        }
        let words: Vec<String> = std::iter::once(tj.get_program())
            .chain(tj.get_args())
            .map(quoted)
            .collect();
        // The same process, whose ID the case then has.
        script.push(format!("echo $$ > {}", quoted(folder.join("tj"))));
        script.push(format!(
            "exec {} 2> {}",
            words.join(" "),
            quoted(folder.join("said"))
        ));
        self.window(name, &script.join("\n"));
        let id = folder.join("id");
        eventually("the session's client never started", || id.exists());
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        Session {
            tj: read("tj").trim().parse().unwrap(),
            handle: Handle::new(Client::Claude, read("id").parse::<Uuid>().unwrap()),
            ran: 0.into(),
            folder,
        }
    }

    /// What TJ has to tell the session `asker`.
    fn told(&self, asker: &Session) -> Vec<String> {
        let mut store = Store::open(&state(self.rig.root.path())).unwrap();
        let messages = store.pending_messages(asker.handle).unwrap();
        messages
            .iter()
            .map(|message| message.body().as_str().to_owned())
            .collect()
    }
}

impl Drop for Terminal<'_> {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.folder.path())
            .arg("kill-server")
            .stderr(Stdio::null())
            .status();
    }
}

/// A running `tj claude` and its agent.
struct Session {
    folder: PathBuf,
    tj: u32,
    handle: Handle,
    ran: std::cell::Cell<u32>,
}

impl Session {
    /// Have the agent ask the processes `pids` to end. Its shell outlives the `kill`, as Claude's
    /// does, so whose it is can be seen on a busy computer too.
    fn kills(&self, pids: &str) {
        self.runs(&format!("kill {pids}; sleep 0.5"));
    }

    /// Have the agent run `script`, and return what it said.
    fn runs(&self, script: &str) -> String {
        self.starts(script);
        let said = self.folder.join(format!("{}.out", self.ran.get()));
        eventually("the agent's command never ended", || said.exists());
        fs::read_to_string(said).unwrap().trim().to_owned()
    }

    /// Have the agent run `script`.
    fn starts(&self, script: &str) {
        let at = self.ran.get() + 1;
        self.ran.set(at);
        let part = self.folder.join("script.part");
        fs::write(&part, script).unwrap();
        fs::rename(part, self.folder.join(format!("{at}.sh"))).unwrap();
    }

    /// Have the agent leave `script` running in the background, and return its process ID.
    fn leaves(&self, script: &str) -> u32 {
        self.runs(&format!("{script} > /dev/null 2>&1 & echo $!"))
            .parse()
            .unwrap()
    }
}

/// `word` as `sh` reads it back.
fn quoted(word: impl AsRef<std::ffi::OsStr>) -> String {
    let word = word.as_ref().to_str().unwrap();
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn is_running(pid: u32) -> bool {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(") ")
        .is_some_and(|(_, state)| !state.starts_with(['Z', 'X']))
}

/// The variables the process `pid` started with, each as `NAME=value`.
fn variables(pid: u32) -> Vec<String> {
    let text = fs::read(format!("/proc/{pid}/environ")).unwrap();
    text.split(|byte| *byte == 0)
        .map(|variable| String::from_utf8_lossy(variable).into_owned())
        .collect()
}

/// The runtime of the state folder of `root`.
fn runtime(root: &Path) -> u32 {
    let log = fs::read_to_string(state(root).join("store-runtime.log")).unwrap();
    log.lines()
        .filter_map(|line| line.strip_prefix("runtime ")?.split_once(" started"))
        .map(|(pid, _)| pid.parse().unwrap())
        .next_back()
        .unwrap()
}

fn tj() -> String {
    quoted(env!("CARGO_BIN_EXE_tj"))
}

#[test]
fn an_agent_can_t_reach_the_terminal_and_its_tj_can() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let terminal = Terminal::new(&rig);
    let session = terminal.session("one");

    let given = session.runs("env");
    let given: Vec<&str> = given
        .lines()
        .filter_map(|line| Some(line.split_once('=')?.0))
        .collect();
    for address in ["KITTY_LISTEN_ON", "KITTY_PUBLIC_KEY", "TMUX", "TMUX_PANE"] {
        assert!(!given.contains(&address), "{address} in {given:?}");
    }
    assert!(given.contains(&"KITTY_WINDOW_ID"), "{given:?}");
    let before = terminal.windows();
    session.runs("tmux kill-window; tmux kill-session; tmux kill-server");
    assert_eq!(terminal.windows(), before);

    // Its own is another server, whose folder goes with the session once none runs in it.
    let folder = session.runs("tmux new-session -d 'sleep 600' && echo \"$TMUX_TMPDIR\"");
    assert!(Path::new(&folder).is_dir(), "{folder}");
    assert_eq!(terminal.windows(), before);
    session.runs("tmux kill-server");

    // A handoff finds the terminal by the variables its `tj` started with.
    let offered = session.runs(&format!(
        "{} {} handoff 'Another task' --title 'Another task' --lane L4 --reason r",
        quoted(rig.judged()),
        tj()
    ));
    let windows = terminal.windows();
    assert!(
        windows.iter().any(|name| name == "Another task"),
        "{windows:?}: {offered}"
    );

    // As a finished session would close its own tab.
    let mut close = Command::new("tmux");
    close.env_clear().env("PATH", env::var_os("PATH").unwrap());
    let own = variables(session.tj);
    let own: Vec<_> = own
        .iter()
        .filter_map(|variable| variable.split_once('='))
        .collect();
    let pane = own.iter().find(|(name, _)| *name == "TMUX_PANE").unwrap().1;
    close.envs(own.iter().copied().filter(|(name, _)| *name == "TMUX"));
    assert!(
        close
            .args(["kill-window", "-t", pane])
            .status()
            .unwrap()
            .success()
    );
    eventually("closing its window didn't end the session", || {
        !is_running(session.tj)
    });
    assert!(!Path::new(&folder).exists());
}

#[test]
fn an_agent_can_t_end_another_session_and_is_told_whose_it_is() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let terminal = Terminal::new(&rig);
    let (one, two) = (terminal.session("one"), terminal.session("two"));
    let tj = tj();
    let others = [
        one.tj,
        one.leaves(&format!("{tj} watch")),
        one.leaves(&format!("sleep 600 | {tj} mcp")),
        one.leaves(&format!(
            "env GH_WAITS=1 {tj} review 1 --lane L4 --reason r"
        )),
        runtime(rig.root.path()),
    ];
    // Once each has taken its signals.
    thread::sleep(ENDS_WITHIN);
    assert!(
        others.map(is_running).iter().all(|runs| *runs),
        "{others:?}"
    );
    let pids = others.map(|pid| pid.to_string()).join(" ");

    two.kills(&pids);

    let name = one.handle.to_string();
    eventually("the agent was never told", || {
        let told = terminal.told(&two);
        told.iter().any(|text| text.contains(&name))
            && told.iter().any(|text| text.contains("background runtime"))
    });
    for ask in [
        format!("/usr/bin/kill {pids}"),
        format!("sh -c 'kill {pids}' & exit 0"),
        format!("(sleep 0.3; kill {pids}) > /dev/null 2>&1 & exit 0"),
        format!("setsid sh -c 'sleep 0.3; kill {pids}' > /dev/null 2>&1 & exit 0"),
        // One whose shell has gone is obeyed, as a terminal's is.
        format!("kill -HUP {pids}; sleep 0.5"),
        format!("kill -INT {pids}"),
        format!("kill -QUIT {pids}"),
        format!("tmux new-session -d \"kill {pids}\""),
    ] {
        two.runs(&ask);
        thread::sleep(ENDS_WITHIN);
        assert_eq!(others.map(is_running), [true; 5], "{ask}");
    }
    // One for each session a minute, however many processes were asked.
    let told = terminal.told(&two);
    let one_told = told.iter().filter(|text| text.contains(&name)).count();
    assert!((1..=2).contains(&one_told), "{told:#?}");
    assert_eq!(terminal.told(&one), Vec::<String>::new());

    // Its own agent may.
    for pid in &others[1..4] {
        one.kills(&pid.to_string());
        eventually("a session's own command never ended", || !is_running(*pid));
    }
    // `nohup` has a hang-up ignored, and TJ leaves it so.
    let kept = one.leaves(&format!("sh -c \"trap '' HUP; exec {tj} watch\""));
    thread::sleep(ENDS_WITHIN);
    one.runs(&format!("kill -HUP {kept}; sleep 0.5"));
    thread::sleep(ENDS_WITHIN);
    assert!(is_running(kept));
    one.kills(&kept.to_string());
    eventually("a session's own command never ended", || !is_running(kept));
    // A runtime that a session's own `tj` started is every session's too.
    one.runs(&format!("kill -9 {}", others[4]));
    one.leaves(&format!("{tj} watch"));
    eventually("no other runtime started", || {
        let next = runtime(rig.root.path());
        next != others[4] && is_running(next)
    });
    let next = runtime(rig.root.path());
    thread::sleep(ENDS_WITHIN);
    one.kills(&next.to_string());
    thread::sleep(ENDS_WITHIN);
    assert!(is_running(next));

    one.starts(&format!("kill {}; sleep 5", one.tj));
    eventually("a session never ended at its own agent's request", || {
        !is_running(one.tj)
    });
    assert!(is_running(two.tj));
}

#[test]
fn the_user_ends_any_session() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let terminal = Terminal::new(&rig);
    let (one, two) = (terminal.session("one"), terminal.session("two"));

    terminal.window("kill", &format!("kill {}; sleep 600", one.tj));
    eventually("the user's kill didn't end the session", || {
        !is_running(one.tj)
    });
    assert!(is_running(two.tj));
    terminal.tmux(&["kill-window", "-t", "user:two"]);
    eventually("closing its window didn't end the session", || {
        !is_running(two.tj)
    });
}

#[test]
fn agents_end_what_they_started_in_their_own_tmux_and_not_each_other_s() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let terminal = Terminal::new(&rig);
    let sessions = [terminal.session("one"), terminal.session("two")];
    let tj = tj();
    let started = sessions.each_ref().map(|session| {
        let pid = session.folder.join("watch");
        session.runs(&format!(
            "tmux new-session -d \"echo \\$\\$ > '{}'; exec {tj} watch\"",
            pid.display()
        ));
        eventually("the agent's tmux never ran its command", || {
            fs::read_to_string(&pid).is_ok_and(|text| text.ends_with('\n'))
        });
        let pid: u32 = fs::read_to_string(pid).unwrap().trim().parse().unwrap();
        pid
    });
    thread::sleep(ENDS_WITHIN);

    sessions[0].kills(&format!("{} {}", started[0], started[1]));

    eventually("the agent couldn't end its own command", || {
        !is_running(started[0])
    });
    thread::sleep(ENDS_WITHIN);
    assert!(is_running(started[1]));
    sessions[1].kills(&started[1].to_string());
    eventually("the agent couldn't end its own command", || {
        !is_running(started[1])
    });
    assert!(sessions.iter().all(|session| is_running(session.tj)));
    for marker in Caller::MARKERS {
        assert!(
            !variables(sessions[0].tj)
                .iter()
                .any(|variable| variable.starts_with(marker))
        );
    }
}

/// After `/clear` the agent's commands carry a conversation TJ hasn't recorded, and after
/// `/resume` one recorded under a `tj` that has ended. Its tmux server runs under no `tj`.
#[test]
fn a_handoff_from_an_agent_s_own_tmux_opens_in_the_user_s_terminal() {
    let rig = Rig::new();
    let _reaper = Reaper(rig.root.path());
    let terminal = Terminal::new(&rig);
    let ended = terminal.session("ended");
    terminal.tmux(&["kill-window", "-t", "user:ended"]);
    eventually("the first session never ended", || !is_running(ended.tj));
    let session = terminal.session("sender");
    let (judged, tj) = (quoted(rig.judged()), tj());

    for (title, conversation) in [
        ("After clear", Uuid::new_v4()),
        ("After resume", ended.handle.native_id()),
    ] {
        let said = session.folder.join(title);
        let to = quoted(&said);
        session.runs(&format!(
            "CLAUDE_CODE_SESSION_ID={conversation} tmux -f /dev/null new-session -d \
             \"{judged} {tj} handoff '{title}' --title '{title}' --lane L4 --reason r > {to} 2>&1; \
             echo ended >> {to}\""
        ));

        let output = || fs::read_to_string(&said).unwrap_or_default();
        eventually("the handoff never ended", || output().ends_with("ended\n"));
        assert!(
            terminal.windows().contains(&title.to_owned()),
            "{:?} {}",
            terminal.windows(),
            output()
        );
    }
    session.runs("tmux kill-server");
}
