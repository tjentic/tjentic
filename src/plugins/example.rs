//! The examples of an agent's work that a skill's proof and `tj skills for` name, read as the work
//! an agent would do.

use std::path::Path;

use serde_json::Value;

use crate::{
    domain::standards::{
        proof::Example,
        step::{Command, Tool, ToolError},
    },
    shell::Reading,
    tools,
};

/// An agent runs `command`, apart from the files it writes, which an example gives with `write`.
/// `None` where it isn't Bash that TJ can read.
pub fn running(command: &str) -> Option<Example> {
    let reading = Reading::of(command, Path::new("/"), None, &|_| None);
    let runs = reading.runs.into_iter().map(|run| Command::new(run.words));
    (!reading.unread).then(|| Example::running(command, runs))
}

/// An agent uses `tool`, as `server/tool`, which also counts as the command it stands for.
pub fn using(tool: &str) -> Result<Example, ToolError> {
    let used = Tool::parse(tool)?;
    let (server, name) = tool.split_once('/').unwrap_or_default();
    let commands = tools::stands_for(server, name, &Value::Null);
    let commands = commands.into_iter().map(|words| {
        let words = words.iter().map(|word| Some((*word).to_owned()));
        Command::new(words.collect())
    });
    Ok(Example::using(used, commands))
}
