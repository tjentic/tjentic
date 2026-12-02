//! A Claude and Codex stand-in for `tj-listener review`'s two passes, named `claude` or `codex`.
//!
//! It records where and how each pass ran, then answers as the folder `FAKE_REVIEWER` names
//! says: `native` and `judge` hold how that pass behaves (`answer`, `blank`, `crash`, `error`,
//! `hang`, `refuse`, `silent` or `write`), `native-text` the built-in review's text and `findings.json` the second pass's
//! findings. Each call is appended to `log` there as one JSON line. As `codex app-server` it
//! answers `model/list`.

use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::Duration,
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

fn list(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().map(|item| quote(&item)).collect();
    format!("[{}]", items.join(","))
}

/// Every file under `folder` outside `.git`, relative to it, with `/` between parts.
fn files(folder: &Path, prefix: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let relative = format!("{prefix}{name}");
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), &format!("{relative}/"), found);
        } else {
            found.push(relative);
        }
    }
}

fn app_server() {
    let number = |line: &str| -> Option<u64> {
        let start = line.find("\"id\":")? + 5;
        line[start..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .ok()
    };
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let Some(id) = number(&line) else { continue };
        let result = if line.contains("\"model/list\"") {
            if line.contains("\"cursor\"") {
                "{\"data\":[{\"model\":\"gpt-5.10-terra\"}],\"nextCursor\":null}"
            } else {
                "{\"data\":[{\"model\":\"gpt-5.6-terra\"},{\"model\":\"gpt-5.11-sol\"}],\"nextCursor\":\"2\"}"
            }
        } else {
            "{}"
        };
        println!("{{\"id\":{id},\"result\":{result}}}");
        io::stdout().flush().unwrap();
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "app-server") {
        app_server();
        return;
    }
    let folder = env::var_os("FAKE_REVIEWER").expect("FAKE_REVIEWER names the scenario");
    let folder = Path::new(&folder);
    let client = Path::new(&env::args().next().unwrap())
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let step = if client == "claude" {
        if args.iter().any(|arg| arg == "--json-schema") {
            "judge"
        } else {
            "native"
        }
    } else if args.iter().any(|arg| arg == "review") {
        "native"
    } else {
        "judge"
    };
    let mut stdin = String::new();
    let _ = io::stdin().read_to_string(&mut stdin);
    let cwd = env::current_dir().unwrap();
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    let mut found = Vec::new();
    files(&cwd, "", &mut found);
    found.sort();
    let variable = |name: &str| env::var(name).map_or("null".to_owned(), |value| quote(&value));
    let entry = format!(
        "{{\"client\":{},\"step\":{},\"args\":{},\"stdin\":{},\"cwd\":{},\"head\":{},\"files\":{},\"state\":{},\"session\":{},\"token\":{}}}",
        quote(&client),
        quote(step),
        list(args.iter().cloned()),
        quote(&stdin),
        quote(&cwd.to_string_lossy()),
        quote(&head),
        list(found),
        variable(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_STATE_HOME" }),
        variable("CLAUDE_CODE_SESSION_ID"),
        variable("GH_TOKEN"),
    );
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("log"))
        .unwrap();
    writeln!(log, "{entry}").unwrap();
    drop(log);
    let read = |name: &str| fs::read_to_string(folder.join(name)).ok();
    let behaviour = read(step).unwrap_or_else(|| "answer".to_owned());
    match behaviour.trim() {
        "crash" => {
            eprintln!("the reviewer crashed");
            process::exit(1);
        }
        "hang" => thread::sleep(Duration::from_mins(2)),
        "write" => fs::write("stray.txt", "written by the reviewer\n").unwrap(),
        "silent" => return,
        "refuse" => {
            println!(
                "{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"result\":\"Credit balance is too low\"}}"
            );
            process::exit(1);
        }
        _ => {}
    }
    let findings = read("findings.json")
        .unwrap_or_else(|| "{\"findings\":[],\"dismissed\":[],\"gaps\":[]}".to_owned());
    let text = if behaviour.trim() == "blank" {
        String::new()
    } else if step == "native" {
        read("native-text").unwrap_or_else(|| "No issues found.".to_owned())
    } else {
        findings.clone()
    };
    if let Some(index) = args.iter().position(|arg| arg == "-o") {
        fs::write(&args[index + 1], text).unwrap();
        return;
    }
    let structured = if step == "judge" {
        format!(",\"structured_output\":{findings}")
    } else {
        String::new()
    };
    println!(
        "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":{},\"result\":{}{structured}}}",
        behaviour.trim() == "error",
        quote(&text)
    );
}
