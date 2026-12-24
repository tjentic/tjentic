use std::{
    env,
    io::{self, Write as _},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use clap::Args;
use serde::Serialize;
use tj::{
    domain::{
        client::Client,
        drift::{Course, Notice},
    },
    escape::StrExt as _,
    history::claude::{Profile, recording::Recording},
    worktree::clones::Clones,
};

use super::Invocation;

/// How long the watch waits before it looks at the transcript again.
const POLL: Duration = Duration::from_millis(500);

/// Following a Claude conversation for the separate work it starts.
#[derive(Args)]
pub(super) struct Drift {
    /// Print every notice the conversation in this transcript would have drawn, and exit.
    #[arg(long, value_name = "TRANSCRIPT")]
    replay: Option<PathBuf>,
}

/// A notice as the monitor's line gives it.
#[derive(Serialize)]
struct Event {
    kind: &'static str,
    reason: String,
}

impl Drift {
    /// Neither form opens TJ's store or reaches its runtime, so neither can silence it.
    pub(super) fn run(self, invocation: &Invocation) -> Result<()> {
        let course = Course::new(Clones::new(), env::home_dir());
        match self.replay {
            Some(transcript) => replay(&transcript, course),
            None => follow(invocation, course),
        }
    }
}

fn replay(transcript: &Path, mut course: Course<Clones>) -> Result<()> {
    let mut recording = Recording::open(transcript)?;
    let (mut calls, mut notices) = (0_usize, 0_usize);
    while let Some(reply) = recording.next_reply()? {
        for step in &reply.steps {
            calls += usize::from(step.action.is_call());
            for notice in course.observe(step) {
                notices += 1;
                println!(
                    "{}",
                    format!("{} {}: {notice}", reply.at, notice.kind()).for_terminal()
                );
            }
        }
    }
    println!("{calls} tool calls, {notices} notices");
    Ok(())
}

/// Print each notice the calling conversation draws from now on, until its client ends this.
fn follow(invocation: &Invocation, mut course: Course<Clones>) -> Result<()> {
    let caller = &invocation.caller;
    let conversation = match (caller.client(), caller.conversation()) {
        (Some(Client::Claude), Some(conversation)) => conversation.native_id(),
        (Some(Client::Codex), _) => {
            bail!("tj drift follows only Claude Code conversations, and a Codex session runs it")
        }
        _ => bail!(
            "tj drift follows the Claude Code conversation that runs it, and none does: pass --replay with a transcript"
        ),
    };
    let profile = Profile::new(invocation.folders.claude()?.to_path_buf());
    // What a resumed conversation did before has been told, or was before this watch: it is read
    // only for where the conversation stands.
    let mut found = profile.transcript(conversation)?;
    let mut live = found.is_none();
    let transcript = loop {
        if let Some(transcript) = found {
            break transcript;
        }
        thread::sleep(POLL);
        found = profile.transcript(conversation)?;
    };
    let mut recording = Recording::open(&transcript)?;
    loop {
        while let Some(reply) = recording.next_reply()? {
            for step in &reply.steps {
                for notice in course.observe(step) {
                    if live {
                        print(&notice)?;
                    }
                }
            }
        }
        live = true;
        thread::sleep(POLL);
    }
}

fn print(notice: &Notice) -> Result<()> {
    let event = Event {
        kind: notice.kind(),
        reason: notice.to_string(),
    };
    let mut line = serde_json::to_vec(&event).context("cannot encode the notice")?;
    line.push(b'\n');
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&line)
        .and_then(|()| stdout.flush())
        .context("cannot write the notice")
}
