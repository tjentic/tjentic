use std::{fmt, mem};

use thiserror::Error;

use super::{
    CUT, Hidden, StrExt as _,
    record::{self, StrExt as _},
};
use crate::domain::plugin::Marketplace;
use crate::domain::review::{
    Counted, Filed, Finding, Findings, Outcome, Report, Round,
    record::{Awaited, FindingId, Ledger, Record, Settled, Settlement, Tracked},
};

/// GitHub refuses a comment over 65,536 characters. Lengths here count bytes, which are never
/// fewer, so each comment fits whatever it holds.
const LIMIT: usize = 60_000;
/// What a continued comment keeps for its own heading and for repeating the header of the
/// table or folded block a break splits.
const OPENING: usize = 1_000;
/// What a comment that continues in the next keeps for closing a folded block and saying so.
const ENDING: usize = 200;

/// What the comment keeps for the rest when the record ends it: GitHub's limit less this is
/// the most the boxes and the record may take.
const REST_ROOM: usize = 10_000;

/// The record and its boxes don't fit in a comment, even with every settled finding left out.
#[derive(Debug, Error)]
#[error(
    "the review record's {open} open findings take {bytes} bytes, more than a GitHub comment \
     holds"
)]
pub(super) struct TooLarge {
    open: usize,
    bytes: usize,
}

/// The end of a comment that keeps a record: the decision boxes, then the record's block,
/// never cut.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Tail(Vec<String>);

impl Tail {
    /// The boxes and block for `ledger`'s record, offering "File" when TJ `files`, with the
    /// settled findings left out oldest first until it fits.
    pub(super) fn new(ledger: &Ledger, files: bool, hidden: &Hidden) -> Result<Self, TooLarge> {
        let record = ledger.record();
        let settled = record
            .tracked()
            .iter()
            .filter(|tracked| !tracked.is_open())
            .count();
        let mut bytes = 0;
        for dropped in 0..=settled {
            let kept = record.without_settled(dropped);
            let mut lines = Vec::new();
            let boxes = record::boxes(&kept, files);
            if !boxes.is_empty() {
                lines.extend([
                    String::new(),
                    if kept.awaited() == Some(Awaited::Decision) {
                        "**Your decision.** Tick, then run `tj review` again: ticking runs nothing \
                         by itself."
                    } else {
                        "**Decide now, or let the author fix them.** Tick, then run `tj review` \
                         again: ticking runs nothing by itself."
                    }
                    .to_owned(),
                    String::new(),
                ]);
                lines.extend(boxes);
            }
            lines.extend([
                String::new(),
                record::block(&kept, ledger.skipped(), hidden),
            ]);
            bytes = lines.iter().map(|line| line.len() + 1).sum();
            if bytes <= LIMIT - REST_ROOM {
                return Ok(Self(lines));
            }
        }
        Err(TooLarge {
            open: record.open().count(),
            bytes,
        })
    }

    fn len(&self) -> usize {
        self.0.iter().map(|line| line.len() + 1).sum()
    }
}

/// A review's report as one Markdown comment.
///
/// The pull request can steer what the reviewer writes, and the comment is posted as the
/// developer, so the reviewer's text is shown inert: no mention, image, link, HTML or line
/// break, and its output in a fence it can't close. No marker of TJ's blocks survives in it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Comment<'a>(Report<'a>, &'a Hidden, Option<&'a Tail>);

