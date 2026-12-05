//! Stands in for an interpreter the native jobs must not use, so any use of it fails the job.

fn main() {
    let name = std::env::args().next().unwrap_or_default();
    eprintln!("{name}: the native jobs run without Python or uv");
    std::process::exit(1);
}
