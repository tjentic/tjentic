//! The `lanes` command: each lane's model and effort after the `[lanes]` table of the user's
//! `config.toml`, as a table.

use std::{io::Write, path::Path};

use anyhow::{Context, Result};
use comfy_table::Table;
use strum::VariantArray;
use tj::{agents::Agents, config, domain::lane::Lane};

use super::TableExt;

/// Print the model and effort of every lane on every agent, after the `[lanes]` table of the
/// user's `config.toml`. A lane without a setting shows none.
pub(super) fn run(settings: &Path, agents: &Agents) -> Result<()> {
    let ladder = config::File::new(settings).ladder(agents)?;
    let mut table = Table::new();
    table.set_header(["lane", "agent", "model", "effort"]);
    for &lane in Lane::VARIANTS {
        for known in agents.known() {
            let setting = ladder.setting(lane, &known.agent);
            table.add_row([
                lane.to_string(),
                known.agent.to_string(),
                setting.map_or_default(|setting| setting.model().to_string()),
                setting.map_or_default(|setting| setting.effort().as_str().to_owned()),
            ]);
        }
    }
    writeln!(std::io::stdout().lock(), "{}", table.aligned()).context("cannot print the lanes")
}
