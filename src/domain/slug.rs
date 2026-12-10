use thiserror::Error;

const MAX_LEN: usize = 64;

/// A short lowercase name: ASCII letters, digits, `-` and `_`, at most 64 characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slug(String);

/// The text is not a short lowercase name.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` is not a lowercase name of letters, digits, `-` or `_` (at most 64 characters)")]
pub struct ParseError(pub String);

impl Slug {
    /// Accept a lowercase name.
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let valid = !text.is_empty()
            && text.len() <= MAX_LEN
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(ParseError(text.to_owned()))
        }
    }

    /// Borrow the name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Non-empty text with no whitespace: an identifier a provider assigns.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Token(String);

/// The text is empty or contains whitespace.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("`{0}` must be non-empty text without whitespace")]
pub(crate) struct TokenError(pub(crate) String);

impl Token {
    /// Accept non-empty text without whitespace.
    pub(crate) fn parse(text: &str) -> Result<Self, TokenError> {
        if text.is_empty() || text.chars().any(char::is_whitespace) {
            Err(TokenError(text.to_owned()))
        } else {
            Ok(Self(text.to_owned()))
        }
    }

    /// Borrow the text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Give up the text.
    pub(crate) fn into_inner(self) -> String {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_lowercase_names() {
        assert_eq!(
            Slug::parse("azure-devops").unwrap().as_str(),
            "azure-devops"
        );
        assert!(Slug::parse("handed_off").is_ok());
    }

    #[test]
    fn rejects_uppercase_spaces_and_empty() {
        assert!(Slug::parse("GitHub").is_err());
        assert!(Slug::parse("a b").is_err());
        assert!(Slug::parse("").is_err());
        assert!(Slug::parse(&"a".repeat(65)).is_err());
    }

    #[test]
    fn tokens_are_non_empty_without_whitespace() {
        assert_eq!(Token::parse("019a-x").unwrap().as_str(), "019a-x");
        assert!(Token::parse("").is_err());
        assert!(Token::parse("a b").is_err());
        assert!(Token::parse("a\tb").is_err());
    }
}
