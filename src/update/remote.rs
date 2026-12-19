//! The URL an install's source is at. It holds no credential, so TJ can print it and give it to
//! `git` and `cargo`, whose output TJ doesn't control.

use std::fmt;

use thiserror::Error;

/// The text isn't a source's URL.
#[derive(Debug, Error)]
pub enum ParseError {
    /// It isn't a URL.
    #[error(transparent)]
    Url(url::ParseError),
    /// It has no host or path, as `me:token` has none.
    #[error("it has no host or path")]
    Opaque,
    /// It holds a password, or a user name, which can be a token, on anything but SSH.
    #[error("it holds a credential")]
    Credential,
}

/// A source's URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Url(String);

impl Url {
    pub(super) fn parse(text: &str) -> Result<Self, ParseError> {
        let url = url::Url::parse(text).map_err(ParseError::Url)?;
        if url.cannot_be_a_base() {
            return Err(ParseError::Opaque);
        }
        let ssh = matches!(url.scheme(), "ssh" | "git+ssh" | "ssh+git");
        if url.password().is_some() || !(ssh || url.username().is_empty()) {
            return Err(ParseError::Credential);
        }
        Ok(Self(url.into()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_ssh_user_name_is_allowed_before_the_host() {
        for (text, allowed) in [
            ("https://h.example/@a/b", true),
            ("file:///srv/a.git", true),
            ("ssh://git@h.example/a", true),
            ("git+ssh://git@h.example/a", true),
            ("ssh+git://git@h.example/a", true),
            ("ssh+git://git:s3cret@h.example/a", false),
            ("ssh://git:s3cret@h.example/a", false),
            ("ssh://:s3cret@h.example/a", false),
            ("https://s3cret@h.example/a", false),
            ("https://me:s3cret@h.example/a", false),
        ] {
            match Url::parse(text) {
                Ok(url) => assert!(allowed && url.as_str() == text, "{text}"),
                Err(error) => assert!(
                    !allowed && matches!(error, ParseError::Credential),
                    "{text}: {error}"
                ),
            }
        }
    }
}
