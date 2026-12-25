use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_with::{DefaultOnError, serde_as};
use uuid::Uuid;

use super::{Profile, ReadError};
use crate::domain::{
    client::{Client, Effort, Family},
    lane::Setting,
    session::spent::{Spent, Tokens},
};

/// Where every saved conversation's transcript is, to read what several of them spent.
#[derive(Debug)]
pub struct Transcripts(HashMap<Uuid, Vec<PathBuf>>);

/// A line that holds part of a reply, with what the whole reply used so far.
#[serde_as]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    is_sidechain: bool,
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    effort: Option<String>,
    message: Reply,
}

#[serde_as]
#[derive(Deserialize)]
struct Reply {
    id: String,
    #[serde(default)]
    #[serde_as(as = "DefaultOnError")]
    model: Option<String>,
    usage: Usage,
}

#[serde_as]
#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    /// What it read that the cache neither had nor took.
    #[serde(rename = "input_tokens")]
    #[serde_as(as = "DefaultOnError")]
    uncached: u64,
    /// What it read that the cache took.
    #[serde(rename = "cache_creation_input_tokens")]
    #[serde_as(as = "DefaultOnError")]
    kept: u64,
    #[serde(rename = "cache_read_input_tokens")]
    #[serde_as(as = "DefaultOnError")]
    cached: u64,
    #[serde(rename = "output_tokens")]
    #[serde_as(as = "DefaultOnError")]
    written: u64,
}

impl Line {
    /// Each such line of the transcript at `path`.
    fn read(path: &Path, mut each: impl FnMut(Self)) -> Result<(), ReadError> {
        let failed = |error| ReadError::io(path, error);
        let file = File::open(path).map_err(failed)?;
        for line in BufReader::new(file).split(b'\n') {
            if let Ok(line) = serde_json::from_slice(&line.map_err(failed)?) {
                each(line);
            }
        }
        Ok(())
    }

    /// The model and effort it ran on.
    fn setting(&self) -> Option<Setting> {
        let family = Family::of_model(self.message.model.as_deref()?, Client::Claude)?;
        let effort = Effort::new(self.effort.clone()?).ok()?;
        Some(Setting::new(family, effort))
    }

    fn tokens(&self) -> Tokens {
        let usage = &self.message.usage;
        Tokens {
            new: usage.uncached + usage.kept,
            cached: usage.cached,
            written: usage.written,
        }
    }
}

impl Profile {
    /// Where every conversation's transcript is now.
    pub fn every_transcript(&self) -> Result<Transcripts, ReadError> {
        let mut found: HashMap<Uuid, Vec<PathBuf>> = HashMap::new();
        for (id, path) in self.transcripts()? {
            found.entry(id).or_default().push(path);
        }
        Ok(Transcripts(found))
    }
}

impl Transcripts {
    /// What the conversation `id`, which descends from each of `originals` as a copy, spent itself. `None`
    /// when Claude has no record of it.
    pub fn spent(&self, id: Uuid, originals: &[Uuid]) -> Result<Option<Spent>, ReadError> {
        let Some(paths) = self.0.get(&id) else {
            return Ok(None);
        };
        // Claude writes what it copies into the copy's own transcript, under the same IDs.
        let mut copied = HashSet::new();
        for path in originals.iter().filter_map(|id| self.0.get(id)).flatten() {
            Line::read(path, |line| {
                copied.insert(line.message.id);
            })?;
        }
        // A reply has a line for each of its parts, whose last has all it used.
        let mut replies: Vec<(Option<Setting>, Tokens)> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        for path in paths {
            Line::read(path, |line| {
                if line.is_sidechain || copied.contains(&line.message.id) {
                    return;
                }
                let reply = (line.setting(), line.tokens());
                let new = replies.len();
                let place = *places.entry(line.message.id).or_insert(new);
                if place == new {
                    replies.push(reply);
                } else {
                    replies[place] = reply;
                }
            })?;
        }
        let mut spent = Spent::default();
        for (setting, tokens) in replies {
            spent.add(setting, tokens);
        }
        Ok(Some(spent))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::*;

    fn reply(id: &str, model: &str, written: u64) -> Value {
        json!({"type": "assistant", "effort": "high", "message": {"id": id, "model": model,
            "usage": {"input_tokens": 1, "cache_creation_input_tokens": 20,
                "cache_read_input_tokens": 300, "output_tokens": written}}})
    }

    #[test]
    fn a_conversation_spent_each_of_its_own_replies_once_and_a_copy_none_of_its_original_s() {
        let root = tempfile::tempdir().unwrap();
        let profile = Profile::new(root.path().to_path_buf());
        let (original, copy) = (Uuid::new_v4(), Uuid::new_v4());
        let save = |id: Uuid, lines: &[Value]| {
            let folder = root.path().join("projects/p");
            fs::create_dir_all(&folder).unwrap();
            let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
            fs::write(folder.join(format!("{id}.jsonl")), lines.join("\n")).unwrap();
        };
        let mut aside = reply("aside", "claude-opus-5-6", 9);
        aside["isSidechain"] = json!(true);
        let said = [
            json!({"type": "user", "message": {"content": "go"}}),
            // Two parts of one reply, with another's between them.
            reply("one", "claude-opus-5-6", 4),
            reply("two", "claude-sonnet-5-6", 50),
            reply("one", "claude-opus-5-6", 5),
            reply("three", "claude-opus-5-6", 600),
            reply("other", "someone-elses", 7),
            aside,
        ];
        save(original, &said);
        let own = reply("four", "claude-sonnet-5-6", 8);
        save(copy, &[&said[..], &[own]].concat());
        let transcripts = profile.every_transcript().unwrap();
        let spent = |id: Uuid, originals: &[Uuid]| {
            let spent = transcripts.spent(id, originals).unwrap()?;
            let each = spent.each().iter();
            Some(
                each.map(|(setting, tokens)| {
                    let setting = setting.as_ref().map(ToString::to_string);
                    (setting, tokens.new, tokens.cached, tokens.written)
                })
                .collect::<Vec<_>>(),
            )
        };

        let (opus, sonnet) = (
            Some("Opus, high".to_owned()),
            Some("Sonnet, high".to_owned()),
        );
        assert_eq!(
            spent(original, &[]),
            Some(vec![
                (opus, 42, 600, 605),
                (sonnet.clone(), 21, 300, 50),
                (None, 21, 300, 7)
            ])
        );
        assert_eq!(spent(copy, &[original]), Some(vec![(sonnet, 21, 300, 8)]));
        assert_eq!(spent(Uuid::new_v4(), &[]), None);
    }
}
