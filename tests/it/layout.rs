//! Only an agent's own files name it, and only `terminal/` and `app/` name a terminal or an app, so
//! a new one is added without touching what every agent shares.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tj::agents::Agents;

/// The terminals and apps TJ has a file for.
const PLACES: [&str; 4] = ["ghostty", "kitty", "tmux", "t3code"];

/// Every Rust file under `folder`.
fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The lines of `text` that are code, numbered: not a comment, and not the unit tests at its end.
fn code(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines()
        .take_while(|line| *line != "mod tests {")
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .map(|(index, line)| (index + 1, line))
}

/// The lines of `src/` for which `names` holds, outside the files whose path `own` accepts.
fn lines_naming(names: impl Fn(&str) -> bool, own: impl Fn(&str) -> bool) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&source, &mut files);
    files.sort();
    let mut found = Vec::new();
    for file in files {
        let path = file.strip_prefix(&source).unwrap().to_str().unwrap();
        let path = path.replace('\\', "/");
        if own(&path) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        for (number, line) in code(&text) {
            let declares = line.trim_end().ends_with(';') && line.contains("mod ");
            let lists = path == "agents.rs" && line.starts_with("static BUILT_IN");
            if !declares && !lists && names(&line.replace(".claude-plugin", "")) {
                found.push(format!("{path}:{number}: {}", line.trim()));
            }
        }
    }
    found
}

/// Whether `path` is in a folder called `name` or is the file `name.rs`.
fn belongs_to(path: &str, name: &str) -> bool {
    path.split('/')
        .any(|part| part.strip_suffix(".rs").unwrap_or(part) == name)
}

#[test]
fn an_agent_and_its_models_are_named_only_in_its_own_files() {
    let agents = Agents::built_in();
    for known in agents.known() {
        let name = known.agent.as_str();
        let found = lines_naming(
            |line| {
                line.to_lowercase().contains(name)
                    || line
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| known.models.contains(&word))
            },
            |path| belongs_to(path, name),
        );
        assert!(
            found.is_empty(),
            "{name} is named in:\n{}",
            found.join("\n")
        );
    }
}

#[test]
fn a_terminal_and_an_app_are_named_only_under_terminal_and_app() {
    let found = lines_naming(
        |line| {
            let line = line.to_lowercase();
            PLACES.iter().any(|place| line.contains(place))
        },
        |path| belongs_to(path, "terminal") || belongs_to(path, "app"),
    );
    assert!(found.is_empty(), "named in:\n{}", found.join("\n"));
}
