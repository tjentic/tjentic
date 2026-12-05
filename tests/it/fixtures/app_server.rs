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
    let directory = PathBuf::from(env::var_os("TJ_FIXTURE_DIR").expect("fixture directory"));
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
