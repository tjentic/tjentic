//! A GitHub CLI stand-in serving GitHub's issue and sub-issue REST endpoints from files, for the
//! item creation tests, and an issue's closing pull requests from `forge.json`, the GraphQL reply
//! a wait reads. `once-create` or `once-link` beside the executable makes the next request
//! of that kind `deny`, `fail` (HTTP 502), `lose` (create, then lose the reply) or `pause`. While
//! a `signed-out` file exists, every call exits with status 4 before reading its input, as an
//! unauthenticated CLI does.

use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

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

/// The JSON string value of `key` in a flat object, as serde_json writes it.
fn string_field(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut chars = json[start..].chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn number_field(json: &str, key: &str) -> Option<u64> {
    let start = json.find(&format!("\"{key}\":"))? + key.len() + 3;
    json[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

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
    if directory.join("signed-out").exists() {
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
        (_, ["graphql"]) => {
            print!("{}", fs::read_to_string(directory.join("forge.json")).unwrap());
            process::exit(0)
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
            let title = string_field(&input, "title").expect("a title");
            let body = string_field(&input, "body").unwrap_or_default();
            let issue = format!(
                r#"{{"number":{number},"id":{},"html_url":"https://github.com/{owner}/{repo}/issues/{number}","title":{},"body":{},"created_at":"{}"}}"#,
                1000 + number,
                quote(&title),
                if body.is_empty() { "null".to_owned() } else { quote(&body) },
                now()
            );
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
            let id = number_field(&input, "sub_issue_id").expect("a sub-issue id");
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
