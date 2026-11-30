//! Native listener for linked pull request workflows, the session store and recovery.
mod cli;
mod hosts;

use std::{io::Write, process::ExitCode};

use easy_ext::ext;

fn main() -> ExitCode {
    match cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // TJ shows this line to the developer; keep each cause on it.
            // A failed write is ignored, because nothing is left to report it to.
            let _ = writeln!(
                std::io::stderr().lock(),
                "{}",
                format!("{error:#}").escape_controls()
            );
            ExitCode::FAILURE
        }
    }
}

/// Text shown on the developer's terminal, which may quote a file or another program.
#[ext(StrExt)]
impl str {
    /// The text with every control character but the line break escaped, so that quoted text
    /// can't drive the terminal. No maintained crate escapes them all: `anstream` keeps carriage
    /// returns, form feeds, `DEL` and C1 controls.
    fn escape_controls(&self) -> String {
        let mut text = String::with_capacity(self.len());
        for character in self.chars() {
            if character == '\n' || !character.is_control() {
                text.push(character);
            } else {
                text.extend(character.escape_default());
            }
        }
        text
    }
}
