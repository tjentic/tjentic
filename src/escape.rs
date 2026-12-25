use std::borrow::Cow;

use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup},
};

/// What text a pull request or its reviewer controls shows in place of `@`, full-width, so that
/// it mentions no one and attaches no file.
pub(crate) const INERT_AT: char = '\u{ff20}';

/// Text shown on the developer's terminal, or a name a pull request controls shown anywhere.
///
/// The binary calls it, so it is exported, and sealed so that only `str` implements it.
pub trait StrExt: sealed::Sealed {
    /// The text with every control character escaped but tabs and line breaks, `\r\n` included,
    /// so that quoted text can't drive the terminal. No maintained crate does this: `anstream`
    /// keeps carriage returns, form feeds and C1 controls, and `uniquote` quotes one value,
    /// escaping its line breaks too.
    fn for_terminal(&self) -> String;

    /// The text on one line with each character that could break, hide or reorder it escaped,
    /// as Rust writes it, `\n` or `\u{202e}`. Those are the characters of Unicode's "other"
    /// group (control, format, such as bidirectional overrides and tag characters, private-use,
    /// surrogate and unassigned), every separator but the space, a mark that starts the text,
    /// and the rest of Unicode's default-ignorable code points, which show nothing, such as
    /// variation selectors and Hangul fillers. A visible mark after another character stays, as
    /// in a decomposed `é`.
    fn visible(&self) -> String;

    /// The text as one word of a command for a POSIX shell, quoted when it holds anything but
    /// plain characters.
    fn shell_word(&self) -> String;

    /// The text as one word of a command for a person to run, quoted when it holds anything but
    /// plain characters: for PowerShell and cmd.exe on Windows, and a POSIX shell elsewhere.
    fn command_word(&self) -> String;
}

impl StrExt for str {
    fn visible(&self) -> String {
        self.chars()
            .enumerate()
            .map(|(index, c)| {
                let category = CodePointMapData::<GeneralCategory>::new().get(c);
                let hidden = CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c)
                    || GeneralCategoryGroup::Other.contains(category)
                    || (GeneralCategoryGroup::Separator.contains(category) && c != ' ')
                    || (GeneralCategoryGroup::Mark.contains(category) && index == 0);
                match c {
                    _ if !hidden => c.to_string(),
                    _ if c.is_control() => c.escape_debug().to_string(),
                    _ => c.escape_unicode().to_string(),
                }
            })
            .collect()
    }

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

    fn shell_word(&self) -> String {
        // Only a NUL can't be quoted, and no path, name or argument holds one.
        shlex::try_quote(self).map_or_else(|_| self.to_owned(), Cow::into_owned)
    }

    fn command_word(&self) -> String {
        if cfg!(windows) {
            // PowerShell and cmd.exe both read double quotes, and neither reads POSIX quoting.
            let plain = !self.is_empty()
                && self
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_+.:/\\=".contains(c));
            if plain {
                self.to_owned()
            } else {
                format!("\"{self}\"")
            }
        } else {
            self.shell_word()
        }
    }
}

mod sealed {
    pub trait Sealed {}

    impl Sealed for str {}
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
    fn only_what_could_break_hide_or_reorder_a_name_is_escaped() {
        assert_eq!(
            "a\nb\u{202e}c\u{fe0f} é\u{301}".visible(),
            "a\\nb\\u{202e}c\\u{fe0f} é\u{301}"
        );
        assert_eq!("\u{301}x".visible(), r"\u{301}x");
        assert_eq!("e\u{301}".visible(), "e\u{301}");
    }

    #[test]
    fn a_word_of_a_command_is_quoted_for_the_system_s_shells_when_it_must_be() {
        assert_eq!("tj".command_word(), "tj");
        let (folder, quoted) = if cfg!(windows) {
            (r"C:\my work", r#""C:\my work""#)
        } else {
            ("/my work", "'/my work'")
        };
        assert_eq!(folder.command_word(), quoted);
    }

    #[test]
    fn every_other_control_character_is_escaped() {
        assert_eq!(
            "a\rb\u{1b}[2J\u{7}\u{c}\u{7f}\u{9b}\r".for_terminal(),
            r"a\rb\u{1b}[2J\u{7}\u{c}\u{7f}\u{9b}\r"
        );
    }
}
