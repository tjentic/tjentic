use std::fmt;

use super::{CUT, Hidden, StrExt as _};
use crate::domain::{
    plugin::Revision,
    review::{Counted, Filed, Finding, Findings, Outcome, Report},
};

/// GitHub refuses a comment over 65,536 characters. Lengths here count bytes, which are never
/// fewer, so the comment fits whatever it holds.
const LIMIT: usize = 60_000;
/// What the built-in reviewer's output keeps however long the findings are.
const NATIVE_ROOM: usize = 5_000;

/// A review's report as one Markdown comment.
///
/// The pull request can steer what the reviewer writes, and the comment is posted as the
/// developer, so the reviewer's text is shown inert: no mention, image, link, HTML or line
/// break, and its output in a fence it can't close.
#[derive(Debug, Clone, Copy)]
pub(super) struct Comment<'a>(Report<'a>, &'a Hidden);

impl<'a> Comment<'a> {
    /// The comment for `report`, with each of the `hidden` folders shown as its placeholder.
    pub(super) fn new(report: Report<'a>, hidden: &'a Hidden) -> Self {
        Self(report, hidden)
    }

    /// `text`, which the reviewer or an error wrote, as the comment shows it, inert and on
    /// one line.
    fn inline(&self, text: &str) -> String {
        self.1.apply(text).inline()
    }

    /// `path`, which the pull request names, as the comment shows it: as [`Self::inline`] does,
    /// with each character that could hide or reorder text escaped.
    fn path(&self, path: &str) -> String {
        self.1.path(path).inline()
    }

    fn heading(&self) -> Vec<String> {
        let report = &self.0;
        let reviewer = report.reviewer();
        vec![
            format!("## TJ review of `{}`", report.candidate().head().as_str()),
            String::new(),
            format!(
                "Range `{}`: the whole pull request, from its merge base with the base branch \
                 to this head.",
                report.candidate().range()
            ),
            match report.standards().lead() {
                Some(lead) => format!(
                    "Reviewer: {}, `{}` at `{}` (lane {}, for its {lead}).",
                    reviewer.client(),
                    reviewer.model(),
                    reviewer.effort().as_str(),
                    reviewer.lane()
                ),
                None => format!(
                    "Reviewer: {}, `{}` at `{}` (lane {}).",
                    reviewer.client(),
                    reviewer.model(),
                    reviewer.effort().as_str(),
                    reviewer.lane()
                ),
            },
        ]
    }

    /// `findings` as a table, a row each, saying what happens to each when given `all` the
    /// review's findings, which say why one wasn't filed.
    fn table(&self, findings: &[&Finding], all: Option<&Findings>) -> Vec<String> {
        let cell = |text: &str| self.1.apply(text).cell();
        let (head, rule) = if all.is_some() {
            (" Next |", " --- |")
        } else {
            ("", "")
        };
        let mut rows = vec![
            format!("| Where | Kind | Severity | Convention | Finding |{head}"),
            format!("| --- | --- | --- | --- | --- |{rule}"),
        ];
        rows.extend(findings.iter().map(|finding| {
            let row = format!(
                "| {} | {} | {} | {} | {} |",
                self.1.path(&finding.location().to_string()).cell(),
                finding.kind(),
                finding.severity(),
                cell(finding.convention().unwrap_or_default()),
                cell(&finding.to_string())
            );
            let Some(all) = all else {
                return row;
            };
            // TJ's own text, so a filed item's address may link.
            match finding.filed() {
                Some(filed) => format!("{row} outside this change, filed as {} |", filed.place()),
                None if finding.in_change() => format!("{row} fix in this PR |"),
                None => format!(
                    "{row} outside this change, not filed: {} |",
                    cell(all.not_filed_because().unwrap_or("TJ didn't reach it"))
                ),
            }
        }));
        rows
    }

