//! A Git stand-in: it stalls for ten minutes on a command with an argument holding the text in
//! `stall` beside it, as Git does on a hung network mount, and runs the real Git, the next
//! `git` on `PATH`, for every other.

use std::{env, fs, process::Command, thread, time::Duration};

fn main() {
    let exe = env::current_exe().unwrap();
    let directory = exe.parent().unwrap().canonicalize().unwrap();
    let args: Vec<_> = env::args_os().skip(1).collect();
    if let Ok(marker) = fs::read_to_string(directory.join("stall"))
        && args
            .iter()
            .any(|a| a.to_string_lossy().contains(marker.trim()))
    {
        thread::sleep(Duration::from_secs(600));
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
