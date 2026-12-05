//! A scratch user for one case: its home, TJ's folders and both clients' profiles, all in one
//! temporary folder, with the clients pointed at the loopback model.

use std::{
    env,
    ffi::OsStr,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use tempfile::TempDir;
use wait_timeout::ChildExt;

use super::model::Model;

/// How long one command may run: a print-mode turn takes seconds.
const DEADLINE: Duration = Duration::from_secs(120);

/// The prefixes of the variables a parent session or the developer's own setup may have set for
/// a client or for TJ, which a scratch user starts without.
const INHERITED: [&str; 5] = ["ANTHROPIC_", "CLAUDE", "CODEX_", "OPENAI_", "TJ_"];

pub(super) struct Profile {
    root: TempDir,
    url: String,
}

impl Profile {
    /// A scratch user whose clients send every model request to `model`.
    pub(super) fn new(model: &Model) -> Self {
        let root = tempfile::tempdir().unwrap();
        let profile = Self {
            root,
            url: model.url(),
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
            ("LOCALAPPDATA", self.folder("local")),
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
        run(self
            .command(env!("CARGO_BIN_EXE_tj"))
            .args(args)
            .current_dir(folder))
    }
}

/// Runs `command` to its end, or kills it after the deadline and fails with what it printed.
pub(super) fn run(command: &mut Command) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("start {command:?}: {error}"));
    let drain = |mut pipe: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    };
    let stdout = drain(Box::new(child.stdout.take().unwrap()));
    let stderr = drain(Box::new(child.stderr.take().unwrap()));
    let Some(status) = child.wait_timeout(DEADLINE).unwrap() else {
        let _ = child.kill();
        child.wait().unwrap();
        panic!(
            "{command:?} ran past {DEADLINE:?}: {}",
            String::from_utf8_lossy(&stderr.join().unwrap())
        );
    };
    Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    }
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