    /// The header, then the procedure and the plugins the review ran with, which every run's
    /// comment names.
    fn header(&self) -> Vec<String> {
        let standards = self.0.standards();
        let mut lines = self.heading();
        let parts: Vec<String> = standards
            .parts()
            .iter()
            .map(|part| {
                let procedure = part
                    .procedure()
                    .map_or_else(|| "TJ's default".to_owned(), |p| p.skill().to_string());
                format!(
                    "{} ({}, lane {}): {procedure}",
                    part.subject(),
                    Counted(part.paths().len(), "path"),
                    part.subject().lane()
                )
            })
            .collect();
        lines.push(format!("Procedures: {}.", parts.join("; ")));
        // A plugin can hold other things than conventions, and the review applied none of those.
        let (plugins, bare): (Vec<_>, Vec<_>) = standards
            .revisions()
            .iter()
            .partition(|revision| standards.has_conventions(revision.plugin()));
        let named = |revisions: Vec<&Revision>| -> Vec<String> {
            revisions
                .into_iter()
                .map(|revision| {
                    format!(
                        "`{}` at `{}`",
                        revision.plugin(),
                        &revision.pin().commit().as_str()[..12]
                    )
                })
                .collect()
        };
        let (mut plugins, bare) = (named(plugins), named(bare));
        // Only counted, since the repository's readers may not know what one clone selects.
        let own = standards
            .own()
            .iter()
            .filter(|plugin| standards.has_conventions(plugin))
            .count();
        if own > 0 {
            plugins.push(format!(
                "{} only the reviewer's clone selects",
                Counted(own, "plugin")
            ));
        }
        lines.push(
            if standards.revisions().is_empty()
                && standards.own().is_empty()
                && standards.skipped().is_empty()
                && !standards.private()
            {
                "Conventions: none selected.".to_owned()
            } else if plugins.is_empty() {
                "Conventions: none applied.".to_owned()
            } else {
                format!("Conventions: {}.", plugins.join(", "))
            },
        );
        if !bare.is_empty() {
            lines.push(format!(
                "Not reviewed against, since they hold no `skills/conventions/`: {}.",
                bare.join(", ")
            ));
        }
        if !standards.skipped().is_empty() {
            let skipped: Vec<String> = standards
                .skipped()
                .iter()
                .map(|identity| self.inline(&identity.to_string()))
                .collect();
            lines.push(format!(
                "Not reviewed against, since TJ doesn't pin them: {}.",
                skipped.join(", ")
            ));
        }
        lines
    }

    fn reviewed(&self, findings: &Findings, native: &str) -> Vec<String> {
        let mut lines = self.header();
        lines.push(String::new());
        let blocking: Vec<&Finding> = findings.blocking().collect();
        // Before the tables, which a long comment cuts, so the reason always stays.
        if let Some(reason) = findings.unfiled() {
            lines.extend([
                format!(
                    "TJ filed no more of the findings outside this change: {}",
                    self.inline(reason)
                ),
                String::new(),
                "That doesn't change the status. Once the cause is gone, the next review files \
                 them and links any filed already."
                    .to_owned(),
                String::new(),
            ]);
        }
        if !findings.unread().is_empty() {
            lines.push(
                "**The review did not finish: the reviewer could not read all of the change.**"
                    .to_owned(),
            );
            lines.extend([
                String::new(),
                "**Not read in full, so this is no review:**".to_owned(),
                String::new(),
            ]);
            lines.extend(
                findings
                    .unread()
                    .iter()
                    .map(|path| format!("- {}", self.path(path))),
            );
            lines.extend([
                String::new(),
                "What it found in the rest:".to_owned(),
                String::new(),
            ]);
        }
        // Before the tables, which a long comment cuts, so it always names what TJ filed.
        let mut filed: Vec<&str> = Vec::new();
        for place in findings
            .others()
            .filter_map(Finding::filed)
            .map(Filed::place)
        {
            if !filed.contains(&place) {
                filed.push(place);
            }
        }
        if !filed.is_empty() {
            lines.extend([
                format!("Filed outside this change: {}.", filed.join(", ")),
                String::new(),
            ]);
        }
        if blocking.is_empty() {
            lines.push(if findings.unread().is_empty() {
                "**No blocking findings.**".to_owned()
            } else {
                "No blocking findings.".to_owned()
            });
        } else {
            lines.push(format!(
                "**{}.**",
                Counted(blocking.len(), "blocking finding")
            ));
            lines.push(String::new());
            lines.extend(self.table(&blocking, None));
        }
        let others: Vec<&Finding> = findings.others().collect();
        if !others.is_empty() {
            let advice = if others.iter().any(|finding| finding.in_change()) {
                " Fix each marked for this PR before merging; the next review at the new head \
                 confirms it."
            } else {
                ""
            };
            lines.extend([
                String::new(),
                format!("{} not blocking.{advice}", others.len()),
                String::new(),
            ]);
            lines.extend(self.table(&others, Some(findings)));
        }
        if !findings.dismissed().is_empty() {
            lines.extend([
                String::new(),
                "Built-in findings the second pass dropped:".to_owned(),
                String::new(),
            ]);
            lines.extend(
                findings
                    .dismissed()
                    .iter()
                    .map(|item| format!("- {}: {}", item.native(), self.inline(item.reason()))),
            );
        }
        if !findings.gaps().is_empty() {
            lines.extend([String::new(), "Not checked:".to_owned(), String::new()]);
            lines.extend(
                findings
                    .gaps()
                    .iter()
                    .map(|gap| format!("- {}", self.inline(gap))),
            );
        }
        let mut lines = Body(lines).within(LIMIT - NATIVE_ROOM);
        let used: usize = lines.iter().map(|line| line.len() + 1).sum();
        let native = self.1.apply(native);
        lines.extend(
            Details {
                summary: "The built-in reviewer's output",
                text: &native,
            }
            .lines(LIMIT.saturating_sub(used)),
        );
        lines
    }
}

