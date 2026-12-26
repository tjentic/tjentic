//! A client that records, beside its own program, the profiles it was started on and the folder
//! first on its `PATH`.

fn main() {
    let variable = |name| std::env::var(name).unwrap_or_default();
    let path = variable("PATH");
    let first = std::env::split_paths(&path).next().unwrap_or_default();
    let started = [
        variable("CLAUDE_CONFIG_DIR"),
        variable("CODEX_HOME"),
        variable("CODEX_SQLITE_HOME"),
        first.display().to_string(),
    ];
    let program = std::env::current_exe().expect("this program's path");
    std::fs::write(program.with_file_name("profiles"), started.join("\n"))
        .expect("record what it was started on");
}
