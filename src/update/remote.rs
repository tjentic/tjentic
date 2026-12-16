//! The URL an install's source is at, which may hold a password or token: `git` and `cargo` get
//! all of it, and whatever TJ prints leaves those out.

use std::{ffi::OsStr, fmt};

use thiserror::Error;
use url::Position;

/// The text isn't the URL of a source.
#[derive(Debug, Error)]
pub enum ParseError {
    /// It isn't a URL.
    #[error(transparent)]
    Url(url::ParseError),
    /// It has no host or path, as `me:token` has none.
    #[error("it has no host or path")]
    Opaque,
}

/// A source's URL. It prints, in `Debug` too, without its password, and without its user name,
/// which may be a token, unless it is an SSH URL, which needs the name to connect.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Url(url::Url);

impl Url {
    pub(super) fn parse(text: &str) -> Result<Self, ParseError> {
        let url = url::Url::parse(text).map_err(ParseError::Url)?;
        if url.cannot_be_a_base() {
            return Err(ParseError::Opaque);
        }
        Ok(Self(url))
    }

    /// The whole URL, with its user name and password, only for a command that connects to it.
    pub(super) fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0[..Position::BeforeUsername])?;
        if matches!(self.0.scheme(), "ssh" | "git+ssh") && !self.0.username().is_empty() {
            write!(f, "{}@", self.0.username())?;
        }
        f.write_str(&self.0[Position::BeforeHost..])
    }
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Url({self})")
    }
}

/// An argument of a `git` or `cargo` command. It prints as [`Url`] does.
#[derive(Debug, Clone, Copy)]
pub(super) enum Argument<'a> {
    Plain(&'a OsStr),
    Url(&'a Url),
}

impl<'a> Argument<'a> {
    pub(super) fn plain(text: &'a (impl AsRef<OsStr> + ?Sized)) -> Self {
        Self::Plain(text.as_ref())
    }

    /// The argument the command gets, as [`Url::expose`] gives it.
    pub(super) fn expose(self) -> &'a OsStr {
        match self {
            Self::Plain(text) => text,
            Self::Url(url) => OsStr::new(url.expose()),
        }
    }
}

impl fmt::Display for Argument<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain(text) => text.display().fmt(f),
            Self::Url(url) => url.fmt(f),
        }
    }
}

/// `text`, which may repeat a URL or be one that can't be parsed, without any user name and
/// password. Git prints some decoded, so they may hold any character: each line loses all before
/// its last `@`, but for what comes before a URL's host.
pub(super) fn redact(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| match line.rsplit_once('@') {
            None => line.to_owned(),
            Some((before, after)) => {
                let kept = before.find("://").map_or(0, |scheme| scheme + "://".len());
                format!("{}{after}", &before[..kept])
            }
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_prints_without_its_credentials_and_exposes_them_to_a_command() {
        for (full, printed) in [
            ("https://me:s3cret@h.example/a", "https://h.example/a"),
            (
                "https://s3cret@h.example:8443/a",
                "https://h.example:8443/a",
            ),
            ("ssh://git@h.example/a", "ssh://git@h.example/a"),
            ("ssh://git:s3cret@h.example/a", "ssh://git@h.example/a"),
            ("ssh://:s3cret@h.example/a", "ssh://h.example/a"),
            (
                "git+ssh://git:s3cret@h.example/a",
                "git+ssh://git@h.example/a",
            ),
            ("https://h.example/@a/b", "https://h.example/@a/b"),
            ("file:///srv/a.git", "file:///srv/a.git"),
        ] {
            let url = Url::parse(full).unwrap();
            assert_eq!(url.to_string(), printed);
            assert_eq!(format!("{url:?}"), format!("Url({printed})"));
            assert_eq!(Argument::Url(&url).to_string(), printed);
            assert_eq!(Argument::Url(&url).expose(), full);
        }
        assert!(matches!(
            Url::parse("me:s3cret@h.example"),
            Err(ParseError::Opaque)
        ));
    }

    #[test]
    fn text_that_repeats_credentials_loses_them() {
        for (text, printed) in [
            (
                "fatal: could not read Password for 'http://s3 c'r/et@h.example': no terminal",
                "fatal: could not read Password for 'http://h.example': no terminal",
            ),
            (
                "me:s3cret@h.example: Permission denied (publickey).\nfatal: Could not read",
                "h.example: Permission denied (publickey).\nfatal: Could not read",
            ),
            (
                "git+https://me:s3cret@h.example:port/a",
                "git+https://h.example:port/a",
            ),
            (
                "fatal: '/nowhere' isn't there",
                "fatal: '/nowhere' isn't there",
            ),
        ] {
            assert_eq!(redact(text), printed);
        }
    }
}