impl fmt::Display for Comment<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines = match self.0.outcome() {
            Outcome::Reviewed { findings, native } => self.reviewed(findings, native),
            Outcome::Incomplete(reason) => {
                let mut lines = self.header();
                lines.extend([
                    String::new(),
                    format!(
                        "**The review did not finish:** {}",
                        self.inline(&reason.to_string())
                    ),
                    String::new(),
                    "The `review` status is `error`, which blocks the merge. Run `tj review` \
                     again."
                        .to_owned(),
                ]);
                lines
            }
        };
        for line in lines {
            writeln!(f, "{line}")?;
        }
        Ok(())
    }
}

/// Text shown collapsed under its summary, in a fence longer than any run of backticks it
/// holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Details<'a> {
    summary: &'a str,
    text: &'a str,
}

impl Details<'_> {
    /// The block's lines, the whole block within `limit` bytes.
    fn lines(&self, limit: usize) -> Vec<String> {
        let summary = self.summary;
        // A long run of backticks becomes a note, so the fence stays short.
        let mut text = self
            .text
            .trim()
            .backtick_runs()
            .map(|(run, is_ticks)| {
                if is_ticks && run.len() >= 10 {
                    format!("[{} backticks]", run.len())
                } else {
                    run.to_owned()
                }
            })
            .collect::<String>();
        // The block's own lines: the summary, two fences of at most ten backticks, the cut note.
        let room = limit.saturating_sub(summary.len() + CUT.len() + 100);
        if text.len() > room {
            let end = text.floor_char_boundary(room);
            text.truncate(end);
            text = format!("{text}\n{CUT}");
        }
        let longest = text
            .backtick_runs()
            .filter(|(_, is_ticks)| *is_ticks)
            .map(|(run, _)| run.len())
            .max()
            .unwrap_or(0);
        let fence = "`".repeat((longest + 1).max(3));
        vec![
            String::new(),
            format!("<details><summary>{summary}</summary>"),
            String::new(),
            format!("{fence}text"),
            text,
            fence,
            String::new(),
            "</details>".to_owned(),
        ]
    }
}

/// A comment's lines before the built-in reviewer's output.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Body(Vec<String>);

