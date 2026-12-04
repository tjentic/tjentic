//! A GitHub CLI stand-in for a look: `gh repo view` names the repository in `repo` beside the
//! executable (`<id> <owner/name>`), and `gh api graphql` answers from `world`, one line per
//! fact:
//!
//! ```text
//! pull <number> <OPEN|CLOSED|MERGED> <head branch> <head oid> <head repository id> <base oid> <merge oid|-> <carried commits, comma-separated|-> [<base repository id> [<merged at>]]
//! issue <number> <OPEN|CLOSED>
//! default <oid>
//! ```
//!
//! A pull request's base repository is the one `repo` names unless given. It checks each query
//! as GitHub does: a fragment must be both defined and used, and a list asks for at most 100.
//! It also holds TJ to its own bounds: the query comes on standard input (`-F query=@-`), never
//! as an argument, and asks about at most 50 things.
//! Like GitHub, it lists a branch's or commit's pull requests newest first, by number here, and
//! says whether more follow; a branch's are those into the repository, a commit's any in its
//! fork network. A pull request or issue it has no record of is null with a `NOT_FOUND` error
//! beside the rest of the answer, and the CLI then exits with status 1, as `gh` does.
//!
//! While `during` exists, the first `gh api` call runs the command it holds, one argument a
//! line, then deletes it, standing for something done while TJ waits on GitHub.
//!
//! Each call is appended to `calls`, followed by an `asked <value>` line for each branch or
//! commit it asks about, `asked issue <number>` for each issue and `asked default` when it asks
//! which commit the default branch names, which `default` answers. While `signed-out` exists, every call exits with status 4.
//!
//! A query for repositories' IDs answers from `repo` and from `renamed`, one `<owner/name> <id>`
//! a line for a name a repository had before a rename, and appends `asked repository
//! <owner/name>` for each; a name neither holds is `NOT_FOUND`.
//!
//! A call run with any of `GIT_DIR`, `GIT_WORK_TREE`, `GIT_COMMON_DIR` or `GH_REPO` set appends
//! `env <name>` for each, as the real CLI would follow them to another repository, and
//! `gh repo view` appends `cwd <folder>`, the folder it ran in. While `hang` exists, a call
//! writes its process ID to `hung` and waits ten minutes, as a call on a stalled network does.

use std::{
    env, fs,
    io::{Read, Write},
    process::{self, Command},
};

struct Pull {
    number: u32,
    state: String,
    branch: String,
    head: String,
    origin: String,
    base: String,
    merge: String,
    commits: Vec<String>,
    into: String,
    merged_at: String,
}

