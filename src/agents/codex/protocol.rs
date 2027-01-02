//! Prepares the Codex app server and routes its traffic through TJ's shared relay.

mod parameters;
mod requests;

use self::requests::Requests;
use super::{Program, driver::Driver, server::Server, settings};
use crate::{
    agents::{
        hook::Messages,
        mcp::Host,
        relay::{Protocol, Relay, Result, Settings},
    },
    domain::{
        item::handoff,
        plugin::replica::Place,
        session::{Start, restart},
    },
    folders::Folders,
    skills::held::Answers,
    update::program,
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

pub(in crate::agents) struct AppServer;

#[derive(Debug, thiserror::Error)]
enum Refusal {
    #[error("TJ needs codex app-server on stdio:// for an app. Use tj codex for a terminal")]
    Arguments,
    #[error("missing or duplicate Codex request ID")]
    RequestId,
    #[error("missing Codex request parameters")]
    Parameters,
    #[error("Codex resumed another conversation")]
    OtherThread,
}

impl Protocol for AppServer {
    fn program(&self) -> Result<Option<PathBuf>> {
        match Program::find() {
            Ok(program) => Ok(Some(program.path().to_owned())),
            Err(super::FindError::Missing) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn version<'a>(&self, line: &'a str) -> Option<&'a str> {
        line.strip_prefix("codex-cli ")
    }

    fn login(&self) -> &'static str {
        "codex login"
    }

    fn place(&self, folders: &Folders) -> Result<Place> {
        Ok(Place::Codex(folders.codex()?.into()))
    }
    fn settings(&self, start: &Start, _: &Folders) -> Result<Settings> {
        let mut command = Program::find()?.command();
        let tj = program::installed()?;
        let first = Driver::first(&tj, start, Messages::Given)?;
        command
            .current_dir(&start.scratch)
            .args(settings::arguments(&first.settings()?));
        let mut server = Server::start(command, env!("CARGO_PKG_VERSION"))?;
        let hints = format!("{}\n\n{}", handoff::hint(), restart::HINT);
        let project = Driver::project(start, &hints, Answers::Told, &mut server, first)?;
        server.close();
        let tools = settings::tools(&tj, Host::App)?;
        let mut config = json!({});
        for (key, value) in project.loading.settings()?.into_iter().chain(tools) {
            config[key] = serde_json::to_value(value)?;
        }
        Ok(Settings {
            instructions: project.instructions,
            standards: Some(project.skills.to_string()),
            config,
            managed: (&start.managed).into(),
            unhooked: project.unhooked.map(|unhooked| unhooked.to_string()),
            ..Settings::default()
        })
    }
    fn run(&self, relay: &Relay, mut args: Vec<String>) -> Result<ExitCode> {
        let mut command = Program::find()?.command();
        let mut folder = relay.folder.clone();
        let mut sub = None;
        let mut listen = None;
        let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
        let mut i = 0;
        while i < end {
            let arg = &args[i];
            match arg.as_str() {
                "--cd" | "-C" | "--listen" | "-c" | "--config" | "--enable" | "--disable"
                | "-m" | "--model" | "-p" | "--profile" => {
                    let value = args.get(i + 1).ok_or("missing Codex option value")?;
                    match arg.as_str() {
                        "--cd" | "-C" => folder = PathBuf::from(value),
                        "--listen" => listen = Some(value.clone()),
                        _ => {}
                    }
                    i += 1;
                }
                _ if arg.starts_with("--cd=") => folder = PathBuf::from(&arg[5..]),
                _ if arg.starts_with("-C") => {
                    folder = PathBuf::from(arg[2..].trim_start_matches('='));
                }
                _ if arg.starts_with("--listen=") => listen = Some(arg[9..].to_owned()),
                _ if !arg.starts_with('-') && sub.is_none() => sub = Some(arg.clone()),
                _ => {}
            }
            i += 1;
        }
        let has = |s: &str| args[..end].iter().any(|a| a == s);
        let exec = matches!(sub.as_deref(), Some("exec" | "e"));
        if ["--help", "-h", "--version", "-V"].iter().any(|a| has(a))
            || matches!(
                sub.as_deref(),
                Some("login" | "logout" | "completion" | "features" | "mcp" | "plugin" | "debug")
            )
            || (exec && !has("resume"))
        {
            let empty = relay.one_off(&folder)?;
            if let Some(dir) = &empty {
                if exec && !has("--skip-git-repo-check") {
                    args.insert(end, "--skip-git-repo-check".into());
                }
                replace_cd(&mut args[..end], dir.path());
            }
            command.args(args);
            return Relay::pass(
                command,
                empty
                    .as_ref()
                    .map_or(folder.as_path(), tempfile::TempDir::path),
            );
        }
        if sub.as_deref() != Some("app-server")
            || listen.as_deref().is_some_and(|s| s != "stdio://")
        {
            return Err(Refusal::Arguments.into());
        }
        let empty = relay.empty()?;
        let (mut args, chosen) = parameters::arguments(args);
        let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
        replace_cd(&mut args[..end], empty.path());
        command.args(args).current_dir(empty.path());
        Requests::run(command, relay, folder, empty.path(), chosen)
    }
}

fn replace_cd(args: &mut [String], folder: &Path) {
    let mut next = false;
    for arg in args {
        if next {
            *arg = folder.to_string_lossy().into_owned();
            next = false;
        } else if arg == "--cd" || arg == "-C" {
            next = true;
        } else if arg.starts_with("--cd=") || arg.starts_with("-C") {
            *arg = format!("--cd={}", folder.display());
        }
    }
}
