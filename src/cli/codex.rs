//! `tj codex`: a Codex session in the current folder, on TJ's plugins at their pins.

use std::{
    io::{BufRead, IsTerminal, Write},
    path::Path,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::Duration,
};

use anyhow::Result;
use tj::{
    agents::codex::{Program, driver::Driver},
    escape::StrExt,
    session::startup::{self, Opening},
    update::program,
};

use super::{Invocation, arguments::GitHubApi};

/// Open `opening` in Codex, and pass on how it exited.
pub(super) fn run(invocation: &Invocation, opening: Opening, api: &GitHubApi) -> Result<ExitCode> {
    let make = |worker, stop: Arc<AtomicBool>| -> Result<_> {
        Ok(Driver::new(
            Program::find()?,
            invocation.folders.codex()?.to_path_buf(),
            program::installed()?,
            worker,
            Box::new(move |folder| ask(folder, &stop)),
        ))
    };
    Ok(startup::open(
        make,
        opening,
        &invocation.context,
        "codex",
        &invocation.caller,
        &invocation.folders,
        api.url(),
    )?)
}

/// How often a question waiting for an answer checks whether this process was asked to end.
const STOP_POLL: Duration = Duration::from_millis(100);

/// Ask on the terminal whether Codex may trust `folder`, as Codex's own screen would: `None`
/// when standard input isn't a terminal, the answer can't be read, or `stop` is set while it
/// waits.
fn ask(folder: &Path, stop: &AtomicBool) -> Option<bool> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let question = format!(
        "Do you trust the files in {}? Codex loads this folder's own settings and hooks, and the plugins its repository selects, only in a folder you trust. [y/N] ",
        folder.display()
    );
    let mut terminal = std::io::stderr().lock();
    write!(terminal, "{}", question.for_terminal()).ok()?;
    terminal.flush().ok()?;
    // A read can't be interrupted, so a thread of its own does it. When this process ends instead,
    // the thread ends with it.
    let (line, answers) = mpsc::channel();
    std::thread::spawn(move || {
        let mut answer = String::new();
        if std::io::stdin().lock().read_line(&mut answer).is_ok() {
            let _ = line.send(answer);
        }
    });
    loop {
        match answers.recv_timeout(STOP_POLL) {
            Ok(answer) => {
                return Some(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes" | "YES"));
            }
            Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => {}
            Err(_) => return None,
        }
    }
}
