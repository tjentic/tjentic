//! A scratch user for one case: its home, TJ's folders and both clients' profiles, all in one
//! temporary folder, with the clients pointed at the loopback model.

use std::{
    env,
    ffi::OsStr,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use process_wrap::std::JobObject;
#[cfg(unix)]
use process_wrap::std::ProcessGroup;
use process_wrap::std::{CommandWrap, KillOnDrop};
use serde_json::json;
use tempfile::TempDir;

use super::model::Model;
use crate::CommandExt as _;

/// How long one command may run: a print-mode turn takes seconds.
const DEADLINE: Duration = Duration::from_mins(2);
/// How often a run checks whether its command has ended.
const POLL: Duration = Duration::from_millis(100);
/// How long a run waits for the output still in its pipes once its command has ended.
const GRACE: Duration = Duration::from_secs(10);

/// The prefixes of the variables a parent session, a Git hook or the developer's own setup may
/// have set, which a scratch user starts without: a client's or TJ's; Git's, such as `GIT_DIR`,
/// which would point the scratch project at another repository; and the trackers' credentials,
/// GitHub's and Azure DevOps' tokens, as TJ's own reviews drop them.
const INHERITED: [&str; 11] = [
    "ANTHROPIC_",
    "CLAUDE",
    "CODEX_",
    "OPENAI_",
    "TJ_",
    "T3CODE_",
    "GIT_",
    "GH_",
    "GITHUB_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "AZURE_DEVOPS_",
];

pub(super) struct Profile {
    root: TempDir,
    url: String,
    /// Whether what TJ opens a tab with is a command of this user's own.
    opens_tabs: bool,
}

impl Profile {
    /// A scratch user whose clients send every model request to `model`.
    pub(super) fn new(model: &Model) -> Self {
        let root = tempfile::tempdir().unwrap();
        let profile = Self {
            root,
            url: model.url(),
            opens_tabs: false,
        };
        fs::create_dir_all(profile.folder("bin")).unwrap();
        let codex = profile.folder("codex");
        fs::create_dir_all(&codex).unwrap();
        // No update prompt, and no retries, so a failed request fails the turn at once.
        let config = format!(
            "check_for_update_on_startup = false\n\
             model = \"gpt-5-codex\"\n\
             model_provider = \"fixture\"\n\
             [model_providers.fixture]\n\
             name = \"fixture\"\n\
             wire_api = \"responses\"\n\
             base_url = \"{}/v1\"\n\
             requires_openai_auth = false\n\
             supports_websockets = false\n\
             request_max_retries = 0\n\
             stream_max_retries = 0\n",
            profile.url
        );
        fs::write(codex.join("config.toml"), config).unwrap();
        profile
    }

    /// Have every tab TJ opens for this user run nothing, so that a case opens it on a terminal it
    /// can see.
    pub(super) fn open_no_tabs(&mut self) {
        let command = json!([env!("CARGO_BIN_EXE_tj"), "--version", "{command}"]);
        for folder in ["config", "roaming"] {
            let folder = self.folder(folder).join(super::super::OWN);
            fs::create_dir_all(&folder).unwrap();
            let config = format!("[terminal]\ncommand = {command}\n");
            fs::write(folder.join("config.toml"), config).unwrap();
        }
        self.opens_tabs = true;
    }

    /// A folder of this user's, which may not exist yet.
    pub(super) fn folder(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// A new Git repository holding `files`, each a path and its text.
    pub(super) fn project(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let project = self.folder(name);
        fs::create_dir_all(&project).unwrap();
        let output = self
            .command("git")
            .args(["init", "-q"])
            .current_dir(&project)
            .output();
        assert!(output.unwrap().status.success(), "git init {name}");
        for (path, text) in files {
            let path = project.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        project
    }

    /// The folder this user's commands find first on `PATH`, for fixtures.
    pub(super) fn bin(&self) -> PathBuf {
        self.folder("bin")
    }

    /// `program` as this user runs it: in a scratch home, with TJ's folders and the clients'
    /// profiles in it, and `bin` and this build's `tj` first on `PATH`.
    pub(super) fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command.without_terminal();
        if self.opens_tabs {
            // On Windows even a command of the user's own opens a tab only on a screen.
            command.env_remove("SSH_CONNECTION");
        }
        for (name, _) in env::vars_os() {
            let text = name.to_string_lossy().to_ascii_uppercase();
            if INHERITED.iter().any(|prefix| text.starts_with(prefix)) {
                command.env_remove(name);
            }
        }
        let tj = Path::new(env!("CARGO_BIN_EXE_tj")).parent().unwrap();
        let mut path = vec![self.bin(), tj.to_path_buf()];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let home = self.folder("home");
        let folders: [(&str, PathBuf); 9] = [
            ("HOME", home.clone()),
            ("USERPROFILE", home),
            ("XDG_STATE_HOME", self.folder("state")),
            ("XDG_CONFIG_HOME", self.folder("config")),
            ("XDG_CACHE_HOME", self.folder("cache")),
            ("LOCALAPPDATA", self.folder("state")),
            ("APPDATA", self.folder("roaming")),
            ("CLAUDE_CONFIG_DIR", self.folder("claude")),
            ("CODEX_HOME", self.folder("codex")),
        ];
        for (name, folder) in folders {
            fs::create_dir_all(&folder).unwrap();
            command.env(name, folder);
        }
        command
            .env("PATH", env::join_paths(path).unwrap())
            .env("ANTHROPIC_BASE_URL", &self.url)
            .env("ANTHROPIC_API_KEY", "fixture-only")
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("API_RETRY_MAX", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        command
    }

    /// This build's `tj`, as this user runs it in `folder`.
    pub(super) fn tj(&self, folder: &Path, args: &[&str]) -> Output {
        let mut command = self.command(env!("CARGO_BIN_EXE_tj"));
        command.args(args).current_dir(folder);
        run(command)
    }
}

/// Runs `command` to its end, in a process group of its own on Unix or a job on Windows, and
/// then ends whatever it left running, so no process it started holds its output open. Fails
/// with what it printed when it runs past the deadline.
pub(super) fn run(mut command: Command) -> Output {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let shown = format!("{command:?}");
    let mut wrapped = CommandWrap::from(command);
    #[cfg(unix)]
    wrapped.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    wrapped.wrap(JobObject);
    wrapped.wrap(KillOnDrop);
    let mut child = wrapped
        .spawn()
        .unwrap_or_else(|error| panic!("start {shown}: {error}"));
    let stdout = drain(child.stdout().take().unwrap());
    let stderr = drain(child.stderr().take().unwrap());
    let deadline = Instant::now() + DEADLINE;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::sleep(POLL);
    };
    // Ending the whole group closes the pipes, so both reads end soon after.
    let _ = child.start_kill();
    let _ = child.wait();
    let stdout = stdout.recv_timeout(GRACE).unwrap_or_default();
    let stderr = stderr.recv_timeout(GRACE).unwrap_or_default();
    let Some(status) = status else {
        panic!(
            "{shown} ran past {DEADLINE:?}:\n{}\n{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
    };
    Output {
        status,
        stdout,
        stderr,
    }
}

/// Reads `pipe` to its end on a thread of its own, and sends what it read.
fn drain(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver
}

/// Fails with what `output` printed unless its command succeeded, and returns its standard
/// output.
pub(super) fn succeeded(output: &Output, what: &str) -> String {
    assert!(
        output.status.success(),
        "{what} failed with {}:\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Whether two paths name one folder, however each is spelled, as Windows and symbolic links allow.
pub(super) fn same_folder(left: &Path, right: &Path) -> bool {
    fs::canonicalize(left).ok() == fs::canonicalize(right).ok()
}
