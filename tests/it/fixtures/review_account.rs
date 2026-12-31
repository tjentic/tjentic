//! A local app-server stand-in. Only synthetic inputs and replies.
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::PathBuf,
};

fn main() {
    let program = env::current_exe().unwrap();
    if program.file_stem().unwrap() == "claude" {
        fs::write(program.with_file_name("probed-claude"), "").unwrap();
        panic!("attempted to use an unrelated account");
    }
    for name in [
        "CODEX_THREAD_ID",
        "CODEX_SESSION_ID",
        "CODEX_TOOL_CALL_ID",
        "T3CODE_THREAD_ID",
        "GH_TOKEN",
    ] {
        assert!(env::var_os(name).is_none());
    }
    let home = PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    let args: Vec<_> = env::args().skip(1).collect();
    assert_eq!(args[..2], ["-c", "notify=[]"]);
    let args = &args[2..];
    let version = fs::read_to_string(home.join("version")).unwrap();
    if args == ["--version"] {
        println!("codex-cli {version}");
        return;
    }
    let scenario = fs::read_to_string(home.join("scenario")).unwrap();
    let model = fs::read_to_string(home.join("model")).unwrap();
    if args.starts_with(&["debug".to_owned(), "models".to_owned()]) {
        println!(r#"{{"models":[{{"slug":"{model}"}}]}}"#);
        return;
    }
    assert_eq!(args[0], "app-server");
    let notify = if scenario == "notify" {
        r#"["private-command"]"#
    } else {
        "[]"
    };
    let effort = args
        .iter()
        .find_map(|arg| arg.strip_prefix("model_reasoning_effort="))
        .unwrap_or("null");
    let active = if effort == "null" {
        String::new()
    } else {
        let catalog = args
            .iter()
            .find_map(|arg| arg.strip_prefix("model_catalog_json="))
            .map(catalog_json)
            .unwrap();
        format!(
            r#""model_catalog_json":{catalog},"model":"gpt-6.2-sol","review_model":"gpt-6.2-sol","model_reasoning_effort":{effort},"#
        )
    };
    let off = args
        .iter()
        .filter_map(|arg| arg.strip_prefix("features.")?.strip_suffix("=false"))
        .map(|name| format!("\"{name}\":false"))
        .collect::<Vec<_>>()
        .join(",");
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("methods"))
        .unwrap();
    let mut checking_usage = false;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let method = line
            .split_once("\"method\":\"")
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap();
        if method == "initialized" {
            continue;
        }
        let id = line
            .split_once("\"id\":")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        writeln!(log, "{method}").unwrap();
        if checking_usage
            && method == "account/read"
            && effort != "null"
            && (scenario == "updated-before-native"
                || (scenario == "updated-after-native" && home.join("reviewed").exists()))
            && !home.join("exhausted").exists()
        {
            println!(
                r#"{{"method":"account/rateLimits/updated","params":{{"rateLimits":{{"limitId":"codex","primary":{{"usedPercent":100}}}}}}}}"#
            );
            fs::write(home.join("exhausted"), "").unwrap();
        }
        checking_usage = method == "account/rateLimits/read";
        let reply = match method {
            "initialize" => "{}".to_owned(),
            "config/read" => format!(r#"{{"layers":[],"config":{{{active}"notify":{notify},"model_provider":"openai","web_search":"disabled","features":{{{off}}},"mcp_servers":{{}},"skills":{{"bundled":{{"enabled":false}}}},"history":{{"persistence":"none"}},"chatgpt_base_url":"https://chatgpt.com/backend-api/"}}}}"#),
            "skills/list" => r#"{"data":[{"errors":[],"skills":[]}]}"#.to_owned(),
            "account/read" if scenario == "signed-out" => r#"{"requiresOpenaiAuth":true,"account":null}"#.to_owned(),
            "account/read" if scenario == "unknown" => "{}".to_owned(),
            "account/read" => r#"{"requiresOpenaiAuth":true,"account":{"type":"chatgpt"},"userId":"private-user"}"#.to_owned(),
            "accountSession/list" => {
                assert!(line.contains("\"refreshWorkspaceMetadata\":false"));
                let workspace = if home.join("changed").is_file() { "changed" } else { "original" };
                r#"{"activeSessionId":"login","sessions":[{"isActive":true,"sessionId":"login","userId":"private-user","selectedWorkspaceAccountId":"private-workspace"}]}"#.replace("workspace", workspace)
            }
            "thread/list" => {
                assert!(line.contains("\"currentAccountOnly\":true"));
                fs::read_to_string(home.join("thread")).unwrap()
            }
            "model/list" => r#"{"data":[{"model":"gpt-6.2-sol","supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoningEffort":"xhigh"},{"reasoningEffort":"medium"}]}]}"#.to_owned(),
            "account/rateLimits/read" if scenario == "limit" => r#"{"ordinaryUsageAllowed":true,"rateLimits":{"primary":{"usedPercent":100}}}"#.to_owned(),
            "account/rateLimits/read" if scenario == "switched" => {
                fs::write(home.join("changed"), "").unwrap();
                r#"{"ordinaryUsageAllowed":true,"rateLimits":{"primary":{"usedPercent":7}}}"#.to_owned()
            }
            "account/rateLimits/read" if scenario == "unknown-allowance" => r#"{"ordinaryUsageAllowed":null,"rateLimits":{"primary":{"usedPercent":1}}}"#.to_owned(),
            "account/rateLimits/read" if matches!(scenario.as_str(), "credits" | "spent")
                || (scenario == "exhausted-before-native" && effort != "null")
                || home.join("exhausted").exists() => {
                let spent = scenario == "spent";
                format!(r#"{{"ordinaryUsageAllowed":false,"rateLimits":{{"credits":{{"hasCredits":true,"unlimited":false}},"spendControlReached":{spent}}}}}"#)
            }
            "account/rateLimits/read" => r#"{"ordinaryUsageAllowed":true,"rateLimits":{"primary":{"usedPercent":7}}}"#.to_owned(),
            "thread/start" => {
                let cwd = text(&line, "cwd");
                format!(r#"{{"cwd":{cwd},"model":"gpt-6.2-sol","modelProvider":"openai","reasoningEffort":{effort},"instructionSources":[],"runtimeWorkspaceRoots":[],"approvalPolicy":"never","sandbox":{{"type":"readOnly","networkAccess":false}},"thread":{{"id":"thread","cwd":{cwd},"cliVersion":"{version}","model":"gpt-6.2-sol","modelProvider":"openai","reasoningEffort":{effort},"ephemeral":true,"environments":[]}}}}"#)
            }
            "mcpServerStatus/list" => r#"{"data":[]}"#.to_owned(),
            "review/start" | "turn/start" => {
                if scenario == "updated-after-native" && method == "review/start" {
                    fs::write(home.join("reviewed"), "").unwrap();
                }
                if scenario == "exhausted-after-native" && method == "review/start" {
                    fs::write(home.join("exhausted"), "").unwrap();
                }
                respond(id, &line, method == "review/start", &scenario);
                return;
            }
            _ => panic!("unexpected request"),
        };
        let reply = reply.replace("gpt-6.2-sol", &model);
        println!(r#"{{"id":{id},"result":{reply}}}"#);
    }
}

// TJ passes TOML on the command line. Windows paths usually use literal
// quotes, including triple quotes when the path contains an apostrophe.
fn catalog_json(value: &str) -> String {
    for quotes in ["'''", "'"] {
        if let Some(path) = value
            .strip_prefix(quotes)
            .and_then(|v| v.strip_suffix(quotes))
        {
            let escaped = path
                .replace('\\', r"\\")
                .replace('"', r#"\""#)
                .replace('\t', r"\t");
            return format!(r#""{escaped}""#);
        }
    }
    // A basic double-quoted path already carries the JSON escapes.
    value.to_owned()
}

// Echo the original JSON string, including escaped quotes inside TJ's prompt.
fn text<'a>(request: &'a str, field: &str) -> &'a str {
    let (_, value) = request.split_once(&format!("\"{field}\":")).unwrap();
    assert!(value.starts_with('"'));
    let mut chars = value.char_indices().skip(1);
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '"' => return &value[..=at],
            _ => {}
        }
    }
    panic!("expected a prompt")
}

fn respond(id: u64, request: &str, native: bool, scenario: &str) {
    let review = if native {
        r#""reviewThreadId":"thread","#
    } else {
        ""
    };
    println!(
        r#"{{"id":{id},"result":{{{review}"turn":{{"id":"turn","status":"inProgress","items":[]}}}}}}"#
    );
    if native && scenario == "partial" {
        return;
    }
    let prompt = text(request, if native { "instructions" } else { "text" });
    assert!(prompt.contains("app.txt"));
    if native {
        println!(
            r#"{{"method":"item/completed","params":{{"threadId":"thread","turnId":"turn","item":{{"type":"enteredReviewMode"}}}}}}"#
        );
    }
    println!(
        r#"{{"method":"rawResponseItem/completed","params":{{"threadId":"thread","turnId":"turn","item":{{"type":"message","role":"user","content":[{{"type":"input_text","text":{prompt}}}]}}}}}}"#
    );
    let saved =
        fs::read_to_string(PathBuf::from(env::var_os("CODEX_HOME").unwrap()).join("judgment")).ok();
    let response = if native {
        r#"{"findings":[],"overall_correctness":"patch is correct","overall_explanation":"Sound.","overall_confidence_score":0.95}"#
    } else if let Some(judgment) = &saved {
        judgment.as_str()
    } else {
        r#"{"verdicts":{},"findings":[],"dismissed":[],"gaps":[],"unread":[]}"#
    };
    println!(
        r#"{{"method":"rawResponseItem/completed","params":{{"threadId":"thread","turnId":"turn","item":{{"type":"message","role":"assistant","status":"completed","content":[{{"type":"output_text","text":{response:?}}}]}}}}}}"#
    );
    if native {
        println!(
            r#"{{"method":"item/completed","params":{{"threadId":"thread","turnId":"turn","item":{{"type":"exitedReviewMode","review":"Sound."}}}}}}"#
        );
    }
    let answer = if native { "Sound." } else { response };
    println!(
        r#"{{"method":"turn/completed","params":{{"threadId":"thread","turn":{{"id":"turn","status":"completed","items":[{{"type":"agentMessage","text":{answer:?}}}]}}}}}}"#
    );
}
