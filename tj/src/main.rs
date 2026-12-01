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
                format!("{error:#}").for_terminal()
            );
            ExitCode::FAILURE
        }
    }
}

/// Text shown on the developer's terminal, which may quote a file or another program.
#[ext(StrExt)]
impl str {
    /// The text with every control character escaped but tabs and line breaks, `\r\n` included,
    /// so that quoted text can't drive the terminal. No maintained crate does this: `anstream`
    /// keeps carriage returns, form feeds and C1 controls, and `uniquote` quotes one value,
    /// escaping its line breaks too.
    fn for_terminal(&self) -> String {
        let mut text = String::with_capacity(self.len());
        let mut characters = self.chars().peekable();
        while let Some(character) = characters.next() {
            let line_break = character == '\r' && characters.peek() == Some(&'\n');
            if line_break || matches!(character, '\n' | '\t') || !character.is_control() {
                text.push(character);
            } else {
                text.extend(character.escape_default());
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_and_line_breaks_are_kept() {
        let text = "a\tb\nc\r\nd";

        assert_eq!(text.for_terminal(), text);
    }

    #[test]
    fn every_other_control_character_is_escaped() {
        assert_eq!(
            "a\rb\u{1b}[2J\u{7}\u{c}\u{7f}\u{9b}\r".for_terminal(),
            r"a\rb\u{1b}[2J\u{7}\u{c}\u{7f}\u{9b}\r"
        );
    }
}
