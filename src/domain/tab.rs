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

    /// `title` with these items at its start instead of any it started with. With none, `title`
    /// as it is.
    pub fn name(&self, title: &str) -> String {
        if self.is_empty() {
            return title.to_owned();
        }
        let items = self.0.iter().map(String::as_str);
        items.chain(self.words(title)).collect::<Vec<_>>().join(" ")
    }

    /// What `title` says the work is, in as many of its words as a tab title holds.
    pub fn brief(&self, title: &str) -> String {
        if self.is_empty() {
            return brief(title.split_whitespace());
        }
        brief(self.words(title))
    }

    /// The words of `title` after the items it starts with, and the sign a client puts first of
    /// what it is doing.
    fn words<'a>(&'a self, title: &'a str) -> impl Iterator<Item = &'a str> {
        title.split_whitespace().skip_while(|word| {
            Self::is_item(word)
                || self.0.iter().any(|item| item == word)
                || !word.chars().any(char::is_alphanumeric)
        })
    }

    /// Whether `word` is written as an item is, such as `#620` or `widget#14`.
    fn is_item(word: &str) -> bool {
        word.rsplit_once('#')
            .is_some_and(|(_, id)| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
    }
}

/// As many of `words` as a tab title holds.
fn brief<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut title = String::new();
    for word in words.take(TabTitle::WORDS) {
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

        assert_eq!(items.name("Fix it"), "#620 press#14 AB#7 KEY-3 Fix it");
    }

    #[test]
    fn a_name_takes_the_place_of_the_items_and_the_sign_a_title_started_with() {
        let items = items(&["#620", "#622"]);

        for title in [
            "Fix C# #9",
            "#620 Fix C# #9",
            "\u{2733} Fix C# #9",
            "#1 x#2 Fix C# #9",
        ] {
            assert_eq!(items.name(title), "#620 #622 Fix C# #9");
        }
        assert_eq!(items.name("#620 #622"), "#620 #622");
        assert_eq!(Items::default().name("#1 Fix"), "#1 Fix");
    }

    #[test]
    fn a_long_text_gives_its_first_whole_words() {
        let (some, none) = (items(&["#620"]), Items::default());

        assert_eq!(some.brief("#1 #620 Fix it"), "Fix it");
        assert_eq!(none.brief("#1 Fix it"), "#1 Fix it");
        assert_eq!(
            none.brief("Please read the whole\nparser and fix it"),
            "Please read the whole parser and"
        );
        assert_eq!(
            none.brief("Understanding internationalisation bugs"),
            "Understanding"
        );
        assert_eq!(none.brief(&"x".repeat(40)), "x".repeat(32));
    }
}
