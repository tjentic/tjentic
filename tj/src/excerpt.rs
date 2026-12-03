use easy_ext::ext;
use unicode_truncate::UnicodeTruncateStr;

/// The most columns of another program's text an error message quotes.
pub(crate) const LIMIT: usize = 500;

/// Any text, as an error message quotes it.
#[ext(StrExt)]
pub(crate) impl str {
    /// The text on one line, cut to [`LIMIT`] columns.
    fn brief(&self) -> String {
        let line = self.one_line();
        let (cut, _) = line.unicode_truncate(LIMIT);
        if cut.len() < line.len() {
            format!("{cut}...")
        } else {
            line
        }
    }

    /// The text on one line, each run of whitespace one space.
    fn one_line(&self) -> String {
        self.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}
