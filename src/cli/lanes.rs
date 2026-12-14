//! The `lanes` command: each lane's model and effort after the `[lanes]` table of the user's
//! `config.toml`, as a table; and the lane a command's caller states for its work.

use std::{io::Write, path::Path};

use anyhow::{Context, Result, bail};
use comfy_table::Table;
use strum::VariantArray;
use tj::{
    config,
    domain::{client::Client, lane::Lane},
};

use super::TableExt;

/// Print the model and effort of every lane on every client, after the `[lanes]` table of the
/// user's `config.toml`.
pub(super) fn run(settings: &Path) -> Result<()> {
    let ladder = config::File::new(settings).ladder()?;
    let mut table = Table::new();
    table.set_header(["lane", "client", "model", "effort"]);
    for &lane in Lane::VARIANTS {
        for &client in Client::VARIANTS {
            let setting = ladder.setting(lane, client);
            table.add_row([
                lane.to_string(),
                client.to_string(),
                setting.family().to_string(),
                setting.effort().as_str().to_owned(),
            ]);
        }
    }
    writeln!(std::io::stdout().lock(), "{}", table.aligned()).context("cannot print the lanes")
}

/// The full help of the option that takes `whose` lane, such as "The delegation's": what each
/// lane is for.
pub(super) fn help(whose: &str) -> String {
    format!(
        "{whose} lane: the capability the work needs, {}. TJ sets the model and effort.",
        Lane::purposes()
    )
}

/// The `lane` and `reason` the caller states for `work`, such as "a handoff". TJ refuses work
/// without both, an unknown lane and an empty reason, so no caller picks a model.
pub(super) fn stated<'a>(
    work: &str,
    lane: Option<&str>,
    reason: Option<&'a str>,
) -> Result<(Lane, &'a str)> {
    let (Some(lane), Some(reason)) = (lane, reason) else {
        bail!(
            "{work} needs --lane and --reason: the lane is the capability the work needs, {}, \
             and TJ sets the model and effort",
            Lane::purposes()
        );
    };
    let lane = Lane::parse(lane)?;
    if reason.trim().is_empty() {
        bail!("--reason says why the work has its lane, so it can't be empty");
    }
    Ok((lane, reason))
}
