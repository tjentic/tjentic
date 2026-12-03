//! A GitHub CLI stand-in for `tj-listener review`: one repository with one pull request, its
//! comments and its statuses. The folder `FAKE_GH` names holds the scenario: `repository`,
//! the clone's `owner/name`; `pull`, the pull request's address, its base branch's tip and its
//! head on three lines, and optionally a fourth, the stale `base.sha` the pull request reports;
//! and `refuse-comments`, which makes GitHub refuse each comment. Each comment and
//! status is appended to `log` there as one JSON line.

use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process,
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

fn reply(status: &str, body: &str) -> ! {
    print!("HTTP/2.0 {status}\nContent-Type: application/json\n\n{body}");
    process::exit(0);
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

fn main() {
    let folder = env::var_os("FAKE_GH").expect("FAKE_GH names the scenario");
    let folder = Path::new(&folder);
    let args: Vec<String> = env::args().skip(1).collect();
    let [api, include, hostname, host, path, fields @ ..] = args.as_slice() else {
        eprintln!("unexpected gh call: {args:?}");
        process::exit(2);
    };
    assert_eq!(
        [api, include, hostname, host].map(String::as_str),
        ["api", "-i", "--hostname", "github.com"]
    );
    let repository = fs::read_to_string(folder.join("repository")).unwrap();
    let pull = fs::read_to_string(folder.join("pull")).unwrap();
    let lines: Vec<&str> = pull.lines().collect();
    let [url, base, head, ..] = lines[..] else {
        panic!("the pull file holds an address, a base head and a head");
    };
    let reported = lines.get(3).copied().unwrap_or(base);
    if path.ends_with("/git/ref/heads/main") {
        reply(
            "200 OK",
            &format!("{{\"ref\":\"refs/heads/main\",\"object\":{{\"sha\":\"{base}\"}}}}"),
        );
    }
    if path == "repos/{owner}/{repo}" {
        reply(
            "200 OK",
            &format!("{{\"full_name\":{}}}", quote(repository.trim())),
        );
    }
    if path.ends_with("/pulls/7") {
        reply(
            "200 OK",
            &format!(
                "{{\"html_url\":{},\"base\":{{\"ref\":\"main\",\"sha\":\"{reported}\"}},\"head\":{{\"ref\":\"feature\",\"sha\":\"{head}\"}}}}",
                quote(url)
            ),
        );
    }
    if path.ends_with("/issues/7/comments") {
        assert_eq!(fields, ["-F", "body=@-"]);
        let mut body = String::new();
        std::io::stdin().read_to_string(&mut body).unwrap();
        if folder.join("refuse-comments").exists() {
            reply(
                "422 Unprocessable Entity",
                "{\"message\":\"Validation Failed\"}",
            );
        }
        let count = log(
            folder,
            &format!("{{\"path\":{},\"comment\":{}}}", quote(path), quote(&body)),
        );
        reply(
            "201 Created",
            &format!("{{\"html_url\":{}}}", quote(&format!("{url}#comment-{count}"))),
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
