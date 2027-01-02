//! A GitHub CLI stand-in for `tj review`: one repository with one pull request, its
//! comments and its statuses. The folder `FAKE_GH` names holds the scenario: `repository`,
//! the clone's `owner/name`; `pull`, the pull request's address, its base branch's tip and its
//! head on three lines, and optionally a fourth, the stale `base.sha` the pull request reports;
//! `base-branch`, the base branch's name, `main` if absent, and `base-branch-path`, how its
//! reference's API path must spell it, where `main` is the default branch; `no-base-branch`, which makes that reference missing;
//! `state`, `closed` or `merged` for a pull request that isn't open; `pushed`, a head the pull
//! request moves on to after its first read; and `refuse-comments`, which makes GitHub refuse
//! each comment, `refuse-comments-from`, which holds N and makes it refuse each comment once the
//! pull request has N, `lose-comments-from`, which holds N and makes it fail each comment with
//! a `502` and post nothing once the pull request has N, `garble-comments-from`, which holds N
//! and makes it post each comment but reply in a form TJ can't read once the pull request has
//! N, `refuse-deletes`, which makes it refuse to delete a comment, `refuse-edits`, which makes it
//! refuse each edit of one, `refuse-edit`, which holds numbers N, one a line, and makes it refuse
//! the Nth edit asked for with a `403`, `lose-edit`, which holds N and makes it apply the Nth
//! edit but reply with a `502`, `unlisted-after-post`, which
//! holds N and makes it fail to list the comments once more than N have been posted, `garble-comments`, which makes it post each comment but reply in a form TJ
//! can't read, `refuse-issues`, which makes it refuse each new issue, and `no-issues`, which
//! turns the repository's Issues off. `unreachable` holds a line `N METHOD path` for requests whose
//! method and path contain that text, the next N of which can't connect to GitHub;
//! `reset-comments` makes it post each comment but lose the connection before it replies;
//! `base-was` holds `N COMMIT` and makes the base branch's next N reads say it is at COMMIT; and
//! `list-late` holds N and makes the next N lists after a comment is posted leave out the
//! newest. Each comment, status and new issue is appended to `log` there
//! as one JSON line, and each new issue to `open-issues`, which lists the open issues, and to
//! `issue-N.json`. `close-while-listed` closes the first open issue once the first page of them is
//! listed. Its owner's Priority field, issue types and labels are those TJ files with.
//! Each comment is also kept in `comments`, one JSON line each, oldest first, which a test may
//! edit to tick a box or add another user's comment, listed in pages of 100.
//! `permission-<login>` holds a user's permission: `admin` for `you` if absent, and a 404 for
//! anyone else.

mod json;

use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process,
};

use json::{Json, object, text};

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn reply(status: &str, body: &str) -> ! {
    print!("HTTP/2.0 {status}\nContent-Type: application/json\n\n{body}");
    process::exit(0);
}

/// Whether the scenario's `name`, a count, still has some left, taking one.
fn take(folder: &Path, name: &str) -> bool {
    let file = folder.join(name);
    let left = fs::read_to_string(&file).map_or(0, |left| left.trim().parse::<usize>().unwrap());
    if left > 0 {
        fs::write(file, (left - 1).to_string()).unwrap();
    }
    left > 0
}

/// Fail as the GitHub CLI does when it can't connect, if the scenario's `unreachable` says
/// `request` can't, taking one of its count. The CLI reads a field's `@-` from its input before it
/// connects, so TJ never writes to a closed pipe.
fn connect(folder: &Path, request: &str, fields: &[String]) {
    let file = folder.join("unreachable");
    let Ok(rules) = fs::read_to_string(&file) else {
        return;
    };
    let mut failed = false;
    let left: String = rules
        .lines()
        .map(|rule| {
            let (count, text) = rule.split_once(' ').unwrap();
            let mut count: usize = count.parse().unwrap();
            if !failed && count > 0 && request.contains(text) {
                failed = true;
                count -= 1;
            }
            format!("{count} {text}\n")
        })
        .collect();
    if failed {
        fs::write(file, left).unwrap();
        if fields.iter().any(|field| field.ends_with("=@-")) {
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
        }
        eprintln!("error connecting to api.github.com");
        eprintln!("check your internet connection or https://githubstatus.com");
        process::exit(1);
    }
}