impl Body {
    /// The lines that fit in `limit` bytes, and a note of how many didn't.
    fn within(self, limit: usize) -> Vec<String> {
        let mut used = CUT.len() + 40;
        let total = self.0.len();
        let mut kept = Vec::with_capacity(total);
        for (index, line) in self.0.into_iter().enumerate() {
            used += line.len() + 1;
            if used > limit {
                kept.extend([
                    String::new(),
                    format!("{CUT} {} more lines.", total - index),
                ]);
                return kept;
            }
            kept.push(line);
        }
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        client::{Client, Effort},
        forge::Oid,
        lane::Lane,
        plugin::{Name, Pin, Revision},
        review::{
            Candidate, Dismissal, Filed, Findings, Kind, Location, Part, Procedure, Reviewer,
            Scope, Severity, Skill, Standards,
            ports::{CheckoutError, FileError, Unfinished},
            subject::Subject,
        },
        standards,
    };

    fn finding(kind: Kind, summary: &str) -> Finding {
        Finding::new(
            Location::new("src/a.rs".to_owned(), Some(7)).unwrap(),
            kind,
            Severity::High,
            (kind == Kind::Standards).then(|| "example:comments".to_owned()),
            summary.to_owned(),
            "It breaks.".to_owned(),
            None,
        )
        .unwrap()
    }

    struct Fixture {
        candidate: Candidate,
        reviewer: Reviewer,
        standards: Standards,
        hidden: Hidden,
    }

    impl Fixture {
        fn new() -> Self {
            let oid = |c: char| Oid::parse(&c.to_string().repeat(40)).unwrap();
            Self {
                candidate: Candidate::new(oid('a'), oid('b')),
                reviewer: Reviewer::new(
                    Client::Claude,
                    Lane::L4,
                    "sonnet".to_owned(),
                    Effort::new("high".to_owned()).unwrap(),
                ),
                standards: Standards::new(
                    vec![Revision::new(
                        Name::parse("example").unwrap(),
                        Pin::parse(&"c".repeat(40)).unwrap(),
                    )],
                    standards::Skills::new([standards::Skill::new(
                        Name::parse("example").unwrap(),
                        "rules".to_owned(),
                        String::new(),
                    )
                    .unwrap()]),
                    vec![
                        Part::new(
                            Subject::Code,
                            vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()],
                            Some(Procedure::new(
                                Skill::parse("example:review").unwrap(),
                                String::new(),
                            )),
                        ),
                        Part::new(Subject::Documents, vec!["README.md".to_owned()], None),
                    ],
                ),
                hidden: Hidden(vec![("/home/alice".to_owned(), "~")]),
            }
        }