impl Pull {
    fn json(&self) -> String {
        let (merge, merged_at) = if self.merge == "-" {
            ("null".to_owned(), "null".to_owned())
        } else {
            (
                format!(r#"{{"oid":"{}"}}"#, self.merge),
                format!(r#""{}""#, self.merged_at),
            )
        };
        format!(
            r#"{{"number":{},"state":"{}","headRefName":"{}","headRefOid":"{}","headRepository":{{"id":"{}"}},"baseRepository":{{"id":"{}"}},"baseRefOid":"{}","mergeCommit":{merge},"mergedAt":{merged_at}}}"#,
            self.number, self.state, self.branch, self.head, self.origin, self.into, self.base
        )
    }
}

/// Refuse the query as GitHub does, printing its answer, and exit as `gh` does.
fn refuse(message: &str) -> ! {
    println!(r#"{{"errors":[{{"message":"{message}"}}]}}"#);
    eprintln!("gh: {message}");
    process::exit(1);
}

/// A list of `pulls`, newest first, cut to `page`.
fn listed(mut pulls: Vec<&Pull>, page: usize, paged: bool) -> String {
    pulls.sort_by_key(|p| std::cmp::Reverse(p.number));
    let more = pulls.len() > page;
    let nodes: Vec<String> = pulls.into_iter().take(page).map(Pull::json).collect();
    let info = if paged {
        format!(r#""pageInfo":{{"hasNextPage":{more}}},"#)
    } else {
        String::new()
    };
    format!(r#"{{{info}"nodes":[{}]}}"#, nodes.join(","))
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
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GH_REPO"] {
        if env::var_os(name).is_some() {
            writeln!(calls, "env {name}").unwrap();
        }
    }
    if directory.join("hang").exists() {
        fs::write(directory.join("hung"), process::id().to_string()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
    let repo = fs::read_to_string(directory.join("repo")).unwrap();
    let (here, name) = repo.trim().split_once(' ').unwrap();
    if args.first().map(String::as_str) == Some("repo") {
        let cwd = env::current_dir().unwrap();
        writeln!(calls, "cwd {}", cwd.display()).unwrap();
        println!(r#"{{"id":"{here}","nameWithOwner":"{name}"}}"#);
        return;
    }
    // Something done while TJ waits on GitHub: the command in `during`, one argument a line,
    // run once before the first answer.
    if let Ok(during) = fs::read_to_string(directory.join("during")) {
        fs::remove_file(directory.join("during")).unwrap();
        let mut words = during.lines();
        let status = Command::new(words.next().unwrap())
            .args(words)
            .stdout(process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "the command run during the look failed");
    }
    let world = fs::read_to_string(directory.join("world")).unwrap_or_default();
    let mut pulls = Vec::new();
    let mut issues = Vec::new();
    let mut default = None;
    for line in world.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["pull", number, state, branch, head, origin, base, merge, commits, rest @ ..] => {
                pulls.push(Pull {
                    number: number.parse().unwrap(),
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
                    into: rest.first().map_or(here, |r| *r).to_owned(),
                    merged_at: rest
                        .get(1)
                        .map_or("2026-12-03T12:00:00Z", |r| *r)
                        .to_owned(),
                });
            }
            ["issue", number, state] => issues.push(((*number).to_owned(), (*state).to_owned())),
            ["default", oid] => default = Some((*oid).to_owned()),
            _ => {}
        }
    }
    let mut query = String::new();
    let mut variables = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let value = match word.as_str() {
            "-f" | "-F" => words.next().unwrap(),
            _ => continue,
        };
        let (name, value) = value.split_once('=').unwrap();
        match (word.as_str(), name, value) {
            ("-F", "query", "@-") => {
                std::io::stdin().read_to_string(&mut query).unwrap();
            }
            (_, "query", _) => refuse("TJ passed the query as an argument"),
            _ => variables.push((name.to_owned(), value.to_owned())),
        }
    }
    // A query for repositories' IDs, as `r0:repository(owner:"o",name:"n"){id}`, answered
    // from `renamed`, one `<owner/name> <id>` a line, and `repo`, as GitHub follows a rename.
    if query.contains(":repository(owner:\"") {
        let count = query.matches(":repository(owner:").count();
        if count > 50 {
            refuse(&format!("TJ asked about {count} things in one request"));
        }
        let renamed = fs::read_to_string(directory.join("renamed")).unwrap_or_default();
        let mut fields = Vec::new();
        let mut errors = Vec::new();
        for (start, _) in query.match_indices(":repository(owner:\"") {
            let alias = &query[query[..start].rfind(' ').unwrap() + 1..start];
            let rest = &query[start + ":repository(owner:\"".len()..];
            let owner = &rest[..rest.find('"').unwrap()];
            let rest = &rest[rest.find("name:\"").unwrap() + "name:\"".len()..];
            let named = format!("{owner}/{}", &rest[..rest.find('"').unwrap()]);
            writeln!(calls, "asked repository {named}").unwrap();
            let id = if named.eq_ignore_ascii_case(name) {
                Some(here.to_owned())
            } else {
                renamed.lines().find_map(|line| {
                    let (old, id) = line.split_once(' ')?;
                    old.eq_ignore_ascii_case(&named).then(|| id.to_owned())
                })
            };
            match id {
                Some(id) => fields.push(format!(r#""{alias}":{{"id":"{id}"}}"#)),
                None => {
                    fields.push(format!(r#""{alias}":null"#));
                    errors.push(format!(
                        r#"{{"type":"NOT_FOUND","path":["{alias}"],"message":"Could not resolve to a Repository with the name '{named}'."}}"#
                    ));
                }
            }
        }
        let data = format!(r#""data":{{{}}}"#, fields.join(","));
        if errors.is_empty() {
            println!("{{{data}}}");
        } else {
            println!(r#"{{{data},"errors":[{}]}}"#, errors.join(","));
            eprintln!("gh: not found");
            process::exit(1);
        }
        return;
    }
    let aliases = variables
        .iter()
        .filter(|(name, _)| name.starts_with('b') || name.starts_with('c'))
        .count()
        + query.matches("(number:").count();
    if aliases > 50 {
        refuse(&format!("TJ asked about {aliases} things in one request"));
    }
    for (name, value) in &variables {
        if name.starts_with('b') || name.starts_with('c') {
            writeln!(calls, "asked {value}").unwrap();
        }
    }
    match (query.contains("fragment pull on"), query.contains("...pull")) {
        (true, false) => refuse("Fragment pull was defined, but not used"),
        (false, true) => refuse("Fragment pull was used, but not defined"),
        _ => {}
    }
    let mut page = 100;
    for (start, _) in query.match_indices("first:") {
        let digits: String = query[start + 6..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        page = digits.parse().unwrap();
        if page > 100 {
            refuse(&format!(
                "Requesting {page} records on the connection exceeds the `first` limit of 100 records."
            ));
        }
    }
    let paged = query.contains("pageInfo{hasNextPage}");
    let mut fields = Vec::new();
    let mut errors = Vec::new();
    for (name, value) in &variables {
        if name.starts_with('b') {
            let found = pulls
                .iter()
                .filter(|p| p.branch == *value && p.into == here)
                .collect();
            fields.push(format!(r#""{name}":{}"#, listed(found, page, paged)));
        } else if name.starts_with('c') {
            let found = pulls.iter().filter(|p| p.commits.contains(value)).collect();
            fields.push(format!(
                r#""{name}":{{"associatedPullRequests":{}}}"#,
                listed(found, page, paged)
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
            let found = if prefix == 'p' {
                pulls
                    .iter()
                    .find(|p| p.number.to_string() == number && p.into == here)
                    .map(Pull::json)
            } else {
                writeln!(calls, "asked issue {number}").unwrap();
                issues
                    .iter()
                    .find(|(n, _)| n == number)
                    .map(|(_, state)| format!(r#"{{"state":"{state}"}}"#))
            };
            let value = found.unwrap_or_else(|| {
                let what = if prefix == 'p' { "a PullRequest" } else { "an Issue" };
                errors.push(format!(
                    r#"{{"type":"NOT_FOUND","path":["repository","{alias}"],"message":"Could not resolve to {what} with the number of {number}."}}"#
                ));
                "null".to_owned()
            });
            fields.push(format!(r#""{alias}":{value}"#));
        }
    }
    if query.contains(" d:defaultBranchRef{target{oid}}") {
        writeln!(calls, "asked default").unwrap();
        let target = default.map_or("null".to_owned(), |oid| {
            format!(r#"{{"target":{{"oid":"{oid}"}}}}"#)
        });
        fields.push(format!(r#""d":{target}"#));
    }
    let data = format!(r#""data":{{"repository":{{{}}}}}"#, fields.join(","));
    if errors.is_empty() {
        println!("{{{data}}}");
    } else {
        println!(r#"{{{data},"errors":[{}]}}"#, errors.join(","));
        eprintln!("gh: not found");
        process::exit(1);
    }
}
