//! A Claude and Codex stand-in for `tj review`'s two passes, named `claude` or `codex`.
//!
//! It records where and how each pass ran, then answers as the folder `FAKE_REVIEWER` names
//! says: `native` and `judge` hold how that pass behaves (`answer`, `blank`, `crash`, `error`,
//! `hang`, `limit` and the models at their limit, `linger`, `nap`, `plain`, `refuse`, `silent`,
//! `throttle`, `write`, `write-limit` or `invalid-utf8`), `native-text` the built-in review's text and
//! `findings.json` the second pass's findings. Each call, with the diffs it was given, is appended to `log` there as one JSON
//! line. Named `codex`, it only records that it ran.

use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::Duration,
};

/// The process that started this one.
#[cfg(unix)]
fn parent_id() -> u32 {
    std::os::unix::process::parent_id()
}

/// Windows lists no sleep blockers this way.
#[cfg(not(unix))]
fn parent_id() -> u32 {
    0
}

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
        if entry.file_type().unwrap().is_symlink() {
            found.push(format!("{relative} (link)"));
        } else if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), &format!("{relative}/"), found);
        } else {
            found.push(relative);
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let folder = env::var_os("FAKE_REVIEWER").expect("FAKE_REVIEWER names the scenario");
    let folder = Path::new(&folder);
    let client = Path::new(&env::args().next().unwrap())
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let step = if args.iter().any(|arg| arg == "--json-schema") {
        "judge"
    } else {
        "native"
    };
    let mut stdin = String::new();
    let _ = io::stdin().read_to_string(&mut stdin);
    let cwd = env::current_dir().unwrap();
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    let head = git(&["rev-parse", "HEAD"]);
    let refs = git(&["for-each-ref", "--format=%(refname)"]);
    let objects = git(&[
        "cat-file",
        "--batch-all-objects",
        "--batch-check=%(objectname)",
    ]);
    // The sleep blockers this pass's parent, `tj`, holds, where the computer lists them. Other
    // reviews running beside this one hold their own.
    let parent = parent_id().to_string();
    let blockers: Vec<String> = Command::new("systemd-inhibit")
        .arg("--list")
        // The real bus, even where the test pointed `tj`'s at nothing.
        .env_remove("DBUS_SYSTEM_BUS_ADDRESS")
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.contains("tj review is running"))
                .filter(|line| line.split_whitespace().any(|field| field == parent))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let identity = git(&["config", "user.name"]) + &git(&["config", "user.email"]);
    let overrides: Vec<String> = [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "CLAUDE_CODE_EFFORT_LEVEL",
    ]
    .into_iter()
    .filter(|variable| env::var_os(variable).is_some())
    .map(str::to_owned)
    .collect();
    let mut renderings: Vec<String> = fs::read_dir(".git/tj-binary")
        .map(|entries| {
            entries
                .map(|entry| {
                    let entry = entry.unwrap();
                    format!(
                        "{}: {}",
                        entry.file_name().to_string_lossy(),
                        fs::read_to_string(entry.path()).unwrap()
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    renderings.sort();
    let diff = fs::read_to_string(".git/tj-review.diff").unwrap_or_default();
    let since = fs::read_to_string(".git/tj-review-since.diff").ok();
    let mut found = Vec::new();
    files(&cwd, "", &mut found);
    found.sort();
    let variable = |name: &str| env::var(name).map_or("null".to_owned(), |value| quote(&value));
    // Record a leaked marker's name only. Its value belongs to the calling session.
    let session = [
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDECODE",
        "CLAUDE_PID",
        "CODEX_THREAD_ID",
        "CODEX_SESSION_ID",
        "CODEX_TOOL_CALL_ID",
        "T3CODE_THREAD_ID",
        "T3CODE_CLI_PATH",
        "TJ_HOST",
    ]
    .into_iter()
    .find(|name| env::var_os(name).is_some())
    .map_or_else(|| "null".to_owned(), quote);
    let entry = format!(
        "{{\"client\":{},\"step\":{},\"args\":{},\"stdin\":{},\"cwd\":{},\"head\":{},\"files\":{},\"state\":{},\"session\":{},\"token\":{},\"pat\":{},\"refs\":{},\"objects\":{},\"diff\":{},\"since\":{},\"identity\":{},\"renderings\":{},\"overrides\":{},\"blockers\":{},\"parent\":{}}}",
        quote(&client),
        quote(step),
        list(args.iter().cloned()),
        quote(&stdin),
        quote(&cwd.to_string_lossy()),
        quote(&head),
        list(found),
        variable(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_STATE_HOME" }),
        session,
        variable("GH_TOKEN"),
        variable("AZURE_DEVOPS_EXT_PAT"),
        list(refs.lines().map(str::to_owned)),
        list(objects.lines().map(str::to_owned)),
        quote(&diff),
        since.as_deref().map_or("null".to_owned(), quote),
        quote(&identity),
        list(renderings),
        list(overrides),
        list(blockers),
        parent,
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
    // As Claude Code 2.1.358 ends when its model is at a limit, and at a passing rate limit,
    // which has no `api_error`.
    let refuse = |api_error: &str, result: &str| {
        println!(
            "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true,\"terminal_reason\":\"api_error\",\"api_error_status\":429,\"api_error_type\":\"rate_limit_error\"{api_error},\"result\":{}}}",
            quote(result)
        );
        process::exit(1);
    };
    let model = args
        .iter()
        .position(|arg| arg == "--model")
        .and_then(|index| args.get(index + 1));
    if let Some(limited) = behaviour.trim().strip_prefix("limit ")
        && limited.split(' ').any(|limited| Some(limited) == model.map(String::as_str))
    {
        refuse(
            ",\"api_error\":\"usage_limit_reached\"",
            "You've hit your monthly spend limit",
        );
    }
    match behaviour.trim() {
        "crash" => {
            eprintln!("the reviewer crashed");
            process::exit(1);
        }
        "throttle" => refuse("", "Server is temporarily limiting requests"),
        "write-limit" => {
            fs::write("stray.txt", "written by the reviewer\n").unwrap();
            refuse(",\"api_error\":\"usage_limit_reached\"", "Limit reached");
        }
        "array" => {
            println!(r#"["success",false,"No issues.","code_review",null]"#);
            return;
        }
        "invalid-utf8" => {
            io::stdout().write_all(b"{\"subtype\":\"success\",\"is_error\":false,\"local_command\":\"code_review\",\"result\":\"bad \xff\"}").unwrap();
            return;
        }
        "hang" => thread::sleep(Duration::from_mins(2)),
        // What a sleep does to a review: `tj` stops for longer than any pause, and finds its
        // reviewer gone when it goes on. The next run answers.
        #[cfg(unix)]
        "nap" => {
            fs::write(folder.join(step), "answer").unwrap();
            let script = format!("kill -STOP {parent}; sleep 12; kill -CONT {parent}");
            // Its own group, since `tj` ends the reviewer's.
            use std::os::unix::process::CommandExt;
            Command::new("sh")
                .args(["-c", &script])
                .process_group(0)
                .stdout(process::Stdio::null())
                .stderr(process::Stdio::null())
                .spawn()
                .unwrap();
            thread::sleep(Duration::from_secs(1));
            process::exit(1);
        }
        // A process outside the reviewer's group keeps its output open after it exits.
        #[cfg(unix)]
        "linger" => {
            use std::os::unix::process::CommandExt;
            Command::new("sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .unwrap();
        }
        "write" => fs::write("stray.txt", "written by the reviewer\n").unwrap(),
        "silent" => return,
        "refuse" => {
            eprintln!("warning: a newer version of claude is available");
            println!(
                "{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"result\":\"Credit balance is too low\"}}"
            );
            process::exit(1);
        }
        _ => {}
    }
    // `{cwd}` in findings is the checkout, escaped for JSON.
    let findings = read("findings.json")
        .map(|text| text.replace("{cwd}", &cwd.display().to_string().replace('\\', "\\\\")))
        .unwrap_or_else(|| {
            "{\"verdicts\":{},\"findings\":[],\"dismissed\":[],\"gaps\":[],\"unread\":[]}".to_owned()
        });
    let text = if behaviour.trim() == "blank" {
        String::new()
    } else if step == "native" {
        read("native-text").map_or_else(
            || "No issues found.".to_owned(),
            |text| text.replace("{cwd}", &cwd.display().to_string()),
        )
    } else {
        findings.clone()
    };
    let structured = if step == "judge" {
        format!(",\"structured_output\":{findings}")
    } else if behaviour.trim() == "plain" {
        // An answer to an ordinary prompt, not the built-in command's.
        String::new()
    } else {
        ",\"local_command\":\"code_review\"".to_owned()
    };
    println!(
        "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":{},\"result\":{}{structured}}}",
        behaviour.trim() == "error",
        quote(&text)
    );
}
