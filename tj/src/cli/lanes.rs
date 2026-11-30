//! The `lanes` command: the lanes in force, as a table.

use std::io::Write;

use anyhow::{Context, Result};
use tj_listener::{
    config,
    domain::{client::Client, lane::Lane},
};

/// Print the model and effort of every lane on every client, after the user's overrides.
pub(super) fn run() -> Result<()> {
    let variable = std::env::var_os(config::File::VARIABLE);
    let ladder = config::File::locate(variable, std::env::home_dir())?.ladder()?;
    let mut rows = vec![["lane", "client", "model", "effort"].map(str::to_owned)];
    for lane in Lane::ALL {
        for client in Client::ALL {
            let setting = ladder.setting(lane, client);
            rows.push(
                [
                    lane.name(),
                    client.name(),
                    setting.family().name(),
                    setting.effort().as_str(),
                ]
                .map(str::to_owned),
            );
        }
    }
    // The last column needs no padding.
    let [lane_width, client_width, model_width] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .fold(0, usize::max)
    });
    let mut output = std::io::stdout().lock();
    for [lane, client, model, effort] in &rows {
        writeln!(
            output,
            "{lane:lane_width$}  {client:client_width$}  {model:model_width$}  {effort}"
        )
        .context("cannot print the lanes")?;
    }
    Ok(())
}
