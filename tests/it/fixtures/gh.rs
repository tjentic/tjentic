//! A GitHub CLI stand-in serving GitHub's issue, sub-issue, label, type and issue field REST
//! endpoints from files, for the item tests, and an issue's closing pull requests from
//! `forge.json`, the GraphQL reply a wait reads. `once-create`, `once-link` or `once-list` beside the
//! executable makes the next request of that kind `deny`, `fail` (HTTP 502), `lose` (create,
//! then lose the reply), `drop` (create without type, labels and fields, as GitHub does without
//! push access) or `pause`. `repository.json` and `fields.json` replace what the repository and
//! its owner's issue fields reply; `refuse-field-values` refuses each issue field value with a 422;
//! `labels` lists the repository's labels, one a line. `pulls.json` lists the open pull requests as
//! GraphQL's nodes, without which that query fails, and `files-N.json` the files of
//! number N as REST lists them, without which that request fails.
//! `branches.json` lists the protected branches. While `elsewhere` exists, the clone has no remote on GitHub. While a
//! `signed-out` file exists, every call, or only each call with input when the file says
//! `input`, exits with status 4 before reading it, as an unauthenticated CLI does.

mod json;

use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use json::{Json, object, text};

/// The id of the owner's Priority field.
const PRIORITY_FIELD: &str = "42";

fn now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's civil-from-days.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

fn respond(status: &str, body: &str) -> ! {
    print!("HTTP/2.0 {status}\nContent-Type: application/json\n\n{body}");
    process::exit(i32::from(!status.starts_with('2')));
}

fn once(directory: &Path, kind: &str) -> Option<String> {
    let path = directory.join(format!("once-{kind}"));
    let mode = fs::read_to_string(&path).ok()?;
    fs::remove_file(path).unwrap();
    Some(mode.trim().to_owned())
}

