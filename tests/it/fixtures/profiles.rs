//! A client that records the profiles it was started on beside its own program.

fn main() {
    let variables = ["CLAUDE_CONFIG_DIR", "CODEX_HOME"];
    let profiles = variables.map(|name| std::env::var(name).unwrap_or_default());
    let program = std::env::current_exe().expect("this program's path");
    std::fs::write(program.with_file_name("profiles"), profiles.join("\n"))
        .expect("record the profiles");
}
