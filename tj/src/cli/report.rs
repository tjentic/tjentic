//! The `report` command: every recorded report, by number.

use std::{io::Write, path::Path};

use anyhow::{Context, Result};
use chrono::SecondsFormat;
use tj_listener::{
    domain::report::ports::Reports,
    escape::StrExt,
    processes::Table,
    sqlite::{Store, worker::Worker},
};

/// Print every report in the store under `state`, oldest first, as a block of labelled lines with
/// its output indented below them, and a blank line between blocks.
pub(super) fn run(state: &Path) -> Result<()> {
    let worker = Worker::spawn(Store::open(state, &Table)?)?;
    let reports = super::tokio()?.block_on(worker.list())?;
    // A labelled field stays on its line, so its text can't start a line that reads as a label
    // or as another report.
    let field = |text: &str| {
        text.for_terminal()
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    };
    let mut lines = Vec::new();
    for report in &reports {
        let failure = report.failure();
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(format!("Report {}", report.id().get()));
        let at = failure.at.to_rfc3339_opts(SecondsFormat::AutoSi, true);
        lines.push(format!("recorded  {at}"));
        if let Some(session) = failure.session {
            lines.push(format!("session   {session}"));
        }
        lines.push(format!("tj        {}", field(&failure.tj_version)));
        if let Some(client) = &failure.client_version {
            lines.push(format!("client    {}", field(client)));
        }
        lines.push(format!("command   {}", field(&failure.command)));
        lines.push("output:".to_owned());
        lines.extend(
            failure
                .output
                .lines()
                .map(|line| format!("  {}", line.for_terminal())),
        );
    }
    if lines.is_empty() {
        lines.push("No reports.".to_owned());
    }
    writeln!(std::io::stdout().lock(), "{}", lines.join("\n")).context("cannot print the reports")
}
