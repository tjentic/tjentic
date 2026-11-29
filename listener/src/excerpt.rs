use easy_ext::ext;
use unicode_truncate::UnicodeTruncateStr;

/// The most columns of another program's text an error message quotes.
pub(crate) const LIMIT: usize = 500;

/// Text another program or service wrote to explain a failure.
#[ext(StrExt)]
pub(crate) impl str {
    /// The text on one line, cut to [`LIMIT`] columns.
    fn brief(&self) -> String {
        let line = self.split_whitespace().collect::<Vec<_>>().join(" ");
        let (cut, _) = line.unicode_truncate(LIMIT);
        if cut.len() < line.len() {
            format!("{cut}...")
        } else {
            line
        }
    }
}