fn pause(directory: &Path) {
    fs::write(directory.join("posting"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(55);
    while !directory.join("release").exists() {
        assert!(Instant::now() < deadline, "the fixture was not released");
        thread::sleep(Duration::from_millis(5));
    }
}

fn issues(directory: &Path) -> Vec<(u64, String)> {
    let mut found: Vec<(u64, String)> = fs::read_dir(directory.join("issues"))
        .map(|entries| {
            entries
                .map(|entry| {
                    let path = entry.unwrap().path();
                    let number = path.file_stem().unwrap().to_str().unwrap().parse().unwrap();
                    (number, fs::read_to_string(path).unwrap())
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
}

/// The labels `names`, as an issue holds them.
fn labelled(names: &Json) -> Json {
    Json::Array(
        names
            .items()
            .iter()
            .map(|name| object([("name", name.clone())]))
            .collect(),
    )
}

/// The issue field values `values` set, as an issue holds them.
fn field_values(values: &Json) -> Json {
    Json::Array(
        values
            .items()
            .iter()
            .map(|value| {
                assert!(
                    matches!(value.get("field_id"), Some(Json::Number(id)) if id == PRIORITY_FIELD),
                    "only the Priority field is set: {value}"
                );
                let option = value.get("value").expect("a field value").clone();
                object([
                    ("issue_field_name", text("Priority")),
                    ("single_select_option", object([("name", option)])),
                ])
            })
            .collect(),
    )
}

fn main() {
    let executable = env::current_exe().unwrap();
    let directory = executable.parent().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut method = "GET".to_owned();
    let mut path = String::new();
    let mut params = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "api" | "-i" => {}
            "--hostname" | "--input" => {
                words.next();
            }
            "--method" => method = words.next().unwrap().clone(),
            "-f" | "-F" => params.push(words.next().unwrap().clone()),
            other => path = other.to_owned(),
        }
    }
    if fs::read_to_string(directory.join("signed-out")).is_ok_and(|scope| {
        scope.trim() != "input" || args.iter().any(|arg| arg == "--input")
    }) {
        eprintln!("To get started with GitHub CLI, please run:  gh auth login");
        process::exit(4);
    }
    let mut input = String::new();
    if args.iter().any(|arg| arg == "--input") {
        std::io::stdin().read_to_string(&mut input).unwrap();
    }
    let mut calls = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("calls"))
        .unwrap();
    writeln!(calls, "{method} {path} {}", params.join("&")).unwrap();
    let segments: Vec<&str> = path.split('/').collect();
    let page = params
        .iter()
        .find_map(|p| p.strip_prefix("page="))
        .unwrap_or("1");
    match (method.as_str(), segments.as_slice()) {
        (_, path)
            if directory.join("elsewhere").exists()
                && (path.contains(&"{owner}") || params.iter().any(|p| p == "owner={owner}")) =>
        {
            eprintln!(
                "error parsing \"owner\" value: none of the git remotes configured for this \
                 repository point to a known GitHub host."
            );
            process::exit(1)
        }
        // The issues in the state asked for, two to a page, which starts after the issue the
        // cursor names.
        (_, ["graphql"]) if params
 .iter()
 .any(|p| p.starts_with("states[]=") || p.contains("issues(states:OPEN")) => {
            match once(directory, "list").as_deref() {
                Some("fail") => respond("502 Bad Gateway", r#"{"message":"Server Error"}"#),
                Some("pause") => pause(directory),
                _ => {}
            }
            let closed = params.iter().any(|p| p == "states[]=CLOSED");
            let after = params
                .iter()
                .find_map(|p| p.strip_prefix("after="))
                .map_or(0, |cursor| cursor.parse().unwrap());
            let mut open: Vec<(u64, Json)> = issues(directory)
                .into_iter()
                .map(|(number, issue)| (number, Json::parse(&issue)))
                .filter(|(number, issue)| {
                    let state = issue.get("state").and_then(Json::as_str);
                    *number > after && (state == Some("closed")) == closed
                })
                .collect();
            open.sort_by_key(|(number, _)| *number);
            let more = open.len() > 2;
            open.truncate(2);
            let cursor = open.last().map_or("null".to_owned(), |(n, _)| format!("\"{n}\""));
            let nodes: Vec<String> = open
                .iter()
                .map(|(number, issue)| {
                    let field = |name| issue.get(name).unwrap().clone();
                    object([
                        ("number", Json::Number(number.to_string())),
                        ("title", field("title")),
                        ("url", field("html_url")),
                        ("body", text(issue.get("body").and_then(Json::as_str).unwrap_or(""))),
                        ("closedAt", issue.get("closed_at").cloned().unwrap_or(Json::Null)),
                    ])
                    .to_string()
                })
                .collect();
            respond(
                "200 OK",
                &format!(
                    r#"{{"data":{{"repository":{{"page":{{"nodes":[{}],"pageInfo":{{"hasNextPage":{more},"endCursor":{cursor}}}}}}}}}}}"#,
                    nodes.join(",")
                ),
            )
        }
        (_, ["graphql"]) if params.iter().any(|p| p.contains("pullRequests(states:OPEN")) => {
            let errors = r#"[{"message":"Not yours","path":["repository","page","nodes",0,"closingIssuesReferences","nodes",0]}]"#;
            match fs::read_to_string(directory.join("pulls.json")) {
                // What one entry's hidden issue adds to a reply that is whole otherwise.
                Ok(pulls) => respond(
                    "200 OK",
                    &format!(
                        r#"{{"data":{{"repository":{{"page":{{"nodes":{pulls},"pageInfo":{{"hasNextPage":false,"endCursor":null}}}}}}}},"errors":{errors}}}"#
                    ),
                ),
                Err(_) => respond("502 Bad Gateway", r#"{"message":"Server Error"}"#),
            }
        }
        ("GET", ["repos", _, _, "pulls", number, "files"]) => {
            let Ok(files) = fs::read_to_string(directory.join(format!("files-{number}.json")))
            else {
                respond("502 Bad Gateway", r#"{"message":"Server Error"}"#)
            };
            let page: usize = page.parse().unwrap();
            let files: Vec<String> = Json::parse(&files)
                .items()
                .iter()
                .skip((page - 1) * 100)
                .take(100)
                .map(ToString::to_string)
                .collect();
            respond("200 OK", &format!("[{}]", files.join(",")))
        }
        (_, ["graphql"]) => {
            print!("{}", fs::read_to_string(directory.join("forge.json")).unwrap());
            process::exit(0)
        }
        ("GET", ["repos", _, _]) => {
            let settings = fs::read_to_string(directory.join("repository.json")).unwrap_or_else(|_| {
                r#"{"default_branch":"main","has_issues":true,"permissions":{"push":true},"owner":{"type":"Organization"}}"#
                    .to_owned()
            });
            respond("200 OK", &settings)
        }
        ("GET", ["repos", _, _, "branches"]) => {
            let protected = fs::read_to_string(directory.join("branches.json"));
            respond("200 OK", &protected.unwrap_or_else(|_| "[]".to_owned()))
        }
        ("GET", ["repos", _, _, "issue-types"]) => respond(
            "200 OK",
            r#"[{"name":"Bug"},{"name":"Task"},{"name":"Feature"}]"#,
        ),
        ("GET", ["orgs", _, "issue-fields"]) => {
            let fields = fs::read_to_string(directory.join("fields.json")).unwrap_or_else(|_| {
                format!(
                    r#"[{{"id":{PRIORITY_FIELD},"name":"Priority","options":[{{"name":"P1"}},{{"name":"P2"}},{{"name":"P3"}}]}}]"#
                )
            });
            respond("200 OK", &fields)
        }
        ("GET", ["repos", _, _, "labels"]) => {
            let labels = fs::read_to_string(directory.join("labels")).unwrap_or_default();
            let list: Vec<String> = labels
                .lines()
                .filter(|_| page == "1")
                .map(|name| object([("name", text(name))]).to_string())
                .collect();
            respond("200 OK", &format!("[{}]", list.join(",")))
        }
        ("POST", ["repos", _, _, "labels"]) => {
            let label = Json::parse(&input);
            let name = label.get("name").and_then(Json::as_str).expect("a label name");
            let mut labels = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("labels"))
                .unwrap();
            writeln!(labels, "{name}").unwrap();
            respond("201 Created", &label.to_string())
        }
        ("POST", ["repos", owner, repo, "issues"]) => {
            let mode = once(directory, "create");
            match mode.as_deref() {
                Some("deny") => respond(
                    "403 Forbidden",
                    r#"{"message":"Resource not accessible by integration"}"#,
                ),
                Some("fail") => respond("502 Bad Gateway", r#"{"message":"Server Error"}"#),
                Some("pause") => pause(directory),
                _ => {}
            }
            fs::create_dir_all(directory.join("issues")).unwrap();
            let number = issues(directory).first().map_or(1, |(n, _)| n + 1);
            let sent = Json::parse(&input);
            let title = sent.get("title").expect("a title").clone();
            let body = sent
                .get("body")
                .filter(|body| body.as_str().is_some_and(|body| !body.is_empty()));
            let mut issue = object([
                ("number", Json::Number(number.to_string())),
                ("id", Json::Number((1000 + number).to_string())),
                (
                    "html_url",
                    text(&format!("https://github.com/{owner}/{repo}/issues/{number}")),
                ),
                ("title", title),
                ("body", body.cloned().unwrap_or(Json::Null)),
                ("created_at", text(&now())),
                ("state", text("open")),
            ]);
            if mode.as_deref() != Some("drop") {
                if let Some(kind) = sent.get("type") {
                    issue.set("type", object([("name", kind.clone())]));
                }
                if let Some(labels) = sent.get("labels") {
                    issue.set("labels", labelled(labels));
                }
                if let Some(values) = sent.get("issue_field_values") {
                    issue.set("issue_field_values", field_values(values));
                }
            }
            let issue = issue.to_string();
            fs::write(directory.join(format!("issues/{number}.json")), &issue).unwrap();
            if mode.as_deref() == Some("lose") {
                eprintln!("connection reset by peer");
                process::exit(1);
            }
            if mode.as_deref() == Some("accepted") {
                respond("202 Accepted", "{}");
            }
            respond("201 Created", &issue)
        }
        ("PATCH", ["repos", _, _, "issues", number]) => {
            let path = directory.join(format!("issues/{number}.json"));
            let mut issue = Json::parse(&fs::read_to_string(&path).unwrap());
            let sent = Json::parse(&input);
            issue.set("title", sent.get("title").expect("a title").clone());
            issue.set("body", sent.get("body").expect("a body").clone());
            let kind = sent.get("type").expect("a type").clone();
            issue.set("type", object([("name", kind)]));
            issue.set("labels", labelled(sent.get("labels").expect("labels")));
            fs::write(&path, issue.to_string()).unwrap();
            respond("200 OK", &issue.to_string())
        }
        ("POST", ["repos", _, _, "issues", number, "issue-field-values"]) => {
            if directory.join("refuse-field-values").exists() {
                respond("422 Unprocessable Entity", r#"{"message":"Validation Failed"}"#);
            }
            let path = directory.join(format!("issues/{number}.json"));
            let mut issue = Json::parse(&fs::read_to_string(&path).unwrap());
            let sent = Json::parse(&input);
            let values = sent.get("issue_field_values").expect("field values");
            issue.set("issue_field_values", field_values(values));
            fs::write(&path, issue.to_string()).unwrap();
            respond("200 OK", "[]")
        }
        ("GET", ["repos", _, _, "issues"]) => {
            if page != "1" {
                respond("200 OK", "[]");
            }
            let all: Vec<String> = issues(directory).into_iter().map(|(_, i)| i).collect();
            respond("200 OK", &format!("[{}]", all.join(",")))
        }
        ("GET", ["repos", _, _, "issues", number]) => {
            match fs::read_to_string(directory.join(format!("issues/{number}.json"))) {
                Ok(issue) => respond("200 OK", &issue),
                Err(_) => respond("404 Not Found", r#"{"message":"Not Found"}"#),
            }
        }
        ("GET", ["repos", _, _, "issues", number, "sub_issues"]) => {
            let subs = fs::read_to_string(directory.join(format!("subs-{number}")))
                .unwrap_or_default();
            let list: Vec<String> = subs
                .lines()
                .filter(|_| page == "1")
                .map(|id| format!(r#"{{"id":{id}}}"#))
                .collect();
            respond("200 OK", &format!("[{}]", list.join(",")))
        }
        ("POST", ["repos", _, _, "issues", number, "sub_issues"]) => {
            if once(directory, "link").as_deref() == Some("fail") {
                respond("502 Bad Gateway", r#"{"message":"Server Error"}"#);
            }
            let sent = Json::parse(&input);
            let Some(Json::Number(id)) = sent.get("sub_issue_id") else {
                panic!("a sub-issue id: {input}");
            };
            let mut subs = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join(format!("subs-{number}")))
                .unwrap();
            writeln!(subs, "{id}").unwrap();
            respond("201 Created", &format!(r#"{{"id":{number}}}"#))
        }
        _ => respond("404 Not Found", r#"{"message":"Not Found"}"#),
    }
}
