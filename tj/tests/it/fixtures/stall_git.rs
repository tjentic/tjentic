//! A Git stand-in: it stalls for ten minutes on a command with an argument holding the text in
//! `stall` beside it, as Git does on a hung network mount, and runs the real Git, the next
//! `git` on `PATH`, for every other.
//!
//! While `git-during` exists, the first command with an argument holding the text on its first
//! line first runs the commands below that line, then deletes it, standing for something done
//! while TJ reads checkouts. Each command is a block of lines, one argument a line, and an empty
//! line parts two.

use std::{
    env, fs,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn main() {
    let exe = env::current_exe().unwrap();
    let directory = exe.parent().unwrap().canonicalize().unwrap();
    let args: Vec<_> = env::args_os().skip(1).collect();
    let holds = |text: &str| args.iter().any(|a| a.to_string_lossy().contains(text));
    if let Ok(marker) = fs::read_to_string(directory.join("stall"))
        && holds(marker.trim())
    {
        thread::sleep(Duration::from_secs(600));
    }
    if let Ok(during) = fs::read_to_string(directory.join("git-during"))
        && let Some((marker, commands)) = during.split_once('\n')
        && holds(marker)
    {
        fs::remove_file(directory.join("git-during")).unwrap();
        for command in commands.split("\n\n") {
            let mut words = command.lines();
            let status = Command::new(words.next().unwrap())
                .args(words)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "the command run during the look failed");
        }
    }
    let name = exe.file_name().unwrap();
    let real = env::split_paths(&env::var_os("PATH").unwrap())
        .filter(|folder| folder.canonicalize().ok().as_ref() != Some(&directory))
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
        .expect("a real git on PATH");
    let status = Command::new(real).args(&args).status().unwrap();
    std::process::exit(status.code().unwrap_or(1));
}
