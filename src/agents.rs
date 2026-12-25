/// Claude Code's own screen, as TJ starts it.
pub mod claude;
/// Codex, as TJ starts it.
pub mod codex;
/// Giving a session its review notices and messages, through whichever client runs it.
pub mod notices;
pub mod prepare;
/// Whether you trust the folder an agent starts in.
pub mod trust;

/// What any agent TJ starts loads from a folder by itself, whichever one starts.
pub fn files() -> impl Iterator<Item = &'static str> {
    [claude::FILES, codex::FILES].into_iter().flatten().copied()
}
