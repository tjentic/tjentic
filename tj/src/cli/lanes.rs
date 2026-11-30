//! The `lanes` command: each lane's model and effort after the `[lanes]` table of the user's
//! `config.toml`, as a table.

use std::io::Write;

use anyhow::{Context, Result};
use comfy_table::{Table, presets};
use strum::VariantArray;
use tj_listener::{
    config,
    domain::{client::Client, lane::Lane},
};

/// Print the model and effort of every lane on every client, after the `[lanes]` table of the
/// user's `config.toml`.
pub(super) fn run() -> Result<()> {
    let variable = std::env::var_os(config::File::VARIABLE);
    let ladder = config::File::locate(variable, std::env::home_dir())?.ladder()?;
    let mut table = Table::new();
    table
        .load_style(presets::NOTHING)
        .set_header(["lane", "client", "model", "effort"]);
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
    for column in table.column_iter_mut() {
        column.set_padding((0, 2));
    }
    writeln!(std::io::stdout().lock(), "{}", table.trim_fmt()).context("cannot print the lanes")
}