impl<'a> Comment<'a> {
    /// The comment for `report`, with each of the `hidden` folders shown as its placeholder,
    /// ending with `tail` when it keeps a record.
    pub(super) fn new(report: Report<'a>, hidden: &'a Hidden, tail: Option<&'a Tail>) -> Self {
        Self(report, hidden, tail)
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
        let candidate = report.candidate();
        let range = match candidate.since() {
            Some(since) => format!(
                "Reviewed what changed since round {}, `{}`: its head `{}` moved onto today's \
                 base, to this head. The whole pull request, `{}`, was there for context.",
                since.round(),
                candidate.reviewed_range(),
                since.previous().as_str(),
                candidate.range()
            ),
            None => format!(
                "Range `{}`: the whole pull request, from its merge base with the base branch \
                 to this head.",
                candidate.range()
            ),
        };
        // A model identifier can itself contain Markdown, including backticks.
        let model = |name: &str| {
            let name = self.1.path(name);
            if name.contains('`') {
                name.inline()
            } else {
                format!("`{name}`")
            }
        };
        let mut lines = vec![
            format!("## TJ review of `{}`", candidate.head().as_str()),
            String::new(),
            range,
            // The reason is the caller's text, so it is shown inert too.
            format!(
                "Reviewer: {}, {} at `{}` (lane {}: {}).",
                reviewer.agent(),
                model(reviewer.model()),
                reviewer.effort().as_str(),
                reviewer.lane(),
                self.inline(reviewer.reason().as_str())
            ),
        ];
        if let Some((lane, others)) = reviewer.limited().split_first() {
            let others: Vec<String> = others
                .iter()
                .map(|other| format!(" and {}", model(other)))
                .collect();
            lines.push(format!(
                "{} did this review because {}, the lane's model,{others} reached a usage \
                 or spend limit. The next review tries {first} first.",
                model(reviewer.model()),
                model(lane),
                first = model(lane),
                others = others.concat()
            ));
        }
        lines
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
        let tracks = self.0.round().is_some();
        let (id, id_rule) = if tracks {
            ("| ID ", "| --- ")
        } else {
            ("", "")
        };
        let mut rows = vec![
            format!("{id}| Where | Kind | Severity | Convention | Finding |{head}"),
            format!("{id_rule}| --- | --- | --- | --- | --- |{rule}"),
        ];
        rows.extend(findings.iter().map(|finding| {
            let id = match (tracks, finding.tracked()) {
                (false, _) => String::new(),
                (true, Some(id)) => format!("| {id} "),
                (true, None) => "| – ".to_owned(),
            };
            let row = format!(
                "{id}| {} | {} | {} | {} | {} |",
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
            if let Some(filed) = self.followed_up(finding) {
                return format!("{row} filed as {} |", filed.place());
            }
            match finding.filed() {
                Some(filed) => format!("{row} outside this change, filed as {} |", filed.place()),
                None if finding.in_change() && tracks && finding.tracked().is_none() => {
                    format!("{row} not tracked: on lines this round didn't change |")
                }
                None if finding.in_change() => format!("{row} fix in this PR |"),
                None => {
                    let why = cell(all.not_filed_because().unwrap_or("TJ didn't reach it"));
                    let Some(id) = finding.tracked() else {
                        return format!("{row} outside this change, not filed: {why} |");
                    };
                    let tick = if self.0.round().is_some_and(|round| round.follows_up()) {
                        format!(", until File {id} is ticked")
                    } else {
                        String::new()
                    };
                    // One the record tracks as an earlier finding names it was never filed.
                    let named = finding
                        .reopens()
                        .and_then(|earlier| self.0.round()?.record().find(earlier))
                        .is_some();
                    if named {
                        format!("{row} outside this change, tracked as {id}{tick} |")
                    } else {
                        format!(
                            "{row} outside this change, not filed, so tracked as {id}{tick}: \
                             {why} |"
                        )
                    }
                }
            }
        }));
        rows
    }

    /// The item the record holds `finding` as filed as, once this round tracked it.
    fn followed_up(&self, finding: &Finding) -> Option<&'a Filed> {
        self.0.round()?.record().find(finding.tracked()?)?.filed()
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
                    "{} ({}): {procedure}",
                    part.subject(),
                    Counted(part.paths().len(), "path")
                )
            })
            .collect();
        lines.push(format!("Procedures: {}.", parts.join("; ")));
        let plugins: Vec<String> = standards
            .revisions()
            .iter()
            .map(|revision| {
                format!(
                    "`{}` at `{}`",
                    revision.plugin(),
                    &revision.pin().commit().as_str()[..12]
                )
            })
            .collect();
        lines.push(
            if plugins.is_empty()
                && standards.skipped().is_empty()
                && standards.replaced().is_empty()
                && !standards.private()
            {
                "Conventions: none selected.".to_owned()
            } else if plugins.is_empty() {
                "Conventions: none applied.".to_owned()
            } else {
                format!("Conventions: {}.", plugins.join(", "))
            },
        );
        if !standards.skipped().is_empty() {
            let skipped: Vec<String> = standards
                .skipped()
                .iter()
                .map(|identity| self.inline(&identity.to_string()))
                .collect();
            lines.push(format!(
                "Not reviewed against, being from another marketplace: {}.",
                skipped.join(", ")
            ));
        }
        if !standards.replaced().is_empty() {
            let replaced: Vec<String> = standards
                .replaced()
                .iter()
                .map(|identity| self.inline(identity))
                .collect();
            lines.push(format!(
                "Not reviewed against, being from a replaced marketplace: {}. Select each from \
                 the `{}` marketplace instead.",
                replaced.join(", "),
                Marketplace::NAME
            ));
        }
        lines
    }

    fn reviewed(&self, findings: &Findings, native: &str) -> Vec<String> {
        let mut lines = self.header();
        lines.push(String::new());
        let round = self.0.round();
        if let Some(round) = round {
            lines.extend(self.round(round, findings));
        }
        // Before the tables, so a comment continued in others says it in its first.
        if let Some(reason) = findings.unfiled() {
            lines.extend([
                format!(
                    "TJ filed no more of the findings outside this change: {}",
                    self.inline(reason)
                ),
                String::new(),
                match round {
                    Some(round) if round.follows_up() => {
                        "That doesn't change the status. TJ tracks each one it didn't file, open \
                         and not blocking: tick its File box and run `tj review` again to file it."
                    }
                    Some(_) => {
                        "That doesn't change the status. TJ tracks each one it didn't file, open \
                         and not blocking."
                    }
                    None => "That doesn't change the status.",
                }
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
        // Before the tables, so a comment continued in others names what TJ filed in its first.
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
        // With a record, what blocks is what it holds open after this round, whichever round
        // raised it: a finding this round that names a waived or filed one doesn't block.
        let (blocking, others, folded) = match round {
            Some(round) => {
                let record = round.record();
                let blockers: Vec<&Tracked> = record.blockers().collect();
                lines.extend(Shown(round.ledger(), self.1).blocking(&blockers));
                let counted = |finding: &&Finding| {
                    finding
                        .tracked()
                        .and_then(|id| record.find(id))
                        .is_some_and(Tracked::blocks)
                };
                let (folded, others): (Vec<&Finding>, Vec<&Finding>) = findings
                    .kept()
                    .iter()
                    .filter(|finding| !counted(finding))
                    .partition(|finding| finding.in_change() && finding.tracked().is_none());
                (Vec::new(), others, folded)
            }
            None => (
                findings.blocking().collect(),
                findings.others().collect(),
                Vec::new(),
            ),
        };
        if round.is_none() && blocking.is_empty() {
            lines.push(if findings.unread().is_empty() {
                "**No blocking findings.**".to_owned()
            } else {
                "No blocking findings.".to_owned()
            });
        } else if !blocking.is_empty() {
            lines.push(format!(
                "**{}.**",
                Counted(blocking.len(), "blocking finding")
            ));
            lines.push(String::new());
            lines.extend(self.table(&blocking, None));
        }
        if !others.is_empty() {
            let advice = if others
                .iter()
                .any(|finding| finding.in_change() && self.followed_up(finding).is_none())
            {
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
        if !folded.is_empty() {
            lines.extend([
                String::new(),
                format!(
                    "<details><summary>{} on lines this round didn't change, so not tracked\
                     </summary>",
                    Counted(folded.len(), "small finding")
                ),
                String::new(),
            ]);
            lines.extend(self.table(&folded, Some(findings)));
            lines.extend([String::new(), "</details>".to_owned()]);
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
        let native = self.1.apply(native);
        lines.extend(
            Details {
                summary: "The first pass's output",
                text: &native,
            }
            .lines(LIMIT - OPENING - ENDING),
        );
        lines
    }

    /// The round's part: where the record stands, the decisions applied before it, a verdict
    /// on each earlier finding, and while it waits a recommendation for each one left open.
    fn round(&self, round: Round<'_>, findings: &Findings) -> Vec<String> {
        let shown = Shown(round.ledger(), self.1);
        let record = round.record();
        let earned = round.progress().earned().then(|| {
            if self.0.candidate().since().is_some() {
                "TJ allowed this round itself: the push changed the file of every open blocker."
            } else {
                "TJ allowed this round itself: it couldn't compare the push with the last \
                 review, so it read the whole pull request."
            }
        });
        let mut lines = shown.standing(earned);
        // Past the limit, a round waits whether or not it made progress.
        if record.handover() && round.progress().stalled() && record.failing() < record.limit() {
            lines.extend([
                "This round fixed none of the blocking findings it started with, and found a \
                 new one, so TJ waits for fixes before the cap."
                    .to_owned(),
                String::new(),
            ]);
        }
        lines.extend(shown.applied());
        let earlier = round.progress().earlier();
        if !earlier.is_empty() {
            lines.extend([
                "**Earlier findings**".to_owned(),
                String::new(),
                "| ID | Finding | Verdict |".to_owned(),
                "| --- | --- | --- |".to_owned(),
            ]);
            for id in earlier {
                let Some(tracked) = record.find(*id) else {
                    continue;
                };
                let verdict = findings.verdict(*id).map_or_else(
                    || format!("{}", tracked.standing()),
                    |verdict| {
                        let said = if verdict.fixed() {
                            "Fixed"
                        } else {
                            "Still open"
                        };
                        let advice = tracked
                            .recommendation()
                            .filter(|_| !verdict.fixed())
                            .map_or_else(String::new, |recommendation| {
                                format!(
                                    " Recommend: {}, {}",
                                    recommendation.action(),
                                    recommendation.reason()
                                )
                            });
                        format!("{said}: {}{advice}", verdict.evidence())
                    },
                );
                lines.push(format!(
                    "| {id} | {} | {} |",
                    shown.finding(tracked),
                    self.1.apply(&verdict).cell()
                ));
            }
            lines.push(String::new());
        }
        lines.extend(shown.recommendations());
        lines
    }
}

/// A record's findings and the decisions applied to it, as a comment shows them.
#[derive(Debug, Clone, Copy)]
struct Shown<'a>(&'a Ledger, &'a Hidden);

impl Shown<'_> {
    /// `text`, which the reviewer wrote, in a table cell.
    fn cell(&self, text: &str) -> String {
        self.1.apply(text).cell()
    }

    /// Where the tracked finding is, and what it says, in a table cell.
    fn finding(&self, tracked: &Tracked) -> String {
        let wording = tracked.wording();
        format!(
            "{} {}",
            self.1.path(&wording.location().to_string()).cell(),
            self.cell(wording.summary())
        )
    }

    /// The round, the failing rounds against the limit, why TJ ran it when `earned` says it
    /// allowed it itself, and what the pull request waits for.
    fn standing(&self, earned: Option<&str>) -> Vec<String> {
        let record = self.0.record();
        // Past the limit, as after an earned round, there's no count left to reach.
        let failing = if record.failing() > record.limit() {
            format!("failing {}", record.failing())
        } else {
            format!("failing {} of {}", record.failing(), record.limit())
        };
        let mut opening = vec![format!("Round {}, {failing}.", record.round())];
        match record.awaited() {
            None => opening.extend(earned.map(str::to_owned)),
            Some(Awaited::Fixes) => {
                opening.extend(earned.map(str::to_owned));
                let more = record
                    .limit()
                    .saturating_add(record.cap().get())
                    .saturating_sub(record.failing());
                opening.push(format!(
                    "**Waiting for fixes, not for you.** TJ reviews the next push that changes \
                     {}. After {} it needs your decision.",
                    self.files(),
                    Counted(more as usize, "more failing round")
                ));
            }
            // Why TJ stopped opens it, rather than why it ran this last round.
            Some(Awaited::Decision) => opening.push(format!(
                "**Handed over: waiting for your decision.** The {} TJ allowed itself failed \
                 too. {} open, and no reviewer runs until a box below is ticked.",
                Counted(record.cap().get() as usize, "round"),
                Counted(record.blockers().count(), "blocking finding")
            )),
        }
        let mut lines = vec![opening.join(" ")];
        if self.0.skipped() > 0 && self.0.is_first() {
            lines.push(format!(
                "TJ skipped {} it couldn't read, and none before them could be read, so the \
                 review restarted at round 1.",
                Counted(self.0.skipped(), "review record")
            ));
        } else if self.0.skipped() > 0 {
            lines.push(format!(
                "TJ skipped {} it couldn't read, and used the one before.",
                Counted(self.0.skipped(), "newer review record")
            ));
        }
        lines.push(String::new());
        lines
    }

    /// Each file with an open blocker, and the blockers in it: "`a.rs` (R1-1) and `b.rs`
    /// (R1-2, R2-1)".
    fn files(&self) -> String {
        let mut files: Vec<(&str, Vec<FindingId>)> = Vec::new();
        for tracked in self.0.record().blockers() {
            let file = tracked.wording().location().file();
            match files.iter_mut().find(|(listed, _)| *listed == file) {
                Some((_, ids)) => ids.push(tracked.id()),
                None => files.push((file, vec![tracked.id()])),
            }
        }
        let mut named: Vec<String> = files
            .into_iter()
            .map(|(file, ids)| {
                let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
                format!("{} ({})", self.1.path(file).inline(), ids.join(", "))
            })
            .collect();
        match named.pop() {
            Some(last) if !named.is_empty() => format!("{} and {last}", named.join(", ")),
            last => last.unwrap_or_default(),
        }
    }

    /// The decisions applied since the last record, and what TJ filed.
    fn applied(&self) -> Vec<String> {
        let decided = self.0.decisions_applied();
        let mut said = Vec::new();
        if !decided.waived().is_empty() {
            let ids: Vec<String> = decided.waived().iter().map(ToString::to_string).collect();
            said.push(format!("waived {}", ids.join(", ")));
        }
        if decided.another_round() {
            said.push("allowed another round".to_owned());
        }
        let mut lines = Vec::new();
        if !said.is_empty() {
            lines.extend([
                format!("Decisions applied: {}.", said.join("; ")),
                String::new(),
            ]);
        }
        if !decided.filed().is_empty() {
            let filed: Vec<String> = decided
                .filed()
                .iter()
                .map(|(id, item)| format!("{id} as {}", item.place()))
                .collect();
            lines.extend([format!("Filed: {}.", filed.join("; ")), String::new()]);
        }
        for (id, why) in decided.unfileable() {
            lines.extend([
                format!(
                    "Not filed, so still open: {id}. {}",
                    self.1.apply(why).inline()
                ),
                String::new(),
            ]);
        }
        if let Some((ids, why)) = decided.unfiled()
            && !ids.is_empty()
        {
            let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
            lines.extend([
                format!(
                    "Not filed, so still open: {}. {}",
                    ids.join(", "),
                    self.1.apply(why).inline()
                ),
                String::new(),
            ]);
        }
        lines
    }

    /// The record's blocking findings after this round, whichever round raised them.
    fn blocking(&self, blockers: &[&Tracked]) -> Vec<String> {
        if blockers.is_empty() {
            return vec!["**No blocking findings.**".to_owned()];
        }
        let mut lines = vec![
            format!("**{}.**", Counted(blockers.len(), "blocking finding")),
            String::new(),
            "| ID | Where | Kind | Finding |".to_owned(),
            "| --- | --- | --- | --- |".to_owned(),
        ];
        lines.extend(blockers.iter().map(|tracked| {
            let wording = tracked.wording();
            let exposes = if tracked.effect().exposes() {
                "Could expose a secret, credential or private file: "
            } else {
                ""
            };
            format!(
                "| {} | {} | {} | {} |",
                tracked.id(),
                self.1.path(&wording.location().to_string()).cell(),
                self.cell(wording.label()),
                self.cell(&format!(
                    "{exposes}{} {}",
                    wording.summary(),
                    wording.consequence()
                ))
            )
        }));
        lines
    }

    /// While the pull request waits, a recommendation for each open finding.
    fn recommendations(&self) -> Vec<String> {
        let record = self.0.record();
        if !record.handover() {
            return Vec::new();
        }
        let mut lines = vec![
            "**Recommendations**".to_owned(),
            String::new(),
            "| ID | Finding | Recommendation |".to_owned(),
            "| --- | --- | --- |".to_owned(),
        ];
        lines.extend(record.open().map(|tracked| {
            let advice = tracked.recommendation().map_or_else(
                || "None given".to_owned(),
                |recommendation| {
                    format!("{}: {}", recommendation.action(), recommendation.reason())
                },
            );
            format!(
                "| {} | {} | {} |",
                tracked.id(),
                self.finding(tracked),
                self.cell(&advice)
            )
        }));
        lines.push(String::new());
        lines
    }

    /// The open findings, each with whether it blocks.
    fn open(&self) -> Vec<String> {
        let record = self.0.record();
        if record.open().next().is_none() {
            return Vec::new();
        }
        let mut lines = vec![
            "**Open findings**".to_owned(),
            String::new(),
            "| ID | Finding | Blocks |".to_owned(),
            "| --- | --- | --- |".to_owned(),
        ];
        lines.extend(record.open().map(|tracked| {
            format!(
                "| {} | {} | {} |",
                tracked.id(),
                self.finding(tracked),
                if tracked.blocks() { "Yes" } else { "No" }
            )
        }));
        lines.push(String::new());
        lines
    }
}

/// The comment of a run that reviewed nothing but changed the record: decisions applied, or
/// the record carried to a head whose author changed nothing.
#[derive(Debug, Clone, Copy)]
pub(super) struct Note<'a>(Settlement<'a>, &'a Hidden, &'a Tail);

impl<'a> Note<'a> {
    /// The comment for `settlement`, ending with `tail`.
    pub(super) fn new(settlement: Settlement<'a>, hidden: &'a Hidden, tail: &'a Tail) -> Self {
        Self(settlement, hidden, tail)
    }
}

impl Note<'_> {
    /// The note as GitHub takes it: one comment, or as many as it needs.
    pub(super) fn pages(&self) -> Pages {
        Pages::new(self.0.head().as_str(), self.lines(), Some(self.2))
    }

    /// The note's lines before its tail.
    fn lines(&self) -> Vec<String> {
        let settlement = &self.0;
        let ledger = settlement.ledger();
        let record: &Record = ledger.record();
        let shown = Shown(ledger, self.1);
        let mut lines = vec![
            format!("## TJ review of `{}`", settlement.head().as_str()),
            String::new(),
            match settlement.settled() {
                Settled::Carry => format!(
                    "Only the base branch merged in since round {}'s review, so no reviewer ran: \
                     the record moves to this head.",
                    record.round()
                ),
                // It isn't reviewed until a push earns a round or a decision allows one.
                _ if settlement.unreviewed() && record.awaited() == Some(Awaited::Fixes) => {
                    format!(
                        "Not reviewed: TJ reviews what changed since round {} once a push \
                         changes the file of every open blocker, so no reviewer ran.",
                        record.round()
                    )
                }
                _ if settlement.unreviewed() && record.handover() => format!(
                    "Not reviewed: what changed since round {} waits for a decision on its \
                     findings, so no reviewer ran.",
                    record.round()
                ),
                // Boxes ticked during the run ended the wait after it chose not to review.
                _ if settlement.unreviewed() => format!(
                    "Not reviewed: what changed since round {} isn't reviewed yet, so no \
                     reviewer ran. Run tj review again to review it.",
                    record.round()
                ),
                Settled::Recount | Settled::Wait | Settled::Again => format!(
                    "Nothing new to review since round {}, so no reviewer ran.",
                    record.round()
                ),
            },
            String::new(),
        ];
        lines.extend(shown.standing(None));
        lines.extend(shown.applied());
        lines.extend(shown.recommendations());
        if !record.handover() {
            lines.extend(shown.open());
        }
        let said = settlement.description(|file| self.1.path(file).inline());
        lines.push(format!("**{said}.**"));
        lines.iter().map(|line| line.respell()).collect()
    }
}

impl Comment<'_> {
    /// The comment as GitHub takes it: one comment, or as many as its findings need.
    pub(super) fn pages(&self) -> Pages {
        Pages::new(self.0.candidate().head().as_str(), self.lines(), self.2)
    }

    /// The comment's lines before its tail.
    fn lines(&self) -> Vec<String> {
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
        lines.iter().map(|line| line.respell()).collect()
    }
}

/// The whole comment as one text, however long, as the terminal shows it.
impl fmt::Display for Comment<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for line in self
            .lines()
            .iter()
            .chain(self.2.iter().flat_map(|tail| &tail.0))
        {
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
            // One element, so a comment continued in more never splits the fence from its text.
            format!("{fence}text\n{text}\n{fence}"),
            String::new(),
            "</details>".to_owned(),
        ]
    }
}