        fn comment(&self, outcome: Outcome<'_>) -> String {
            Comment::new(
                Report::new(&self.candidate, &self.reviewer, &self.standards, outcome),
                &self.hidden,
            )
            .to_string()
        }
    }

    #[test]
    fn the_comment_names_the_head_range_reviewer_procedure_and_conventions() {
        let fixture = Fixture::new();
        let mut findings = Findings::new(
            vec![
                finding(Kind::Defect, "Off by one."),
                Finding::new(
                    Location::new("src/a.rs".to_owned(), Some(7)).unwrap(),
                    Kind::Preference,
                    Severity::Medium,
                    None,
                    "Rename.".to_owned(),
                    "It breaks.".to_owned(),
                    None,
                )
                .unwrap(),
                Finding::new(
                    Location::new("src/b.rs".to_owned(), None).unwrap(),
                    Kind::Defect,
                    Severity::Low,
                    None,
                    "Old leak.".to_owned(),
                    "It breaks.".to_owned(),
                    None,
                )
                .unwrap()
                .reaching(Scope::Outside, false),
            ],
            vec![Dismissal::new(1, "Not reachable.".to_owned())],
            vec!["Windows".to_owned()],
        );
        let issue = "https://github.com/o/r/issues/9";
        findings.file(
            |finding| finding.location().to_string(),
            |_| Ok(Filed::new("#9".to_owned(), Some(issue.to_owned()))),
        );
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "[P1] Off by one",
        });
        for expected in [
            &format!("## TJ review of `{}`", "b".repeat(40)),
            &format!("Range `{}..{}`", "a".repeat(40), "b".repeat(40)),
            "Reviewer: claude, `sonnet` at `high` (lane L4, for its code).",
            "Procedures: code (2 paths, lane L4): example:review; documents (1 path, lane L4): \
             TJ's default.",
            "Conventions: `example` at `cccccccccccc`.",
            "**1 blocking finding.**",
            "| ` src/a.rs:7 ` | defect | HIGH |  | ` Off by one. It breaks. ` |",
            "2 not blocking. Fix each marked for this PR before merging",
            "| ` src/a.rs:7 ` | preference | MEDIUM |  | ` Rename. It breaks. ` | fix in this PR |",
            "| ` Old leak. It breaks. ` | outside this change, filed as https://github.com/o/r/issues/9 |",
            "Filed outside this change: https://github.com/o/r/issues/9.",
            "- 1: ` Not reachable. `",
            "Not checked:",
            "```text\n[P1] Off by one\n```",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn a_refused_filing_keeps_the_findings_and_marks_what_it_did_not_file() {
        let fixture = Fixture::new();
        // Each on a file of its own, so each is its own item.
        let outside = |summary: &str| {
            Finding::new(
                Location::new(format!("src/{summary}rs"), None).unwrap(),
                Kind::Defect,
                Severity::Low,
                None,
                summary.to_owned(),
                "It breaks.".to_owned(),
                None,
            )
            .unwrap()
            .reaching(Scope::Outside, false)
        };
        let mut findings = Findings::new(
            vec![
                finding(Kind::Defect, "Off by one."),
                outside("Old leak."),
                outside("Old race."),
            ],
            Vec::new(),
            Vec::new(),
        );
        let mut filed = 0;
        findings.file(
            |finding| finding.location().to_string(),
            |_| {
                filed += 1;
                if filed == 1 {
                    Ok(Filed::new("#9".to_owned(), None))
                } else {
                    Err(FileError::Refused("HTTP 410".into()))
                }
            },
        );
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "",
        });
        for expected in [
            "TJ filed no more of the findings outside this change: ` could not file a finding outside the change `",
            "That doesn't change the status. Once the cause is gone, the next review files them and links any filed already.",
            "**1 blocking finding.**",
            "` Old leak. It breaks. ` | outside this change, filed as #9 |",
            "` Old race. It breaks. ` | outside this change, not filed: ` could not file a finding outside the change ` |",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn a_cut_comment_still_names_what_tj_filed_or_why_not_and_asks_no_fix_of_none() {
        let fixture = Fixture::new();
        let long = "y".repeat(crate::github::pull::ITEM_LIMIT);
        let kept = || {
            let mut kept: Vec<Finding> = (0..40).map(|_| finding(Kind::Defect, &long)).collect();
            kept.push(
                Finding::new(
                    Location::new("src/b.rs".to_owned(), None).unwrap(),
                    Kind::Defect,
                    Severity::Low,
                    None,
                    "Old leak.".to_owned(),
                    "It breaks.".to_owned(),
                    None,
                )
                .unwrap()
                .reaching(Scope::Outside, false),
            );
            kept
        };
        let mut findings = Findings::new(kept(), Vec::new(), Vec::new());
        findings.file(
            |finding| finding.location().to_string(),
            |_| Ok(Filed::new("#9".to_owned(), None)),
        );
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "",
        });
        assert!(text.contains(CUT), "{text}");
        assert!(!text.contains("Old leak."));
        assert!(text.contains("Filed outside this change: #9."));
        assert!(!text.contains("Fix each marked"));
        let mut refused = Findings::new(kept(), Vec::new(), Vec::new());
        refused.file(
            |finding| finding.location().to_string(),
            |_| Err(FileError::Refused("HTTP 410".into())),
        );
        let text = fixture.comment(Outcome::Reviewed {
            findings: &refused,
            native: "",
        });
        assert!(text.contains(CUT), "{text}");
        assert!(text.contains("TJ filed no more of the findings outside this change: ` could not file a finding outside the change `"));
    }

    #[test]
    fn a_path_the_pull_request_names_shows_what_could_hide_or_reorder_it_escaped() {
        let fixture = Fixture::new();
        let hidden = Finding::new(
            Location::new("a\u{202e}b.rs".to_owned(), Some(3)).unwrap(),
            Kind::Defect,
            Severity::High,
            None,
            "Wrong.".to_owned(),
            "It breaks.".to_owned(),
            None,
        )
        .unwrap();
        let findings = Findings::new(vec![hidden], Vec::new(), Vec::new())
            .also_unread(&["c\nd.bin".to_owned()]);
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "",
        });
        assert!(text.contains(r"a\u{202e}b.rs:3"), "{text}");
        assert!(text.contains(r"c\nd.bin"), "{text}");
        assert!(!text.contains('\u{202e}'), "{text}");
    }

    #[test]
    fn a_finding_that_blocks_by_exposing_says_so() {
        let fixture = Fixture::new();
        let exposing = Finding::new(
            Location::new("src/b.rs".to_owned(), None).unwrap(),
            Kind::Preference,
            Severity::Low,
            None,
            "Logs the token.".to_owned(),
            "It leaks.".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Change, true);
        let findings = Findings::new(vec![exposing], Vec::new(), Vec::new());
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "",
        });
        assert!(
            text.contains(
                "` Could expose a secret, credential or private file: Logs the token. It leaks. `"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_local_folder_is_hidden_before_long_text_is_cut() {
        let fixture = Fixture::new();
        let long = format!(
            "{} /home/alice/a.rs",
            "y".repeat(crate::github::pull::ITEM_LIMIT - 9)
        );
        let findings = Findings::new(
            vec![finding(Kind::Defect, &long)],
            Vec::new(),
            vec![long.clone()],
        );
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: "/home/alice/b.rs",
        });
        assert!(!text.contains("/home/al"), "{text}");
        assert!(text.contains("~/a.rs"), "{text}");
        assert!(text.contains("~/b.rs"), "{text}");
    }

    #[test]
    fn an_incomplete_review_says_why_and_that_the_status_blocks() {
        let fixture = Fixture::new();
        let error = Unfinished::Checkout(CheckoutError::Changed);
        let text = fixture.comment(Outcome::Incomplete(&error));
        assert!(
            text.contains("**The review did not finish:** ` the reviewer changed the checkout")
        );
        assert!(text.contains("The `review` status is `error`"));
        assert!(
            text.contains("\nProcedures: code (2 paths, lane L4): example:review;"),
            "{text}"
        );
        assert!(
            text.contains("\nConventions: `example` at `cccccccccccc`."),
            "{text}"
        );

        // Only what failed: the error behind it can hold Git's output and local paths.
        let error = Unfinished::Checkout(CheckoutError::Unreadable(
            "git status failed: fatal: /home/someone/checkout".into(),
        ));
        let text = fixture.comment(Outcome::Incomplete(&error));
        assert!(text.contains("could not check the checkout"), "{text}");
        assert!(!text.contains("someone"), "{text}");
    }

    #[test]
    fn native_output_cannot_close_its_fence() {
        let lines = Details {
            summary: "s",
            text: "a ```` b ``````````` c",
        }
        .lines(1000);
        assert_eq!(lines[3], "`````text");
        assert_eq!(lines[4], "a ```` b [11 backticks] c");
        assert_eq!(lines[5], "`````");
        let cut = Details {
            summary: "s",
            text: &"é".repeat(200),
        }
        .lines(51 + 1 + CUT.len() + 100);
        assert!(cut[4].ends_with(CUT));
        assert_eq!(
            Details {
                summary: "s",
                text: "plain"
            }
            .lines(100)[3],
            "```text"
        );
    }

    #[test]
    fn a_long_comment_keeps_within_the_limit_and_says_what_it_cut() {
        let fixture = Fixture::new();
        let many: Vec<Finding> = (0..200)
            .map(|index| finding(Kind::Defect, &format!("{index} {}", "y".repeat(1_000))))
            .collect();
        let findings = Findings::new(many, Vec::new(), Vec::new());
        let native = "z".repeat(100_000);
        let text = fixture.comment(Outcome::Reviewed {
            findings: &findings,
            native: &native,
        });
        assert!(text.len() <= LIMIT, "{}", text.len());
        assert!(text.contains("more lines."));
        assert!(text.contains(&format!("zzz\n{CUT}")));
    }
}
