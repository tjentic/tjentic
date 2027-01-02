//! A Codex app server double with canned history pages, and a long-lived stand-in process.

use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::PathBuf,
    thread,
    time::Duration,
};

fn number(line: &str, name: &str) -> Option<u64> {
    let start = line.find(&format!("\"{name}\":"))? + name.len() + 3;
    let digits: String = line[start..]
        .chars()
        .skip_while(|c| *c == ' ')
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn text<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let start = line.find(&format!("\"{name}\":\""))? + name.len() + 4;
    let end = line[start..].find('"')?;
    Some(&line[start..start + end])
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("wait") {
        // Stands in for a TJ launcher or native host process until the test kills it.
        thread::sleep(Duration::from_secs(120));
        return;
    }
    // The folder above the one this program sits in, as the scratch user lays it out, unless a
    // test names another.
    let directory = env::var_os("TJ_FIXTURE_DIR").map_or_else(
        || {
            let program = env::current_exe().expect("this program's own path");
            program
                .parent()
                .and_then(|bin| bin.parent())
                .expect("a folder above this program's")
                .to_path_buf()
        },
        PathBuf::from,
    );
    // A launch's own screen is no app-server, and answers nothing; its arguments are kept for the
    // tests, one a line.
    if !args.iter().any(|arg| arg == "app-server") {
        fs::write(directory.join("codex-args"), args.join("\n")).expect("keep the arguments");
        return;
    }
    // The names of what each app-server was started with, for the tests that say what it must
    // not inherit. The values stay out of the log, since the developer's own may be secrets.
    let mut environment = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("app-server.env"))
        .expect("open the environment log");
    writeln!(environment, "--").expect("log the environment");
    for (name, _) in env::vars_os() {
        writeln!(environment, "{}", name.to_string_lossy()).expect("log the environment");
    }
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("app-server.log"))
        .expect("open the request log");
    let stdout = io::stdout();
    for line in io::stdin().lock().lines() {
        let line = line.expect("read a request");
        writeln!(log, "{line}").expect("log the request");
        let Some(id) = number(&line, "id") else {
            continue;
        };
        let method = text(&line, "method").unwrap_or_default();
        let result = match method {
            "initialize" => "{}".to_owned(),
            "config/read" => r#"{"config":{}}"#.to_owned(),
            // The limits a test says the account is at, or none.
            "account/rateLimits/read" => fs::read_to_string(directory.join("codex-usage.json"))
                .unwrap_or_else(|_| r#"{"rateLimits":{}}"#.to_owned()),
            "model/list" => {
                // The families a test says the account is offered, or all of them.
                let offered = fs::read_to_string(directory.join("codex-models"))
                    .unwrap_or_else(|_| "astra sol terra luna".to_owned());
                let offered: Vec<_> = offered
                    .split_whitespace()
                    .map(|family| format!(r#"{{"model":"gpt-6.1-{family}"}}"#))
                    .collect();
                format!(r#"{{"data":[{}]}}"#, offered.join(","))
            }
            // One hook of TJ's copy of `example`, where the arguments enable it.
            "hooks/list" => {
                let copy = args.iter().find_map(|arg| {
                    let named = &arg[arg.find("\"example@tj-")? + 1..];
                    named.split('"').next()
                });
                let hook = copy.map_or_else(String::new, |copy| {
                    format!(
                        r#"{{"key":"{copy}:hooks/hooks.json:session_start:0:0","currentHash":"sha256:ab/cd","pluginId":"{copy}"}}"#
                    )
                });
                format!(r#"{{"data":[{{"hooks":[{hook}]}}]}}"#)
            }
            // The thread as a search for it finds it.
            "thread/resume" => {
                let thread = text(&line, "threadId").expect("a thread to resume");
                let found = fs::read_to_string(directory.join(format!("find-{thread}.json")))
                    .expect("the thread is saved");
                let thread = found
                    .strip_prefix(r#"{"data":["#)
                    .and_then(|found| found.strip_suffix("]}"))
                    .expect("one thread");
                format!(r#"{{"thread":{thread}}}"#)
            }
            // The skills a test says Codex loads, or none.
            "skills/list" => fs::read_to_string(directory.join("skills.json"))
                .unwrap_or_else(|_| r#"{"data":[{"cwd":"","errors":[],"skills":[]}]}"#.to_owned()),
            "thread/search" => fs::read_to_string(directory.join("search.json"))
                .unwrap_or_else(|_| r#"{"data":[]}"#.to_owned()),
            "thread/list" => match line.find("\"includedThreadIds\":[\"") {
                Some(at) => {
                    let start = at + "\"includedThreadIds\":[\"".len();
                    let thread = &line[start..start + 36];
                    // Codex lists only interactive threads unless asked for other sources.
                    let hidden = directory.join(format!("app-server-{thread}")).exists()
                        && !line.contains("\"appServer\"");
                    if hidden {
                        r#"{"data":[]}"#.to_owned()
                    } else {
                        fs::read_to_string(directory.join(format!("find-{thread}.json")))
                            .unwrap_or_else(|_| r#"{"data":[]}"#.to_owned())
                    }
                }
                None => fs::read_to_string(directory.join("list.json"))
                    .unwrap_or_else(|_| r#"{"data":[]}"#.to_owned()),
            },
            other => panic!("unexpected request {other}"),
        };
        let mut out = stdout.lock();
        writeln!(out, r#"{{"id":{id},"result":{}}}"#, result.trim()).expect("reply");
        out.flush().expect("flush the reply");
    }
}