/// A run's comment as GitHub takes it: as many comments as its text needs, each within
/// [`LIMIT`], in the order TJ posts them. A break inside a table repeats the table's header, and
/// one inside a folded block closes it and folds the rest again, so each comment reads alone. The
/// tail ends the last, so the newest comment holds the record and its boxes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Pages(Vec<String>);

impl Pages {
    /// `lines`, then `tail`, for the review of `head`, split where they pass [`LIMIT`]. Each
    /// line is far shorter than a comment: a finding's text is cut to `ITEM_LIMIT` characters
    /// and the first pass's output to a comment's room.
    fn new(head: &str, lines: Vec<String>, tail: Option<&Tail>) -> Self {
        const CLOSE: &str = "</details>";
        let mut done: Vec<Vec<String>> = Vec::new();
        let mut current: Vec<String> = Vec::new();
        let mut used = 0;
        let mut table: Option<[String; 2]> = None;
        let mut folded: Option<String> = None;
        for line in lines {
            let row = line.starts_with('|');
            let rule = line.starts_with("| ---");
            if used + line.len() + 1 + ENDING > LIMIT {
                // A table's header row goes with its rule.
                let header = if rule { current.pop() } else { None };
                if folded.is_some() {
                    current.extend([String::new(), CLOSE.to_owned()]);
                }
                done.push(mem::take(&mut current));
                used = OPENING;
                if let Some(summary) = &folded {
                    current.extend([summary.clone(), String::new()]);
                }
                match (header, &table) {
                    (Some(header), _) => current.push(header),
                    (None, Some(header)) if row => current.extend(header.iter().cloned()),
                    (None, _) => {}
                }
            }
            if rule {
                table = current.last().map(|header| [header.clone(), line.clone()]);
            } else if !row {
                table = None;
            }
            if line.starts_with("<details>") {
                folded = Some(line.clone());
            } else if line == CLOSE {
                folded = None;
            }
            used += line.len() + 1;
            current.push(line);
        }
        if let Some(tail) = tail {
            if used + tail.len() > LIMIT {
                done.push(mem::take(&mut current));
            }
            current.extend(tail.0.iter().cloned());
        }
        done.push(current);
        let count = done.len();
        let pages = done
            .into_iter()
            .enumerate()
            .map(|(index, mut lines)| {
                if index > 0 {
                    lines.splice(
                        0..0,
                        [
                            format!("## TJ review of `{head}`, part {} of {count}", index + 1),
                            String::new(),
                        ],
                    );
                }
                if index + 1 < count {
                    lines.extend([
                        String::new(),
                        format!(
                            "**Continued in part {} of {count}, the next comment.**",
                            index + 2
                        ),
                    ]);
                }
                lines
                    .iter()
                    .flat_map(|line| [line.as_str(), "\n"])
                    .collect()
            })
            .collect();
        Self(pages)
    }

