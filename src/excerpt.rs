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
    /// user name that has no password. A password may hold an unencoded `/`, `?` or `#`, so
    /// when what comes before the first of them has a `:` outside an IPv6 address's brackets,
    /// the userinfo runs to the address's last `@`.
    fn without_userinfo(&self) -> String {
        let mut text = String::with_capacity(self.len());
        let mut rest = self;
        while let Some((before, address)) = rest.split_once("://") {
            let whole = &address[..address.find(char::is_whitespace).unwrap_or(address.len())];
            let authority = &whole[..whole.find(['/', '?', '#']).unwrap_or(whole.len())];
            let (login, host) = authority
                .rsplit_once('@')
                .map_or((None, authority), |(login, host)| (Some(login), host));
            let after_ipv6 = host
                .strip_prefix('[')
                .and_then(|literal| literal.split_once(']'))
                .map_or(host, |(_, after)| after);
            let password =
                after_ipv6.contains(':') || login.is_some_and(|login| login.contains(':'));
            let userinfo = if password {
                whole.rsplit_once('@').map(|(userinfo, _)| userinfo)
            } else {
                login
            };
            let scheme = &before[before
                .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "+-.".contains(c))
                .len()..];
            let ssh = ["ssh", "git+ssh", "ssh+git"]
                .iter()
                .any(|name| scheme.eq_ignore_ascii_case(name));
            rest = match userinfo {
                Some(userinfo) if !ssh || userinfo.contains(':') => &address[userinfo.len() + 1..],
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
            ("'ssh+git://git@h.example'", "'ssh+git://git@h.example'"),
            ("ssh+git://git:s3cret@h.example", "ssh+git://h.example"),
            ("git://git@h.example", "git://h.example"),
            (
                "unable to access 'https://me:s3/c?r#et@h.example/a.git/': rejected",
                "unable to access 'https://h.example/a.git/': rejected",
            ),
            ("ssh://git:s3/cret@h.example/a", "ssh://h.example/a"),
            (
                "https://me:P@ss/w0rd@h.example/a https://me@corp.com:pa/ss@h.example/a",
                "https://h.example/a https://h.example/a",
            ),
            ("'https://me:p]w/x@h.example/a'", "'https://h.example/a'"),
            (
                "http://[::1]/@a/b http://[::1]:80/c",
                "http://[::1]/@a/b http://[::1]:80/c",
            ),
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
