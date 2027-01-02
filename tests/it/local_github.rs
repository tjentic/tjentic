//! A local GitHub REST API for the tests: the acme marketplace's default branch and its
//! manifests, and publishers' tarballs.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use flate2::{Compression, write::GzEncoder};
use url::Url;

/// The part of Claude's settings that declares the marketplace [`GitHub::marketplace`] serves.
pub(crate) const DECLARED: &str = r#""extraKnownMarketplaces": {"acme": {"source": {"source": "github", "repo": "acme/marketplace"}}}"#;

/// Claude's settings that declare that marketplace and enable `identities`.
pub(crate) fn settings(identities: &[&str]) -> String {
    let enabled: Vec<String> = identities
        .iter()
        .map(|identity| format!(r#""{identity}": true"#))
        .collect();
    format!(
        r#"{{{DECLARED}, "enabledPlugins": {{{}}}}}"#,
        enabled.join(", ")
    )
}

#[derive(Default)]
pub(crate) struct State {
    /// The marketplace's default branch.
    pub(crate) head: String,
    /// The commit of each other marketplace, or other branch, by its request's path.
    pub(crate) heads: BTreeMap<String, String>,
    /// Each marketplace commit's manifest.
    pub(crate) manifests: BTreeMap<String, String>,
    /// Each `owner/name/commit`'s gzipped tarball.
    pub(crate) tarballs: BTreeMap<String, Vec<u8>>,
    /// How many of the next tarball requests get half the tarball, then a closed connection.
    pub(crate) cut_off: usize,
    /// Answer every request with 503.
    pub(crate) down: bool,
    /// Hold every request unanswered while set.
    pub(crate) stall: bool,
    /// Hold every request for a tarball unanswered while set.
    pub(crate) stall_archives: bool,
    /// How many requests arrived while requests were held.
    pub(crate) stalled: usize,
    /// Each request's path and status.
    pub(crate) seen: Vec<(String, u16)>,
}

/// A local GitHub REST API: the marketplace's default branch and manifests, and publishers'
/// tarballs.
pub(crate) struct GitHub {
    port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GitHub {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (state, stop) = (Arc::clone(&state), Arc::clone(&stop));
            thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Ok(stream) = stream {
                        let state = Arc::clone(&state);
                        thread::spawn(move || serve(&stream, &state));
                    }
                }
            })
        };
        Self {
            port,
            state,
            stop,
            thread: Some(thread),
        }
    }

    pub(crate) fn api(&self) -> Url {
        Url::parse(&format!("http://127.0.0.1:{}/", self.port)).unwrap()
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The marketplace's default branch at `commit`, whose manifest pins `plugins`.
    pub(crate) fn marketplace(&self, commit: &str, plugins: &[(&str, &str)]) {
        let entries: Vec<String> = plugins
            .iter()
            .map(|(name, pin)| {
                format!(
                    r#"{{"name": "{name}", "source": {{"source": "git-subdir", "url": "https://github.com/tjentic/{name}-standards.git", "path": "plugins/{name}", "sha": "{pin}"}}}}"#
                )
            })
            .collect();
        let mut state = self.state();
        state.head = commit.to_owned();
        state.manifests.insert(
            commit.to_owned(),
            format!(r#"{{"name": "acme", "plugins": [{}]}}"#, entries.join(",")),
        );
    }

    /// The marketplace's default branch at `commit`, whose manifest is `text`.
    pub(crate) fn manifest(&self, commit: &str, text: &str) {
        let mut state = self.state();
        state.head = commit.to_owned();
        state.manifests.insert(commit.to_owned(), text.to_owned());
    }

    /// `plugin`'s publisher at `commit`, holding `files` under `plugins/<plugin>/`, and
    /// `links`, each a symbolic link in that folder to a path.
    pub(crate) fn publish(
        &self,
        plugin: &str,
        commit: &str,
        files: &[(&str, &str)],
        links: &[(&str, &str)],
    ) {
        let top = format!("tjentic-{plugin}-standards-{}", &commit[..7]);
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut add = |path: String, body: &str| {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            let script = Path::new(&path)
                .extension()
                .is_some_and(|extension| extension == "sh");
            header.set_mode(if script { 0o755 } else { 0o644 });
            header.set_cksum();
            builder
                .append_data(&mut header, path, body.as_bytes())
                .unwrap();
        };
        add(format!("{top}/README.md"), "the publisher's own readme\n");
        for (path, body) in files {
            add(format!("{top}/plugins/{plugin}/{path}"), body);
        }
        for (path, target) in links {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            builder
                .append_link(
                    &mut header,
                    format!("{top}/plugins/{plugin}/{path}"),
                    target,
                )
                .unwrap();
        }
        let tarball = builder.into_inner().unwrap().finish().unwrap();
        self.state()
            .tarballs
            .insert(format!("tjentic/{plugin}-standards/{commit}"), tarball);
    }

    /// Take `plugin`'s tarball at `commit` away, so its download fails.
    #[cfg(unix)]
    pub(crate) fn unpublish(&self, plugin: &str, commit: &str) {
        self.state()
            .tarballs
            .remove(&format!("tjentic/{plugin}-standards/{commit}"));
    }

    pub(crate) fn requests(&self, prefix: &str) -> Vec<u16> {
        self.state()
            .seen
            .iter()
            .filter(|(path, _)| path.starts_with(prefix))
            .map(|(_, status)| *status)
            .collect()
    }

    pub(crate) fn tarball_requests(&self) -> usize {
        self.state()
            .seen
            .iter()
            .filter(|(path, _)| path.contains("/tarball/"))
            .count()
    }
}

impl Drop for GitHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        drop(TcpStream::connect(("127.0.0.1", self.port)));
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn serve(stream: &TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let target = line
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let mut etag = None;
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("if-none-match")
        {
            etag = Some(value.trim().to_owned());
        }
    }
    let mut counted = false;
    loop {
        let mut held = state.lock().unwrap();
        if !(held.stall || held.stall_archives && target.contains("/tarball/")) {
            break;
        }
        if !counted {
            held.stalled += 1;
            counted = true;
        }
        drop(held);
        thread::sleep(Duration::from_millis(20));
    }
    let mut state = state.lock().unwrap();
    let (status, headers, body, cut) = if state.down {
        (503, String::new(), b"down".to_vec(), false)
    } else if let Some(head) = (target == "/repos/acme/marketplace/commits/HEAD")
        .then(|| state.head.clone())
        .or_else(|| state.heads.get(&target).cloned())
    {
        let current = format!("\"{head}\"");
        if etag.as_deref() == Some(current.as_str()) {
            (304, format!("ETag: {current}\r\n"), Vec::new(), false)
        } else {
            (
                200,
                format!("ETag: {current}\r\n"),
                head.into_bytes(),
                false,
            )
        }
    } else if let Some((_, commit)) =
        target.split_once("/marketplace/contents/.claude-plugin/marketplace.json?ref=")
    {
        match state.manifests.get(commit) {
            Some(manifest) => (200, String::new(), manifest.clone().into_bytes(), false),
            None => (404, String::new(), b"{}".to_vec(), false),
        }
    } else if let Some(rest) = target.strip_prefix("/repos/") {
        let key = rest.replace("/tarball/", "/");
        match state.tarballs.get(&key).cloned() {
            Some(tarball) => {
                let cut = state.cut_off > 0;
                state.cut_off = state.cut_off.saturating_sub(1);
                (200, String::new(), tarball, cut)
            }
            None => (404, String::new(), b"{}".to_vec(), false),
        }
    } else {
        (404, String::new(), b"{}".to_vec(), false)
    };
    state.seen.push((target, status));
    drop(state);
    let mut stream = stream;
    let head = format!(
        "HTTP/1.1 {status} Fake\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let sent = if cut {
        &body[..body.len() / 2]
    } else {
        &body[..]
    };
    drop(stream.write_all(head.as_bytes()));
    drop(stream.write_all(sent));
    drop(stream.flush());
}
