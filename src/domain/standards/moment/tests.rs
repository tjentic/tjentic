use super::*;
use crate::domain::standards::step::Written;

fn runs(text: &str) -> Step {
    let words = text.split(' ').map(|word| Some(word.to_owned())).collect();
    Step::new([], [Command::new(words)])
}

fn shown(step: &Step) -> Vec<&'static str> {
    let named = |name: &&str| name.parse::<Moment>().unwrap().shown_by(step);
    Moment::VARIANTS.iter().copied().filter(named).collect()
}

#[test]
fn each_way_of_doing_it_shows_its_moment_and_no_other() {
    for (command, moment) in [
        ("gh pr diff 12", "review"),
        ("codex review --base main", "review"),
        ("tj review 12 --lane L4", "findings"),
        ("gh pr view 12 --comments", "findings"),
        ("gh pr view -c 12", "findings"),
        ("gh pr view 12 --json title,reviews", "findings"),
        ("gh pr view 12 --json=comments", "findings"),
        ("gh issue view 12 --comments", "findings"),
        ("gh issue view 12 --json comments", "findings"),
        ("gh api repos/o/r/pulls/12/comments", "findings"),
        ("gh api repos/o/r/pulls/12/reviews?per_page=9", "findings"),
        ("gh api repos/o/r/issues/comments/9", "findings"),
        ("gh pr checks 12", "failed-check"),
        ("gh run view 5 --log-failed", "failed-check"),
        ("gh run rerun 5", "failed-check"),
        ("gh api repos/o/r/actions/jobs/7/logs", "failed-check"),
        ("gh api repos/o/r/actions/runs/7/jobs", "failed-check"),
        ("git -C repo push", "report"),
        ("gh pr create --fill", "report"),
        ("gh pr ready 12", "report"),
        ("gh pr -R o/r merge 12", "report"),
        ("gh issue close 5", "report"),
    ] {
        assert_eq!(shown(&runs(command)), [moment], "{command}");
    }
}

#[test]
fn a_command_that_only_looks_like_one_shows_no_moment() {
    for command in [
        "gh pr view 12",
        "gh pr view 12 --json title",
        "gh pr list",
        "gh issue view 12",
        "gh api repos/o/r/pulls/12",
        "gh api repos/o/r/issues/12",
        "curl https://api.github.com/repos/o/r/pulls/12/comments",
        "git status",
        "echo git push",
    ] {
        assert!(shown(&runs(command)).is_empty(), "{command}");
    }
}

#[test]
fn a_write_shows_a_plan() {
    let write = Written::new("src/a.rs".to_owned(), false, String::new());

    assert_eq!(shown(&Step::new([write], [])), ["plan"]);
}

#[test]
fn a_step_shows_the_moment_its_client_said_it_does() {
    let step = Step::default().with_moment(Moment::Review);

    assert_eq!(shown(&step), ["review"]);
}
