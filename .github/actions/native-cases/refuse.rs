//! Stands in for an interpreter the native jobs must not use. It fails, and records each use in
//! `used` beside itself, which fails the job even when the caller ignored the failure.

use std::{env, fs::OpenOptions, io::Write};

fn main() {
    let call: Vec<String> = env::args().collect();
    if let Some(folder) = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(ToOwned::to_owned))
    {
        if let Ok(mut used) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("used"))
        {
            let _ = writeln!(used, "{call:?}");
        }
    }
    eprintln!(
        "{}: the native jobs run without Python or uv",
        call.first().map_or("", String::as_str)
    );
    std::process::exit(1);
}