fn log(folder: &Path, line: &str) -> usize {
    let file = folder.join("log");
    let mut stream = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .unwrap();
    writeln!(stream, "{line}").unwrap();
    fs::read_to_string(file).unwrap().lines().count()
}

/// The issue GitHub holds for the posted `body`, on one line: its title and body, with its
/// type, labels and Priority value as GitHub returns them, and what it adds.
fn issue(body: &str, repository: &str, number: usize) -> String {
    let posted = Json::parse(body);
    let mut issue = posted.clone();
    if let Some(kind) = posted.get("type") {
        issue.set("type", object([("name", kind.clone())]));
    }
    let labels = posted.get("labels").map_or(&[][..], Json::items);
    let labels = labels.iter().map(|name| object([("name", name.clone())]));
    issue.set("labels", Json::Array(labels.collect()));
    let values = posted.get("issue_field_values").map_or(&[][..], Json::items);
    let values = values.iter().map(|value| {
        let option = value.get("value").expect("a field value").clone();
        object([
            ("issue_field_name", text("Priority")),
            ("single_select_option", object([("name", option)])),
        ])
    });
    issue.set("issue_field_values", Json::Array(values.collect()));
    let url = format!("https://github.com/{repository}/issues/{number}");
    for (key, value) in [
        ("number", Json::Number(number.to_string())),
        ("id", Json::Number(number.to_string())),
        ("html_url", text(&url)),
        ("created_at", text("2026-12-03T00:00:00Z")),
        ("pull_request", Json::Null),
    ] {
        issue.set(key, value);
    }
    issue.to_string()
}

