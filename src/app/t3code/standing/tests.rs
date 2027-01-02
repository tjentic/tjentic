use serde_json::json;

use super::*;

fn commands(server: &str, tool: &str, input: &Value) -> Vec<String> {
    let commands = stands_for(server, tool, input);
    commands.iter().map(|words| words.join(" ")).collect()
}

#[test]
fn a_tool_stands_for_every_command_its_call_does_the_work_of() {
    for server in ["t3-code", "t3-code-direct", "t3_code"] {
        for (tool, input, expected) in [
            ("pull_request_merge", json!({}), vec!["gh pr merge"]),
            (
                "pull_request_update",
                json!({ "ready": true }),
                vec!["gh pr edit", "gh pr ready"],
            ),
            (
                "pull_request_update",
                json!({ "ready": false }),
                vec!["gh pr edit"],
            ),
            (
                "pull_request_read",
                json!({ "include": ["threads", "diff", "checks"] }),
                vec![
                    "gh pr view",
                    "gh pr view --comments",
                    "gh pr diff",
                    "gh pr checks",
                ],
            ),
            ("pull_request_read", json!({}), vec!["gh pr view"]),
            (
                "set_issue_state",
                json!({ "state": "Done" }),
                vec!["gh issue close"],
            ),
            (
                "set_issue_state",
                json!({ "state": "In progress" }),
                vec!["gh issue edit"],
            ),
            ("preview_open", json!({}), vec![]),
        ] {
            assert_eq!(commands(server, tool, &input), expected, "{tool} {input}");
        }
    }
}

#[test]
fn a_tool_of_another_server_stands_for_nothing() {
    assert_eq!(commands("mail", "pull_request_merge", &json!({})), [""; 0]);
}
