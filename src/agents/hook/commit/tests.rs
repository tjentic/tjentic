use std::path::Path;

use super::Named;
use crate::shell::Reading;

#[test]
fn a_commit_takes_in_what_its_command_names_or_else_anything_changed() {
    let folder = if cfg!(windows) { "C:/work" } else { "/work" };
    let folder = Path::new(folder);
    let staged_and = |paths: &[&'static str]| Some((paths.to_vec(), true));
    let only = |paths: &[&'static str]| Some((paths.to_vec(), false));
    for (command, expected) in [
        ("git commit -m x", staged_and(&[])),
        ("git commit --amend --no-edit", staged_and(&[])),
        ("git commit -qm \"$(cat notes)\"", staged_and(&[])),
        ("cargo fmt && git commit -m x", staged_and(&[])),
        (
            "git add docs/a.md b.md && git commit --message=x && git push",
            staged_and(&["docs/a.md", "b.md"]),
        ),
        (
            "git -C sub add a.md; git -C sub commit -mx",
            staged_and(&["sub/a.md"]),
        ),
        ("git commit -m x docs/a.md", only(&["docs/a.md"])),
        ("git commit -F notes -- docs", only(&["docs"])),
        ("git add a.rs && git commit -m x docs", only(&["docs"])),
        (
            "git add a.rs && git commit -m x docs && git commit -m y",
            staged_and(&["docs", "a.rs"]),
        ),
        ("git commit -am x", None),
        ("git commit --all -m x", None),
        ("git commit -i -m x docs", None),
        ("git add -A && git commit -m x", None),
        ("git add 'src/*.rs' && git commit -m x", None),
        ("git add src/{a,b}.rs && git commit -m x", None),
        ("git add $files && git commit -m x", None),
        ("git ls-files -m | xargs git add && git commit -m x", None),
        ("find src -exec git add {} + && git commit -m x", None),
        ("git rm a.rs && git commit -m x", None),
        ("git commit --pathspec-from-file=list", None),
        ("git --git-dir .git commit -m x", None),
    ] {
        let runs = Reading::of(command, folder, None, &|_| None).runs;
        let expected = expected.map(|(paths, takes_staged)| Named {
            paths: paths.iter().map(|path| folder.join(path)).collect(),
            takes_staged,
        });
        assert_eq!(Named::of(&runs), expected, "{command}");
    }
}
