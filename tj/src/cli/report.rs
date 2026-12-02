//! The `report` command: every recorded report, by number.

use std::{io::Write, path::Path};

use anyhow::{Context, Result};
use chrono::SecondsFormat;
use tj_listener::{domain::report::ports::Reports, escape::StrExt, sqlite::Store};

/// Print every report in the store under `state`, oldest first, as a block of labelled lines with
/// its output indented below them, and a blank line between blocks.
pub(super) fn run(state: &Path) -> Result<()> {
    let reports = Store::open(state)?.list()?;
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
        lines.push(format!("tj        {}", failure.tj_version.for_terminal()));
        if let Some(client) = &failure.client_version {
            lines.push(format!("client    {}", client.for_terminal()));
        }
        lines.push(format!("command   {}", failure.command.for_terminal()));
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
