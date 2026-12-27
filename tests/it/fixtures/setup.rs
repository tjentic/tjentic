//! Native version probes, a forwarding wrapper and an incompatible relay for setup tests.
use std::{env, fs, process::Command};

fn main() {
    let program = env::current_exe().unwrap();
    let name = program.file_stem().unwrap().to_str().unwrap();
    let root = program.parent().unwrap().parent().unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    fs::write(root.join(format!("{name}-args")), args.join("\n")).unwrap();
    if name == "tj-agent" {
        println!("1");
        return;
    }
    assert_eq!(args, ["--version"]);
    if root.join("silent").exists() {
        return;
    }
    if let Ok(message) = fs::read_to_string(root.join(format!("{name}-output"))) {
        if root.join("redirect").exists() {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
        return;
    }
    let wrapped = program.with_file_name(format!("native{}", env::consts::EXE_SUFFIX));
    if name == "codex" && wrapped.exists() {
        eprintln!("wrapper diagnostics");
        assert!(Command::new(wrapped).args(args).status().unwrap().success());
    } else if name.ends_with("claude") {
        println!("2.1.0 (Claude Code)");
    } else {
        println!("codex-cli 0.9.0");
    }
}
