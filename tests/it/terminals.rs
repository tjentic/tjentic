//! No test reaches the terminal of whoever runs it: each `tj` one starts is given no terminal
//! first, whatever the test then sets.

use std::{fs, path::Path};

/// What a program other than `tj` is named by, where its name isn't written out.
const OTHERS: [&str; 3] = ["fixture", "compiled(", "current_exe()"];
/// What gives a command no terminal.
const GIVEN: [&str; 2] = ["scratch(", "without_terminal("];

#[test]
fn every_tj_a_test_starts_is_given_no_terminal() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it");
    let starts = concat!("Command::", "new(");
    let mut checked = 0;
    let mut found = Vec::new();
    for file in glob::glob(tests.join("**/*.rs").to_str().unwrap()).unwrap() {
        let file = file.unwrap();
        // A stand-in runs with the variables of the `tj` that starts it.
        if file.starts_with(tests.join("fixtures")) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let Some((_, program)) = line.split_once(starts) else {
                continue;
            };
            // Its name is written out, or this is `python.rs` naming what it searches for.
            if program.starts_with(['"', '\\'])
                || OTHERS.iter().any(|other| program.contains(other))
            {
                continue;
            }
            checked += 1;
            let near = &lines[at.saturating_sub(1)..lines.len().min(at + 3)];
            if !near
                .iter()
                .any(|line| GIVEN.iter().any(|given| line.contains(given)))
            {
                found.push(format!("{}:{}", file.display(), at + 1));
            }
        }
    }

    assert!(checked > 0, "no test starts tj");
    assert_eq!(
        found,
        Vec::<String>::new(),
        "start `tj` with `super::tj`, or pass the command to `super::scratch` at once, so it \
         can't open a tab in your own terminal"
    );
}