    /// The comments' texts, in the order TJ posts them: never none.
    pub(super) fn texts(&self) -> &[String] {
        &self.0
    }

    /// The comments' texts, as [`Self::texts`] gives them.
    pub(super) fn into_texts(self) -> Vec<String> {
        self.0
    }

    /// The comments, the first beginning with `lead`.
    #[must_use]
    pub(super) fn lead(mut self, lead: &str) -> Self {
        if let Some(first) = self.0.first_mut() {
            first.insert_str(0, lead);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        client::Effort,
        forge::Oid,
        lane::{Lane, Reason, Stated},
        plugin::{Name, Pin, Revision},
        review::{
            Candidate, Dismissal, Filed, Findings, Kind, Location, Model, Part, Procedure,
            Reviewer, Scope, Severity, Skill, Standards,
            ports::{CheckoutError, FileError, Unfinished},
            subject::Subject,
        },
        slug::Slug,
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

    #[test]
    fn a_break_inside_a_folded_block_or_a_table_closes_the_block_and_repeats_the_header() {
        let row = format!("| {} |", "x".repeat(10_000));
        let mut lines = vec![
            "<details><summary>Folded</summary>".to_owned(),
            String::new(),
            "| Finding |".to_owned(),
            "| --- |".to_owned(),
        ];
        lines.extend((0..12).map(|_| row.clone()));
        lines.push("</details>".to_owned());

        let pages = Pages::new("abc", lines, None);

        let texts = pages.texts();
        assert!(texts.len() > 1, "{}", texts.len());
        for (index, text) in texts.iter().enumerate() {
            assert!(text.len() <= LIMIT, "{}", text.len());
            assert_eq!(text.matches("<details>").count(), 1, "{text}");
            assert_eq!(text.matches("</details>").count(), 1, "{text}");
            assert!(text.contains("| Finding |\n| --- |\n| x"), "{text}");
            if index > 0 {
                assert!(text.starts_with(&format!(
                    "## TJ review of `abc`, part {} of {}",
                    index + 1,
                    texts.len()
                )));
            }
            if index + 1 < texts.len() {
                assert!(text.ends_with("the next comment.**\n"), "{text}");
            }
        }
        assert_eq!(texts.concat().matches(&row).count(), 12);
    }

    #[test]
    fn a_table_s_header_row_stays_with_its_rule() {
        let lines = vec![
            "x".repeat(LIMIT - ENDING - 20),
            "| Finding |".to_owned(),
            "| --- |".to_owned(),
            "| y |".to_owned(),
        ];

        let pages = Pages::new("abc", lines, None);

        let texts = pages.texts();
        assert_eq!(texts.len(), 2);
        assert!(!texts[0].contains("| Finding |"), "{}", texts[0]);
        assert!(
            texts[1].contains("| Finding |\n| --- |\n| y |"),
            "{}",
            texts[1]
        );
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
                candidate: Candidate::new("main".to_owned(), oid('a'), oid('b')),
                reviewer: Reviewer::new(
                    Slug::parse("claude").unwrap(),
                    // It mentions a team, which the comment must show inert.
                    Stated {
                        lane: Lane::L4,
                        reason: Reason::new("Ordinary review for @team").unwrap(),
                    },
                    Model::new("sonnet".to_owned(), Effort::new("high".to_owned()).unwrap())
                        .unwrap(),
                ),
                standards: Standards::new(
                    vec![Revision::new(
                        Name::parse("example").unwrap(),
                        Pin::parse(&"c".repeat(40)).unwrap(),
                    )],
                    standards::Skills::new([]),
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
                None,
            )
            .to_string()
        }

        fn pages(&self, outcome: Outcome<'_>) -> Pages {
            Comment::new(
                Report::new(&self.candidate, &self.reviewer, &self.standards, outcome),
                &self.hidden,
                None,
            )
            .pages()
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
            "Reviewer: claude, `sonnet` at `high` (lane L4: ` Ordinary review for @team `).",
            "Procedures: code (2 paths): example:review; documents (1 path): TJ's default.",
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
            "That doesn't change the status.",
            "**1 blocking finding.**",
            "` Old leak. It breaks. ` | outside this change, filed as #9 |",
            "` Old race. It breaks. ` | outside this change, not filed: ` could not file a finding outside the change ` |",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn a_continued_comment_names_what_tj_filed_or_why_not_in_its_first_and_asks_no_fix_of_none() {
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
        let pages = fixture.pages(Outcome::Reviewed {
            findings: &findings,
            native: "",
        });
        let texts = pages.texts();
        assert!(texts.len() > 1, "{}", texts.len());
        assert!(texts[0].contains("Filed outside this change: #9."));
        let text = texts.concat();
        assert!(text.contains("Old leak."), "{text}");
        assert!(!text.contains("Fix each marked"));
        let mut refused = Findings::new(kept(), Vec::new(), Vec::new());
        refused.file(
            |finding| finding.location().to_string(),
            |_| Err(FileError::Refused("HTTP 410".into())),
        );
        let pages = fixture.pages(Outcome::Reviewed {
            findings: &refused,
            native: "",
        });
        let text = &pages.texts()[0];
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
    fn a_review_models_name_is_inert_even_when_it_holds_markdown() {
        let mut fixture = Fixture::new();
        let model = Model::new(
            "a` ![image](https://example.org/) `b".to_owned(),
            Effort::new("deep".to_owned()).unwrap(),
        )
        .unwrap();
        fixture.reviewer = Reviewer::new(
            Slug::parse("paper-kite").unwrap(),
            Stated {
                lane: Lane::L4,
                reason: Reason::new("Ordinary review").unwrap(),
            },
            model,
        );
        let text = fixture.comment(Outcome::Incomplete(&Unfinished::Checkout(
            CheckoutError::Changed,
        )));
        assert!(
            text.contains(
                "Reviewer: paper-kite, `` a` ![image](https://example.org/) `b `` at `deep`"
            ),
            "{text}"
        );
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
            text.contains("\nProcedures: code (2 paths): example:review;"),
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
        assert_eq!(lines[3], "`````text\na ```` b [11 backticks] c\n`````");
        let cut = Details {
            summary: "s",
            text: &"é".repeat(200),
        }
        .lines(51 + 1 + CUT.len() + 100);
        assert!(cut[3].ends_with(&format!("{CUT}\n```")), "{cut:?}");
        assert_eq!(
            Details {
                summary: "s",
                text: "plain"
            }
            .lines(1000)[3],
            "```text\nplain\n```"
        );
    }

    #[test]
    fn a_long_comment_continues_in_more_each_within_the_limit_and_loses_no_finding() {
        let fixture = Fixture::new();
        let many: Vec<Finding> = (0..200)
            .map(|index| finding(Kind::Defect, &format!("F{index}. {}", "y".repeat(1_000))))
            .collect();
        let findings = Findings::new(many, Vec::new(), Vec::new());
        let native = "z".repeat(100_000);
        let pages = fixture.pages(Outcome::Reviewed {
            findings: &findings,
            native: &native,
        });
        let texts = pages.texts();
        assert!(texts.len() > 1, "{}", texts.len());
        for text in texts {
            assert!(text.len() <= LIMIT, "{}", text.len());
            // Every fence the part opens, it closes: the output is never shown as Markdown.
            let fences = text.lines().filter(|line| line.starts_with("```")).count();
            assert_eq!(fences % 2, 0, "{text}");
        }
        let text = texts.concat();
        for index in 0..200 {
            assert!(
                text.contains(&format!("` F{index}. y")),
                "F{index} is missing"
            );
        }
        assert!(text.contains(&format!("zzz\n{CUT}")));
    }
}
