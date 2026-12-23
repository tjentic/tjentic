//! Just enough JSON for the GitHub CLI stand-ins, which `rustc` compiles without any crate.

use std::fmt::{self, Write as _};

#[derive(Debug, Clone)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

pub fn text(value: &str) -> Json {
    Json::Text(value.to_owned())
}

pub fn object<const N: usize>(entries: [(&str, Json); N]) -> Json {
    Json::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

impl Json {
    /// Read `source`, which must be valid JSON.
    pub fn parse(source: &str) -> Self {
        let chars: Vec<char> = source.chars().collect();
        Self::value(&chars, &mut 0)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn set(&mut self, key: &str, value: Json) {
        let Self::Object(entries) = self else {
            panic!("only an object has keys");
        };
        match entries.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => entry.1 = value,
            None => entries.push((key.to_owned(), value)),
        }
    }

    #[allow(dead_code, reason = "only the item stand-in reads text")]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn items(&self) -> &[Json] {
        match self {
            Self::Array(items) => items,
            _ => &[],
        }
    }

    fn skip(chars: &[char], at: &mut usize) {
        while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
            *at += 1;
        }
    }

    fn expect(chars: &[char], at: &mut usize, wanted: char) {
        Self::skip(chars, at);
        assert_eq!(chars[*at], wanted, "invalid JSON at {at}");
        *at += 1;
    }

    /// Whether the next character closes the list or object, which it then passes; a comma
    /// before the next entry is passed too.
    fn closed(chars: &[char], at: &mut usize, close: char) -> bool {
        Self::skip(chars, at);
        if chars[*at] == ',' {
            *at += 1;
            Self::skip(chars, at);
        }
        let closed = chars[*at] == close;
        *at += usize::from(closed);
        closed
    }

    fn value(chars: &[char], at: &mut usize) -> Self {
        Self::skip(chars, at);
        match chars[*at] {
            '"' => Self::Text(Self::string(chars, at)),
            '[' => {
                *at += 1;
                let mut items = Vec::new();
                while !Self::closed(chars, at, ']') {
                    items.push(Self::value(chars, at));
                }
                Self::Array(items)
            }
            '{' => {
                *at += 1;
                let mut entries = Vec::new();
                while !Self::closed(chars, at, '}') {
                    let key = Self::string(chars, at);
                    Self::expect(chars, at, ':');
                    entries.push((key, Self::value(chars, at)));
                }
                Self::Object(entries)
            }
            _ => {
                let start = *at;
                while chars
                    .get(*at)
                    .is_some_and(|c| !c.is_whitespace() && !",]}".contains(*c))
                {
                    *at += 1;
                }
                match chars[start..*at].iter().collect::<String>().as_str() {
                    "null" => Self::Null,
                    "true" => Self::Bool(true),
                    "false" => Self::Bool(false),
                    number => Self::Number(number.to_owned()),
                }
            }
        }
    }

    fn string(chars: &[char], at: &mut usize) -> String {
        Self::expect(chars, at, '"');
        let mut out = String::new();
        loop {
            let c = chars[*at];
            *at += 1;
            match c {
                '"' => return out,
                '\\' => {
                    let escaped = chars[*at];
                    *at += 1;
                    match escaped {
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code: String = chars[*at..*at + 4].iter().collect();
                            *at += 4;
                            let code = u32::from_str_radix(&code, 16).unwrap();
                            out.push(char::from_u32(code).unwrap());
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
    }
}

fn quote(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_char('"')?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if (c as u32) < 0x20 => write!(f, "\\u{:04x}", c as u32)?,
            c => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

/// One line of compact JSON.
impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(number) => f.write_str(number),
            Self::Text(text) => quote(f, text),
            Self::Array(items) => {
                f.write_char('[')?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_char(']')
            }
            Self::Object(entries) => {
                f.write_char('{')?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_char(',')?;
                    }
                    quote(f, key)?;
                    write!(f, ":{value}")?;
                }
                f.write_char('}')
            }
        }
    }
}
