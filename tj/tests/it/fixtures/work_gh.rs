//! A GitHub CLI stand-in for a look: `gh repo view` names the repository in `repo` beside the
//! executable (`<id> <owner/name>`), and `gh api graphql` answers from `world`, one line per
//! fact:
//!
//! ```text
//! pull <number> <OPEN|CLOSED|MERGED> <head branch> <head oid> <head repository id> <base oid> <merge oid|-> <carried commits, comma-separated|->
//! issue <number> <OPEN|CLOSED>
//! ```
//!
//! Each call is appended to `calls`. While `signed-out` exists, every call exits with status 4.

use std::{env, fs, io::Write, process};

struct Pull {
    number: String,
    state: String,
    branch: String,
    head: String,
    origin: String,
    base: String,
    merge: String,
    commits: Vec<String>,
}

impl Pull {
    fn json(&self) -> String {
        let merge = if self.merge == "-" {
            "null".to_owned()
        } else {
            format!(r#"{{"oid":"{}"}}"#, self.merge)
        };
        format!(
            r#"{{"number":{},"state":"{}","headRefName":"{}","headRefOid":"{}","headRepository":{{"id":"{}"}},"baseRefOid":"{}","mergeCommit":{merge}}}"#,
            self.number, self.state, self.branch, self.head, self.origin, self.base
        )
    }
}

fn main() {
    let directory = env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let args: Vec<String> = env::args().skip(1).collect();
    if directory.join("signed-out").exists() {
        eprintln!("To get started with GitHub CLI, please run:  gh auth login");
        process::exit(4);
    }
    let mut calls = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("calls"))
        .unwrap();
    writeln!(calls, "{}", args.first().map_or("", String::as_str)).unwrap();
    if args.first().map(String::as_str) == Some("repo") {
        let repo = fs::read_to_string(directory.join("repo")).unwrap();
        let (id, name) = repo.trim().split_once(' ').unwrap();
        println!(r#"{{"id":"{id}","nameWithOwner":"{name}"}}"#);
        return;
    }
    let world = fs::read_to_string(directory.join("world")).unwrap_or_default();
    let mut pulls = Vec::new();
    let mut issues = Vec::new();
    for line in world.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["pull", number, state, branch, head, origin, base, merge, commits] => {
                pulls.push(Pull {
                    number: (*number).to_owned(),
                    state: (*state).to_owned(),
                    branch: (*branch).to_owned(),
                    head: (*head).to_owned(),
                    origin: (*origin).to_owned(),
                    base: (*base).to_owned(),
                    merge: (*merge).to_owned(),
                    commits: commits
                        .split(',')
                        .filter(|c| *c != "-")
                        .map(str::to_owned)
                        .collect(),
                });
            }
            ["issue", number, state] => issues.push(((*number).to_owned(), (*state).to_owned())),
            _ => {}
        }
    }
    let mut query = String::new();
    let mut variables = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "-f" {
            let value = words.next().unwrap();
            let (name, value) = value.split_once('=').unwrap();
            if name == "query" {
                query = value.to_owned();
            } else {
                variables.push((name.to_owned(), value.to_owned()));
            }
        }
    }
    let mut fields = Vec::new();
    for (name, value) in &variables {
        if let Some(_) = name.strip_prefix('b') {
            let nodes: Vec<String> = pulls
                .iter()
                .filter(|p| p.branch == *value)
                .map(Pull::json)
                .collect();
            fields.push(format!(r#""{name}":{{"nodes":[{}]}}"#, nodes.join(",")));
        } else if name.starts_with('c') {
            let nodes: Vec<String> = pulls
                .iter()
                .filter(|p| p.commits.contains(value))
                .map(Pull::json)
                .collect();
            fields.push(format!(
                r#""{name}":{{"associatedPullRequests":{{"nodes":[{}]}}}}"#,
                nodes.join(",")
            ));
        }
    }
    // Numbers and issues are written into the query as `p0:pullRequest(number:7)`.
    for (kind, prefix) in [("pullRequest(number:", 'p'), ("issue(number:", 'i')] {
        for (start, _) in query.match_indices(kind) {
            let alias_start = query[..start].rfind(' ').unwrap() + 1;
            let alias = &query[alias_start..start - 1];
            if !alias.starts_with(prefix) {
                continue;
            }
            let rest = &query[start + kind.len()..];
            let number = &rest[..rest.find(')').unwrap()];
            let value = if prefix == 'p' {
                pulls
                    .iter()
                    .find(|p| p.number == number)
                    .map_or("null".to_owned(), Pull::json)
            } else {
                issues
                    .iter()
                    .find(|(n, _)| n == number)
                    .map_or("null".to_owned(), |(_, state)| {
                        format!(r#"{{"state":"{state}"}}"#)
                    })
            };
            fields.push(format!(r#""{alias}":{value}"#));
        }
    }
    println!(r#"{{"data":{{"repository":{{{}}}}}}}"#, fields.join(","));
}