fn main() {
    let folder = env::var_os("FAKE_GH").expect("FAKE_GH names the scenario");
    let folder = Path::new(&folder);
    let args: Vec<String> = env::args().skip(1).collect();
    let [api, include, hostname, host, rest @ ..] = args.as_slice() else {
        eprintln!("unexpected gh call: {args:?}");
        process::exit(2);
    };
    let (method, path, fields) = match rest {
        [flag, method, path, fields @ ..] if flag == "--method" => (method.as_str(), path, fields),
        [path, fields @ ..] => ("", path, fields),
        [] => {
            eprintln!("unexpected gh call: {args:?}");
            process::exit(2);
        }
    };
    assert_eq!(
        [api, include, hostname, host].map(String::as_str),
        ["api", "-i", "--hostname", "github.com"]
    );
    // The CLI sends a request with fields as a POST unless told otherwise.
    let sent = match (method, fields) {
        ("", []) => "GET",
        ("", _) => "POST",
        (method, _) => method,
    };
    connect(folder, &format!("{sent} {path}"), fields);
    let repository = fs::read_to_string(folder.join("repository")).unwrap();
    let pull = fs::read_to_string(folder.join("pull")).unwrap();
    let lines: Vec<&str> = pull.lines().collect();
    let [url, base, head, ..] = lines[..] else {
        panic!("the pull file holds an address, a base head and a head");
    };
    let reported = lines.get(3).copied().unwrap_or(base);
    let setting = |name: &str| {
        fs::read_to_string(folder.join(name)).unwrap_or_else(|_| "main".to_owned())
    };
    let branch = setting("base-branch");
    if path.contains("/git/ref/heads/") && folder.join("no-base-branch").exists() {
        reply("404 Not Found", "{\"message\":\"Not Found\"}");
    }
    if path.ends_with(&format!("/git/ref/heads/{}", setting("base-branch-path"))) {
        let was = folder.join("base-was");
        let earlier = fs::read_to_string(&was).ok();
        let earlier = earlier.as_deref().and_then(|was| was.split_once(' '));
        let base = match earlier {
            Some((left, earlier)) if left != "0" => {
                let left: usize = left.parse().unwrap();
                fs::write(&was, format!("{} {earlier}", left - 1)).unwrap();
                earlier
            }
            _ => base,
        };
        reply(
            "200 OK",
            &format!(
                "{{\"ref\":{},\"object\":{{\"sha\":\"{base}\"}}}}",
                quote(&format!("refs/heads/{branch}"))
            ),
        );
    }
    if path.ends_with("/issue-types") {
        reply(
            "200 OK",
            "[{\"name\":\"Bug\"},{\"name\":\"Task\"},{\"name\":\"Feature\"}]",
        );
    }
    if path.ends_with("/issue-fields") {
        reply(
            "200 OK",
            "[{\"id\":1,\"name\":\"Priority\",\"options\":[{\"name\":\"P1\"},{\"name\":\"P2\"},{\"name\":\"P3\"}]}]",
        );
    }
    if path.ends_with("/labels") {
        if method == "POST" {
            let mut body = String::new();
            std::io::stdin().read_to_string(&mut body).unwrap();
            reply("201 Created", &body);
        }
        reply("200 OK", "[]");
    }
    if method.is_empty()
        && let Some((_, number)) = path.split_once("/issues/")
        && let Ok(issue) = fs::read_to_string(folder.join(format!("issue-{number}.json")))
    {
        reply("200 OK", &issue);
    }
    if path == "repos/{owner}/{repo}" {
        reply(
            "200 OK",
            &format!("{{\"full_name\":{}}}", quote(repository.trim())),
        );
    }
    if let Some(named) = path.strip_prefix("repos/")
        && named.matches('/').count() == 1
    {
        reply(
            "200 OK",
            &format!(
                "{{\"full_name\":{},\"has_issues\":{},\"permissions\":{{\"push\":true}},\"owner\":{{\"type\":\"Organization\"}}}}",
                quote(named),
                !folder.join("no-issues").exists()
            ),
        );
    }
    if path.ends_with("/pulls/7") {
        let state = fs::read_to_string(folder.join("state")).unwrap_or_else(|_| "open".to_owned());
        let merged = state == "merged";
        let state = if merged { "closed" } else { state.as_str() };
        let read = folder.join("pull-read");
        let head = match fs::read_to_string(folder.join("pushed")) {
            Ok(pushed) if read.exists() => pushed,
            _ => head.to_owned(),
        };
        fs::write(read, "").unwrap();
        reply(
            "200 OK",
            &format!(
                "{{\"html_url\":{},\"state\":\"{state}\",\"merged\":{merged},\"base\":{{\"ref\":{},\"sha\":\"{reported}\",\"repo\":{{\"default_branch\":{}}}}},\"head\":{{\"ref\":\"feature\",\"sha\":\"{head}\"}}}}",
                quote(url),
                quote(&branch),
                quote("main")
            ),
        );
    }
    if method == "GET" && path.ends_with("/issues/7/comments") {
        let field = |name: &str| {
            fields
                .iter()
                .find_map(|field| field.strip_prefix(&format!("{name}=")))
                .unwrap_or_else(|| panic!("no {name} in {fields:?}"))
                .to_owned()
        };
        assert_eq!(field("per_page"), "100");
        let posts = fs::read_to_string(folder.join("log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains("\"comment\""))
            .count();
        if fs::read_to_string(folder.join("unlisted-after-post"))
            .is_ok_and(|after| posts > after.trim().parse::<usize>().unwrap())
        {
            reply("502 Bad Gateway", "{\"message\":\"Server Error\"}");
        }
        let page: usize = field("page").parse().unwrap();
        let all = fs::read_to_string(folder.join("comments")).unwrap_or_default();
        let late = usize::from(posts > 0 && take(folder, "list-late"));
        let seen = all.lines().count().saturating_sub(late);
        let listed = all.lines().take(seen).skip((page - 1) * 100).take(100);
        let listed: Vec<&str> = listed.collect();
        let listed = listed.join(",");
        reply("200 OK", &format!("[{listed}]"));
    }
    if let Some(login) = path
        .strip_suffix("/permission")
        .and_then(|rest| rest.rsplit_once("/collaborators/"))
        .map(|(_, login)| login)
    {
        match fs::read_to_string(folder.join(format!("permission-{login}"))) {
            Ok(permission) => reply(
                "200 OK",
                &format!("{{\"permission\":{}}}", quote(permission.trim())),
            ),
            Err(_) if login == "you" => reply("200 OK", "{\"permission\":\"admin\"}"),
            Err(_) => reply("404 Not Found", "{\"message\":\"Not Found\"}"),
        }
    }
    if method == "DELETE" {
        if folder.join("refuse-deletes").exists() {
            reply("403 Forbidden", "{\"message\":\"Must have admin rights\"}");
        }
        let id = path
            .rsplit_once("/issues/comments/")
            .map(|(_, id)| id.to_owned())
            .unwrap_or_else(|| panic!("DELETE of {path}"));
        let all = fs::read_to_string(folder.join("comments")).unwrap_or_default();
        let marker = format!("{{\"id\":{id},");
        let kept: String = all
            .lines()
            .filter(|line| !line.starts_with(&marker))
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(folder.join("comments"), kept).unwrap();
        log(folder, &format!("{{\"deleted\":{id}}}"));
        reply("204 No Content", "");
    }
    if let Some((_, id)) = path.split_once("/issues/comments/") {
        assert_eq!((method, fields), ("PATCH", &["-F".to_owned(), "body=@-".to_owned()][..]));
        let mut body = String::new();
        std::io::stdin().read_to_string(&mut body).unwrap();
        let tried = folder.join("edits-tried");
        let count = fs::read_to_string(&tried)
            .map_or(0, |count| count.trim().parse::<usize>().unwrap())
            + 1;
        fs::write(&tried, count.to_string()).unwrap();
        if folder.join("refuse-edits").exists() {
            reply("502 Bad Gateway", "{\"message\":\"Server Error\"}");
        }
        if fs::read_to_string(folder.join("refuse-edit")).is_ok_and(|refused| {
            refused
                .lines()
                .any(|line| line.trim().parse::<usize>().unwrap() == count)
        }) {
            reply("403 Forbidden", "{\"message\":\"Forbidden\"}");
        }
        let lost = fs::read_to_string(folder.join("lose-edit"))
            .is_ok_and(|lost| lost.trim().parse::<usize>().unwrap() == count);
        log(folder, &format!("{{\"edit\":{id},\"body\":{}}}", quote(&body)));
        let comments = folder.join("comments");
        let held = fs::read_to_string(&comments).unwrap();
        let start = format!("{{\"id\":{id},");
        let edited: String = held
            .lines()
            .map(|line| match line.split_once(",\"body\":") {
                Some((head, _)) if line.starts_with(&start) => format!(
                    "{head},\"body\":{},\"user\":{{\"login\":\"you\"}}}}\n",
                    quote(&body)
                ),
                _ => format!("{line}\n"),
            })
            .collect();
        assert!(
            held.lines().any(|line| line.starts_with(&start)),
            "no comment {id} to change"
        );
        fs::write(comments, edited).unwrap();
        if lost {
            reply("502 Bad Gateway", "{\"message\":\"Server Error\"}");
        }
        reply("200 OK", "{}");
    }
    if path.ends_with("/issues/7/comments") {
        assert_eq!(fields, ["-F", "body=@-"]);
        let mut body = String::new();
        std::io::stdin().read_to_string(&mut body).unwrap();
        let held = fs::read_to_string(folder.join("comments"))
            .unwrap_or_default()
            .lines()
            .count();
        let from = |name: &str| {
            fs::read_to_string(folder.join(name))
                .ok()
                .map(|from| from.trim().parse::<usize>().unwrap())
        };
        let refused_from = from("refuse-comments-from");
        if from("lose-comments-from").is_some_and(|from| held >= from) {
            reply("502 Bad Gateway", "{\"message\":\"Server Error\"}");
        }
        let garbled = from("garble-comments-from").is_some_and(|from| held >= from);
        if folder.join("refuse-comments").exists() || refused_from.is_some_and(|from| held >= from)
        {
            reply(
                "422 Unprocessable Entity",
                "{\"message\":\"Validation Failed\"}",
            );
        }
        let count = log(
            folder,
            &format!("{{\"path\":{},\"comment\":{}}}", quote(path), quote(&body)),
        );
        let address = quote(&format!("{url}#comment-{count}"));
        let mut comments = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("comments"))
            .unwrap();
        writeln!(
            comments,
            "{{\"id\":{count},\"html_url\":{address},\"body\":{},\"user\":{{\"login\":\"you\"}}}}",
            quote(&body)
        )
        .unwrap();
        if folder.join("reset-comments").exists() {
            eprintln!(
                "Post \"https://api.github.com/{path}\": read tcp 10.0.0.2:5->140.82.121.6:443: \
                 read: connection reset by peer"
            );
            process::exit(1);
        }
        if garbled || folder.join("garble-comments").exists() {
            reply("201 Created", "not JSON");
        }
        reply(
            "201 Created",
            &format!("{{\"id\":{count},\"html_url\":{address}}}"),
        );
    }
    if method == "POST" && path.ends_with("/issues") {
        assert_eq!(fields, ["--input", "-"]);
        let mut body = String::new();
        std::io::stdin().read_to_string(&mut body).unwrap();
        if folder.join("refuse-issues").exists() {
            reply("410 Gone", "{\"message\":\"Issues are disabled\"}");
        }
        let number = log(folder, &format!("{{\"issue\":{body}}}"));
        let repository = path
            .strip_prefix("repos/")
            .and_then(|rest| rest.strip_suffix("/issues"))
            .unwrap();
        let issue = issue(&body, repository, number);
        fs::write(folder.join(format!("issue-{number}.json")), &issue).unwrap();
        let mut open = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("open-issues"))
            .unwrap();
        writeln!(open, "{issue}").unwrap();
        reply("201 Created", &issue);
    }
    if path == "user" {
        reply("200 OK", "{\"login\":\"you\"}");
    }
    // Your open issues with their bodies, oldest first, 100 to a page, each page starting after
    // the issue the cursor names.
    if path == "graphql" && fields.iter().any(|field| field.contains("page:issues(")) {
        for sent in ["states[]=OPEN", "you=you", "bodies=true"] {
            assert!(fields.iter().any(|field| field == sent), "{fields:?}");
        }
        let listing = folder.join("open-issues");
        let open = fs::read_to_string(&listing).unwrap_or_default();
        let issues: Vec<Json> = open.lines().map(Json::parse).collect();
        let number = |issue: &Json| issue.get("number").unwrap().to_string();
        let start = fields
            .iter()
            .find_map(|field| field.strip_prefix("after="))
            .map_or(0, |cursor| {
                1 + issues.iter().position(|issue| number(issue) == cursor).unwrap()
            });
        let page = &issues[start..issues.len().min(start + 100)];
        let nodes: Vec<String> = page
            .iter()
            .map(|issue| {
                let field = |name| issue.get(name).unwrap().clone();
                object([
                    ("number", field("number")),
                    ("title", field("title")),
                    ("url", field("html_url")),
                    ("body", field("body")),
                ])
                .to_string()
            })
            .collect();
        if start == 0 && folder.join("close-while-listed").exists() {
            let left: String = open.lines().skip(1).map(|line| format!("{line}\n")).collect();
            fs::write(&listing, left).unwrap();
        }
        reply(
            "200 OK",
            &format!(
                r#"{{"data":{{"repository":{{"page":{{"nodes":[{}],"pageInfo":{{"hasNextPage":{},"endCursor":{}}}}}}}}}}}"#,
                nodes.join(","),
                start + page.len() < issues.len(),
                page.last().map_or("null".to_owned(), |issue| quote(&number(issue))),
            ),
        );
    }
    if let Some(commit) = path.split("/statuses/").nth(1) {
        let mut status = format!("{{\"commit\":{}", quote(commit));
        for pair in fields.chunks(2) {
            assert_eq!(pair[0], "-f");
            let (key, value) = pair[1].split_once('=').unwrap();
            status.push_str(&format!(",{}:{}", quote(key), quote(value)));
        }
        log(folder, &format!("{{\"status\":{status}}}}}"));
        reply("201 Created", "{}");
    }
    eprintln!("unexpected gh call: {args:?}");
    process::exit(2);
}
