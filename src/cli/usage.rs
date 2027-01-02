//! The `usage` command, which TJ's `usage` tool runs too: how much of each client's plan is left,
//! as a table or as JSON.

use std::{io::Write as _, thread};

use anyhow::{Context, Result};
use clap::Args;
use comfy_table::{CellAlignment, Table};
use display_full_error::DisplayFullErrorExt as _;
use serde_json::{Value, json};
use strum::VariantArray as _;
use tj::{
    agents::usage,
    domain::{
        client::Client,
        usage::{Usage, Window, ports::UnreadError},
    },
    escape::StrExt as _,
    folders::Folders,
};

use super::TableExt as _;

/// `tj usage`'s arguments.
#[derive(Args)]
pub(super) struct Arguments {
    /// Print JSON, with each reset time as RFC 3339.
    #[arg(long)]
    json: bool,
}

impl Arguments {
    /// Print what each client's plan has left.
    pub(super) fn run(&self, folders: &Folders) -> Result<()> {
        let plans = Plans::read(folders);
        let text = if self.json {
            plans.json().to_string()
        } else {
            plans.text()
        };
        writeln!(std::io::stdout().lock(), "{text}").context("cannot print the usage")
    }
}

/// What each client says of its plan, or why it can't.
pub(super) struct Plans(Vec<(Client, Result<Usage, UnreadError>)>);

impl Plans {
    /// Ask every client, all at once since each takes seconds.
    pub(super) fn read(folders: &Folders) -> Self {
        Self(thread::scope(|scope| {
            let asked: Vec<_> = Client::VARIANTS
                .iter()
                .map(|&client| (client, scope.spawn(move || usage::read(client, folders))))
                .collect();
            asked
                .into_iter()
                .map(|(client, answer)| {
                    let answer = answer
                        .join()
                        .expect("reading a client's usage never panics");
                    (client, answer)
                })
                .collect()
        }))
    }

    /// A row for each window, then a line for each client without any.
    fn text(&self) -> String {
        let mut table = Table::new();
        table.set_header(["client", "counts", "window", "used", "left", "resets"]);
        for column in table.column_iter_mut().skip(3).take(2) {
            column.set_cell_alignment(CellAlignment::Right);
        }
        let mut without = Vec::new();
        for (client, answer) in &self.0 {
            match answer {
                Ok(usage) if usage.windows.is_empty() => {
                    without.push(format!("{client}: it named no window of a plan"));
                }
                Ok(usage) => {
                    for window in &usage.windows {
                        table.add_row([
                            client.to_string(),
                            window.counted().visible(),
                            window.period.to_string().visible(),
                            format!("{}%", window.used.percent()),
                            format!("{}%", window.used.left()),
                            window.resets.map_or_else(
                                || "not given".to_owned(),
                                |at| at.format("%a %-d %b, %H:%M").to_string(),
                            ),
                        ]);
                    }
                }
                Err(unread) => without.push(format!("{client}: {}", unread.why()).for_terminal()),
            }
        }
        let windows = (!table.is_empty()).then(|| table.aligned());
        windows
            .into_iter()
            .chain((!without.is_empty()).then(|| without.join("\n")))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// The same for a program: each client with its windows, or with why it has none.
    pub(super) fn json(&self) -> Value {
        self.0
            .iter()
            .map(|(client, answer)| match answer {
                Ok(usage) => json!({
                    "client": client.as_str(),
                    "windows": usage.windows.iter().map(WindowExt::json).collect::<Vec<_>>(),
                }),
                Err(unread) => json!({"client": client.as_str(), "error": unread.why()}),
            })
            .collect()
    }
}

/// A window as the command prints it.
#[easy_ext::ext(WindowExt)]
impl Window {
    /// What it counts.
    fn counted(&self) -> &str {
        self.counts.as_deref().unwrap_or("every model")
    }

    fn json(&self) -> Value {
        json!({
            "counts": self.counted(),
            "window": self.period.to_string(),
            "used": self.used.percent(),
            "left": self.used.left(),
            "resets": self.resets.map(|at| at.to_rfc3339()),
        })
    }
}

#[easy_ext::ext(UnreadErrorExt)]
impl UnreadError {
    /// Why the client can't say, without the client, which the output names.
    fn why(&self) -> String {
        self.source.as_ref().display_full().to_string()
    }
}
