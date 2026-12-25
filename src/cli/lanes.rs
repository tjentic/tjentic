//! The `lanes` command: each lane's model and effort after the `[lanes]` table of the user's
//! `config.toml`, as a table.

use std::{io::Write, path::Path};

use anyhow::{Context, Result};
use comfy_table::Table;
use strum::VariantArray;
use tj::{
    config,
    domain::{agent::Agent, lane::Lane},
};

use super::TableExt;

/// Print the model and effort of every lane on every agent, after the `[lanes]` table of the
/// user's `config.toml`.
pub(super) fn run(settings: &Path) -> Result<()> {
    let ladder = config::File::new(settings).ladder()?;
    let mut table = Table::new();
    table.set_header(["lane", "client", "model", "effort"]);
    for &lane in Lane::VARIANTS {
        for &agent in Agent::VARIANTS {
            let setting = ladder.setting(lane, agent);
            table.add_row([
                lane.to_string(),
                agent.to_string(),
                setting.model().to_string(),
                setting.effort().as_str().to_owned(),
            ]);
        }
    }
    writeln!(std::io::stdout().lock(), "{}", table.aligned()).context("cannot print the lanes")
}
