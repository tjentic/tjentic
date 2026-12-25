//! What a session's tab is called: the work items first, so a tab bar says who works on what,
//! then what the work is.

use super::{
    item::handoff::TabTitle,
    tracker::{Reference, Selection},
};

/// The items that start a tab's name, each as people write it, in the order the session took
/// them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Items(Vec<String>);

impl Items {
    /// `items`, where `selected` is the project's tracker.
    pub fn new<'a>(
        items: impl IntoIterator<Item = &'a Reference>,
        selected: Option<&Selection>,
    ) -> Self {
        Self(items.into_iter().map(|item| item.short(selected)).collect())
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `title` with these items at its start, and without those of `known`, the items the session
    /// has ever had, that it no longer has. `others` are the items of the other sessions in the
    /// same tab, which stay. A title that says so already is left as it is.
    pub fn name(&self, title: &str, known: &Self, others: &Self) -> String {
        let words: Vec<&str> = title.split_whitespace().collect();
        // Someone who puts a sign, such as an emoji, before the items hasn't taken them out.
        let signs = words.iter().take_while(|word| is_sign(word)).count();
        let (signs, after) = words.split_at(signs);
        let leading = after
            .iter()
            .take_while(|word| {
                Self::is_item(word) || [self, known, others].iter().any(|items| items.has(word))
            })
            .count();
        let (lead, rest) = after.split_at(leading);
        let whole = self.0.iter().all(|item| lead.contains(&item.as_str()));
        let stale = lead.iter().any(|word| known.has(word) && !self.has(word));
        if whole && !stale {
            return title.to_owned();
        }
        let others = lead
            .iter()
            .filter(|word| !self.has(word) && !known.has(word));
        let items = self.0.iter().map(String::as_str);
        items
            .chain(others.copied())
            .chain(signs.iter().chain(rest).copied())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// `title` without those of these items that it starts with.
    pub fn strip<'a>(&self, title: &'a str) -> &'a str {
        let mut rest = title.trim_start();
        while let Some(word) = rest.split_whitespace().next()
            && self.has(word)
        {
            rest = rest[word.len()..].trim_start();
        }
        rest
    }

    /// Those of these items that `title` starts with, among any that are written as items are or
    /// are one of `known`.
    #[must_use]
    pub fn leading(&self, title: &str, known: &Self) -> Self {
        let lead = title
            .split_whitespace()
            .skip_while(|word| is_sign(word))
            .take_while(|word| Self::is_item(word) || self.has(word) || known.has(word))
            .filter(|word| self.has(word));
        Self(lead.map(str::to_owned).collect())
    }

    /// These items and then `others`.
    #[must_use]
    pub fn and(&self, others: &Self) -> Self {
        Self(self.0.iter().chain(&others.0).cloned().collect())
    }

    fn has(&self, word: &str) -> bool {
        self.0.iter().any(|item| item == word)
    }

    /// Whether `word` is written as an item is, such as `#620` or `widget#14`.
    fn is_item(word: &str) -> bool {
        word.rsplit_once('#')
            .is_some_and(|(_, id)| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
    }
}

/// What a client calls its window, `title`, without the sign of what it is doing that it puts
/// first.
pub fn unsigned(title: &str) -> &str {
    let mut rest = title.trim_start();
    while let Some(word) = rest.split_whitespace().next()
        && is_sign(word)
    {
        rest = rest[word.len()..].trim_start();
    }
    rest
}

/// Whether `word` says nothing, as an emoji does.
fn is_sign(word: &str) -> bool {
    !word.chars().any(char::is_alphanumeric)
}

/// As many of `text`'s first words as a tab title holds, such as of a conversation's first
/// prompt.
pub fn brief(text: &str) -> String {
    let mut title = String::new();
    for word in text.split_whitespace().take(TabTitle::WORDS) {
        let space = usize::from(!title.is_empty());
        let left = TabTitle::CHARACTERS - title.chars().count();
        if word.chars().count() + space > left {
            // A first word too long for a title still says something.
            if title.is_empty() {
                title.extend(word.chars().take(left));
            }
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(texts: &[&str]) -> Items {
        let selected = Selection::new("github", "github.com/paper/widget").unwrap();
        let items: Vec<Reference> = texts
            .iter()
            .map(|text| Reference::parse(text, Some(&selected)).unwrap())
            .collect();
        Items::new(&items, Some(&selected))
    }

    #[test]
    fn a_name_starts_with_each_item_as_people_write_it() {
        let items = items(&[
            "#620",
            "https://github.com/paper/press/issues/14",
            "https://dev.azure.com/paper/_workitems/edit/7",
            "https://tracker.example/browse/KEY-3",
        ]);

        let none = Items::default();
        let name = items.name("Fix it", &items, &none);

        assert_eq!(name, "#620 press#14 AB#7 KEY-3 Fix it");
        assert_eq!(items.name(&name, &items, &none), name);
        assert_eq!(items.strip(&name), "Fix it");
        assert_eq!(
            items.name("Fix #620", &items, &none),
            "#620 press#14 AB#7 KEY-3 Fix #620"
        );
    }

    #[test]
    fn a_name_loses_only_the_items_the_session_had() {
        let (had, has) = (items(&["#620", "#622"]), items(&["#622"]));
        let others = Items::default();

        for (title, name) in [
            ("#620 #622 Fix it", "#622 Fix it"),
            // A sign someone put in the name is theirs.
            ("\u{1f680} Fix it", "#622 \u{1f680} Fix it"),
            ("\u{1f680} #622 Fix it", "\u{1f680} #622 Fix it"),
            ("Fix #622", "#622 Fix #622"),
            ("C#12 upgrade", "#622 C#12 upgrade"),
            // Another session in the same tab puts its own there, and each leaves the other's.
            ("#7 Fix it", "#622 #7 Fix it"),
            ("#7 #622 Fix it", "#7 #622 Fix it"),
        ] {
            assert_eq!(has.name(title, &had, &others), name);
        }
        let none = Items::default();
        assert_eq!(none.name("#620 #622 Fix it", &had, &others), "Fix it");
        assert_eq!(none.name("#1  Fix it", &had, &others), "#1  Fix it");
    }

    #[test]
    fn two_sessions_in_one_tab_settle_on_one_name_however_their_items_are_written() {
        let [first, second] = ["KEY-3", "KEY-4"]
            .map(|key| items(&[&format!("https://tracker.example/browse/{key}")]));

        let name = second.name("KEY-3 Fix it", &second, &first);

        assert_eq!(name, "KEY-4 KEY-3 Fix it");
        assert_eq!(first.name(&name, &first, &second), name);
        assert_eq!(first.leading(&name, &second), first);
        // The word further on is part of the name.
        let none = Items::default();
        assert_eq!(first.leading("Fix KEY-3", &second), none);
        assert_eq!(first.name("Fix KEY-3", &first, &second), "KEY-3 Fix KEY-3");
    }

    #[test]
    fn a_client_s_sign_is_not_part_of_what_it_calls_its_window() {
        assert_eq!(unsigned("\u{2733} Fix it"), "Fix it");
        assert_eq!(unsigned("Fix it *"), "Fix it *");
        assert_eq!(unsigned("*"), "");
    }

    #[test]
    fn a_long_text_gives_its_first_whole_words() {
        assert_eq!(brief("#1 Fix it"), "#1 Fix it");
        assert_eq!(
            brief("Please read the whole\nparser and fix it"),
            "Please read the whole parser and"
        );
        assert_eq!(
            brief("Understanding internationalisation bugs"),
            "Understanding"
        );
        assert_eq!(brief(&"x".repeat(40)), "x".repeat(32));
    }
}
