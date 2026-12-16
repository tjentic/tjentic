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

    /// The text with every `scheme://userinfo@host` address as `scheme://host`, but for an SSH
    /// user name that has no password.
    fn without_userinfo(&self) -> String {
        let mut text = String::with_capacity(self.len());
        let mut rest = self;
        while let Some((before, address)) = rest.split_once("://") {
            let end = address
                .find(|c: char| c.is_whitespace() || "/?#".contains(c))
                .unwrap_or(address.len());
            rest = match address[..end].rsplit_once('@') {
                Some((userinfo, _)) if !before.ends_with("ssh") || userinfo.contains(':') => {
                    &address[userinfo.len() + 1..]
                }
                _ => address,
            };
            text.push_str(before);
            text.push_str("://");
        }
        text + rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_userinfo_of_an_address_is_removed() {
        for (text, expected) in [
            (
                "could not read Password for 'https://s3cret@h.example': prompts disabled",
                "could not read Password for 'https://h.example': prompts disabled",
            ),
            (
                "http://me:s3'c@ret@h.example/a then ssh://me:s3cret@h.example:22",
                "http://h.example/a then ssh://h.example:22",
            ),
            ("ssh://git@h.example/a", "ssh://git@h.example/a"),
            ("git+ssh://git@h.example", "git+ssh://git@h.example"),
            (
                "https://h.example/@a/b?c=d@e",
                "https://h.example/@a/b?c=d@e",
            ),
            (
                "Their offer: umac-64@openssh.com, see https://h.example for a@b",
                "Their offer: umac-64@openssh.com, see https://h.example for a@b",
            ),
            (
                "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\ngit@h.example: denied",
                "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\ngit@h.example: denied",
            ),
        ] {
            assert_eq!(text.without_userinfo(), expected);
        }
    }
}
