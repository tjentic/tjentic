//! The review record that ends TJ's comment, the decision boxes just before it, and how TJ
//! reads both back from a comment's body.

use std::num::NonZeroU32;

use easy_ext::ext;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::Hidden;
use crate::domain::{
    forge::Oid,
    lane::{self, Lane},
    part,
    review::{
        Blank, Filed, Kind, Location, Severity,
        record::{
            Action, Cap, CapError, Decisions, Effect, FindingId, FindingIdError, Rating,
            Recommendation, Record, RestoreError, Saved, Standing, Tracked, Wording,
        },
    },
};

/// The words that name TJ's blocks. Anything else in a comment spells each with a Unicode
/// hyphen, as it reads but never matches, so no text a reviewer or author wrote can open or
/// close one of them. A path such as `.git/tj-review.diff` keeps its spelling.
const MARKERS: [(&str, &str); 2] = [
    ("tj-review-record", "tj\u{2010}review-record"),
    ("tj-review-decisions", "tj\u{2010}review-decisions"),
];
/// Opens the record's block, which holds the record's JSON and ends the comment.
const RECORD: &str = "<!-- tj-review-record ";
/// Opens the decision boxes, which end just before the record.
const OPEN: &str = "<!-- tj-review-decisions -->";
/// Closes the decision boxes.
const CLOSE: &str = "<!-- /tj-review-decisions -->";
/// The version of the record's JSON this `tj` writes. Version 2 adds each finding's rating, and
/// version 3 the lane.
const VERSION: u32 = 3;
/// The earliest version this `tj` reads: version 1, whose findings have no rating.
const OLDEST: u32 = 1;
/// A box that allows another round at a handover.
const ANOTHER_ROUND: &str = "Allow another round";

/// Text TJ didn't write, as a comment holding a record shows it.
#[ext(StrExt)]
pub(super) impl str {
    /// The text with every marker of TJ's blocks respelled, so none opens or closes one.
    fn respell(&self) -> String {
        MARKERS
            .iter()
            .fold(self.to_owned(), |text, (marker, respelled)| {
                text.replace(marker, respelled)
            })
    }
}

/// The record of a comment's body could not be read, so it's skipped.
#[derive(Debug, Error)]
pub(super) enum Unreadable {
    /// It is in a later version than this `tj` reads, so it must not be skipped: a newer `tj`
    /// wrote it.
    #[error("the review record is version {0}, written by a newer tj: update tj")]
    Newer(u32),
    /// It is in an earlier version than any this `tj` reads.
    #[error("the review record is version {0}, which no tj reads any longer")]
    Older(u32),
    /// Its JSON isn't the record's.
    #[error("the review record is not in the expected form")]
    Json(#[source] serde_json::Error),
    /// It is another pull request's.
    #[error("the review record is for pull request {0}")]
    Pull(NonZeroU32),
    /// A commit isn't a full object ID.
    #[error("the review record names a commit that isn't a full object ID")]
    Oid,
    /// A finding's ID isn't one.
    #[error(transparent)]
    Id(FindingIdError),
    /// A finding's part isn't a part's name.
    #[error("the review record names a part that isn't a part's name")]
    Part(#[source] part::NameError),
    /// Its lane isn't one.
    #[error("the review record names a lane that isn't one")]
    Lane(#[source] lane::ParseError),
    /// Its cap hands over before any review.
    #[error(transparent)]
    Cap(CapError),
    /// A finding names no file, or says nothing.
    #[error(transparent)]
    Blank(Blank),
    /// A finding's standing doesn't match its rounds or its item.
    #[error("the review record gives {0} a standing that doesn't fit")]
    Standing(FindingId),
    /// The record breaks its own rules.
    #[error(transparent)]
    Record(RestoreError),
}

/// The record that ends `body`, with the boxes ticked just before it, for pull request `pull`.
/// `None` when the body doesn't end with a record.
pub(super) fn read(
    body: &str,
    pull: NonZeroU32,
) -> Option<Result<(Record, Decisions), Unreadable>> {
    let body = body.trim_end();
    let json = body.strip_suffix("-->")?;
    let start = json.rfind(RECORD)?;
    let before = &body[..start];
    let json = &json[start + RECORD.len()..];
    Some(parse(json, pull).map(|record| (record, ticked(before))))
}

/// The boxes ticked in the decisions block that ends `before`, the body before the record.
fn ticked(before: &str) -> Decisions {
    let Some(block) = before.trim_end().strip_suffix(CLOSE) else {
        return Decisions::default();
    };
    let Some(start) = block.rfind(OPEN) else {
        return Decisions::default();
    };
    let mut another_round = false;
    let (mut waive, mut file) = (Vec::new(), Vec::new());
    for line in block[start + OPEN.len()..].lines() {
        let Some(said) = ["- [x] ", "- [X] ", "* [x] ", "* [X] "]
            .iter()
            .find_map(|tick| line.trim().strip_prefix(tick))
        else {
            continue;
        };
        let said = said.trim();
        if said == ANOTHER_ROUND {
            another_round = true;
        } else if let Some(id) = said.strip_prefix("Waive ") {
            waive.extend(FindingId::parse(id.trim()).ok());
        } else if let Some(id) = said.strip_prefix("File ") {
            file.extend(FindingId::parse(id.trim()).ok());
        }
    }
    Decisions::new(another_round, waive, file)
}

/// The record in `json`, for pull request `pull`.
fn parse(json: &str, pull: NonZeroU32) -> Result<Record, Unreadable> {
    let versioned: Versioned = serde_json::from_str(json).map_err(Unreadable::Json)?;
    match versioned.version {
        OLDEST..=VERSION => {}
        newer if newer > VERSION => return Err(Unreadable::Newer(newer)),
        older => return Err(Unreadable::Older(older)),
    }
    let kept: Kept = serde_json::from_str(json).map_err(Unreadable::Json)?;
    if kept.pull != pull {
        return Err(Unreadable::Pull(kept.pull));
    }
    Record::try_from(kept)
}

/// The decision boxes for `record`'s open findings, and at a handover "Allow another round",
/// with "File" only when TJ `files` and the finding can't expose anything and its record holds
/// what its work item needs. None when there is
/// nothing to decide.
pub(super) fn boxes(record: &Record, files: bool) -> Vec<String> {
    let mut lines = Vec::new();
    if record.handover() {
        lines.push(format!("- [ ] {ANOTHER_ROUND}"));
    }
    for tracked in record.open() {
        lines.push(format!("- [ ] Waive {}", tracked.id()));
        if files && !tracked.effect().exposes() && tracked.is_fileable() {
            lines.push(format!("- [ ] File {}", tracked.id()));
        }
    }
    if lines.is_empty() {
        return lines;
    }
    let mut block = vec![OPEN.to_owned(), String::new()];
    block.extend(lines);
    block.extend([String::new(), CLOSE.to_owned()]);
    block
}

/// `record`'s block, written after `skipped` newer records that couldn't be read, with each
/// `hidden` folder shown as its placeholder. Every `-` in it is the JSON escape `\u002d`, so
/// nothing it holds can end the block.
pub(super) fn block(record: &Record, skipped: usize, hidden: &Hidden) -> String {
    let kept = Kept::new(record, skipped, hidden);
    let json = serde_json::to_string(&kept).expect("the record always serializes");
    format!("{RECORD}{} -->", json.replace('-', "\\u002d"))
}

/// Just a record's version, read before the rest.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// A record as TJ writes it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    version: u32,
    pull: NonZeroU32,
    round: u32,
    head: String,
    base: String,
    merge_base: String,
    /// The least capable lane that reviewed any of the change, which a record written before
    /// version 3 doesn't hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lane: Option<String>,
    origin: Option<u64>,
    failing: u32,
    cap: u32,
    limit: u32,
    handover: bool,
    skipped: usize,
    tracked: Vec<Entry>,
}

/// A tracked finding as the record keeps it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    file: String,
    line: Option<u32>,
    label: String,
    convention: Option<String>,
    summary: String,
    consequence: String,
    blocks: bool,
    exposes: bool,
    in_change: bool,
    standing: Stood,
    raised: u32,
    settled: Option<u32>,
    filed: Option<Item>,
    recommendation: Option<Advice>,
    /// What it is, which a record written before work items had fields doesn't hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rating: Option<Rated>,
}

/// A finding's kind, severity and part, as the record keeps them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rated {
    kind: Sort,
    severity: Grade,
    part: Option<String>,
}

/// A finding's kind, as the record names it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    Defect,
    Standards,
    Preference,
}

/// A finding's severity, as the record names it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Grade {
    Critical,
    High,
    Medium,
    Low,
}

impl From<&Rating> for Rated {
    fn from(rating: &Rating) -> Self {
        Self {
            kind: match rating.kind() {
                Kind::Defect => Sort::Defect,
                Kind::Standards => Sort::Standards,
                Kind::Preference => Sort::Preference,
            },
            severity: match rating.severity() {
                Severity::Critical => Grade::Critical,
                Severity::High => Grade::High,
                Severity::Medium => Grade::Medium,
                Severity::Low => Grade::Low,
            },
            part: rating.part().map(|part| part.as_str().to_owned()),
        }
    }
}

impl TryFrom<Rated> for Rating {
    type Error = Unreadable;

    fn try_from(rated: Rated) -> Result<Self, Unreadable> {
        let part = rated
            .part
            .as_deref()
            .map(part::Name::parse)
            .transpose()
            .map_err(Unreadable::Part)?;
        Ok(Rating::new(
            match rated.kind {
                Sort::Defect => Kind::Defect,
                Sort::Standards => Kind::Standards,
                Sort::Preference => Kind::Preference,
            },
            match rated.severity {
                Grade::Critical => Severity::Critical,
                Grade::High => Severity::High,
                Grade::Medium => Severity::Medium,
                Grade::Low => Severity::Low,
            },
            part,
        ))
    }
}

/// A finding's standing, as the record names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stood {
    Open,
    Fixed,
    Waived,
    Filed,
}

/// A filed finding's item.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    reference: String,
    url: Option<String>,
}

/// A recommendation, as the record keeps it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Advice {
    action: Act,
    reason: String,
}

/// A recommended action, as the record names it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Act {
    Fix,
    Waive,
    File,
}

impl Kept {
    fn new(record: &Record, skipped: usize, hidden: &Hidden) -> Self {
        Self {
            version: VERSION,
            pull: record.pull(),
            round: record.round(),
            head: record.head().as_str().to_owned(),
            base: record.base().to_owned(),
            merge_base: record.merge_base().as_str().to_owned(),
            lane: record.lane().map(|lane| lane.to_string()),
            origin: record.origin(),
            failing: record.failing(),
            cap: record.cap().get(),
            limit: record.limit(),
            handover: record.handover(),
            skipped,
            tracked: record
                .tracked()
                .iter()
                .map(|tracked| Entry::new(tracked, hidden))
                .collect(),
        }
    }
}

impl Entry {
    fn new(tracked: &Tracked, hidden: &Hidden) -> Self {
        let wording = tracked.wording();
        let effect = tracked.effect();
        let (standing, filed) = match tracked.standing() {
            Standing::Open => (Stood::Open, None),
            Standing::Fixed { .. } => (Stood::Fixed, None),
            Standing::Waived { .. } => (Stood::Waived, None),
            Standing::Filed { item, .. } => (
                Stood::Filed,
                Some(Item {
                    reference: item.reference().to_owned(),
                    url: item.url().map(ToOwned::to_owned),
                }),
            ),
        };
        Self {
            id: tracked.id().to_string(),
            file: hidden.apply(wording.location().file()),
            line: wording.location().line(),
            label: hidden.apply(wording.label()),
            convention: wording
                .convention()
                .map(|convention| hidden.apply(convention)),
            summary: hidden.apply(wording.summary()),
            consequence: hidden.apply(wording.consequence()),
            blocks: effect.blocks(),
            exposes: effect.exposes(),
            in_change: effect.in_change(),
            standing,
            raised: tracked.id().round(),
            settled: tracked.standing().settled(),
            filed,
            recommendation: tracked.recommendation().map(|recommendation| Advice {
                action: match recommendation.action() {
                    Action::Fix => Act::Fix,
                    Action::Waive => Act::Waive,
                    Action::File => Act::File,
                },
                reason: hidden.apply(recommendation.reason()),
            }),
            rating: tracked.rating().map(Rated::from),
        }
    }
}

impl TryFrom<Entry> for Tracked {
    type Error = Unreadable;

    fn try_from(entry: Entry) -> Result<Self, Unreadable> {
        let id = FindingId::parse(&entry.id).map_err(Unreadable::Id)?;
        let standing = match (entry.standing, entry.settled, entry.filed) {
            (Stood::Open, None, None) => Standing::Open,
            (Stood::Fixed, Some(round), None) => Standing::Fixed { round },
            (Stood::Waived, Some(round), None) => Standing::Waived { round },
            (Stood::Filed, Some(round), Some(item)) => Standing::Filed {
                round,
                item: Filed::new(item.reference, item.url),
            },
            _ => return Err(Unreadable::Standing(id)),
        };
        if entry.raised != id.round() {
            return Err(Unreadable::Standing(id));
        }
        let wording = Wording::new(
            Location::new(entry.file, entry.line).map_err(Unreadable::Blank)?,
            entry.label,
            entry.summary,
            entry.consequence,
        )
        .map_err(Unreadable::Blank)?
        .breaking(entry.convention);
        let recommendation = entry.recommendation.map(|advice| {
            let action = match advice.action {
                Act::Fix => Action::Fix,
                Act::Waive => Action::Waive,
                Act::File => Action::File,
            };
            Recommendation::new(action, advice.reason)
        });
        let rating = entry.rating.map(Rating::try_from).transpose()?;
        Ok(Tracked::restore(
            id,
            wording,
            Effect::new(entry.blocks, entry.exposes, entry.in_change),
            standing,
            recommendation,
        )
        .rated(rating))
    }
}

impl TryFrom<Kept> for Record {
    type Error = Unreadable;

    fn try_from(kept: Kept) -> Result<Self, Unreadable> {
        let oid = |text: &str| Oid::parse(text).map_err(|_| Unreadable::Oid);
        Record::restore(Saved {
            pull: kept.pull,
            round: kept.round,
            head: oid(&kept.head)?,
            base: kept.base,
            merge_base: oid(&kept.merge_base)?,
            lane: kept
                .lane
                .as_deref()
                .map(Lane::parse)
                .transpose()
                .map_err(Unreadable::Lane)?,
            origin: kept.origin,
            failing: kept.failing,
            cap: Cap::new(kept.cap).map_err(Unreadable::Cap)?,
            limit: kept.limit,
            handover: kept.handover,
            tracked: kept
                .tracked
                .into_iter()
                .map(Tracked::try_from)
                .collect::<Result<_, _>>()?,
        })
        .map_err(Unreadable::Record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::review::{
        Candidate, Finding, Findings, Kind, Scope, Severity,
        record::{Action, Recommendation},
    };

    const PULL: NonZeroU32 = NonZeroU32::new(7).unwrap();

    fn oid(c: char) -> Oid {
        Oid::parse(&c.to_string().repeat(40)).unwrap()
    }

    /// A record whose one finding says `summary`.
    fn record(summary: &str) -> Record {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let mut record = Record::new(PULL, Cap::default(), &candidate);
        let finding = Finding::new(
            Location::new("src/a-b.rs".to_owned(), Some(3)).unwrap(),
            Kind::Defect,
            Severity::High,
            None,
            summary.to_owned(),
            "It --> breaks.".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Change, false)
        .following(
            None,
            Recommendation::new(Action::Fix, "Undo -- it.".to_owned()),
        )
        .affecting(Some(part::Name::parse("review").unwrap()));
        let mut findings = Findings::new(vec![finding], Vec::new(), Vec::new());
        record
            .merge(&candidate, Lane::L4, &mut findings, &[])
            .unwrap();
        record
    }

    #[test]
    fn a_record_with_odd_text_round_trips_and_keeps_its_block_closed() {
        let record = record("A `-->` and `--` and <!-- tj-review-record {} -->.");
        let block = block(&record, 0, &Hidden::default());
        assert!(
            !block[RECORD.len()..block.len() - 3].contains('-'),
            "{block}"
        );
        let body = format!("Findings.\n\n{block}\n");
        let (read, decisions) = read(&body, PULL).unwrap().unwrap();
        // Every field, each finding's wording, effect, standing and rating included.
        assert_eq!(format!("{read:?}"), format!("{record:?}"));
        assert!(decisions.is_empty());
    }

    #[test]
    fn a_version_1_record_reads_with_its_findings_unrated_and_no_lane() {
        let block = block(&record("Old."), 0, &Hidden::default());
        let rating = r#","rating":{"kind":"defect","severity":"HIGH","part":"review"}"#;
        assert!(block.contains(rating), "{block}");
        let lane = r#","lane":"L4""#;
        assert!(block.contains(lane), "{block}");
        let old = block
            .replacen("\"version\":3", "\"version\":1", 1)
            .replacen(lane, "", 1)
            .replacen(rating, "", 1);

        let (read, _) = read(&old, PULL).unwrap().unwrap();

        assert!(
            read.tracked()
                .iter()
                .all(|tracked| tracked.rating().is_none())
        );
        assert_eq!(read.tracked().len(), 1);
        assert_eq!(read.lane(), None);
        // Nothing will rate it again, so it is never offered for filing.
        let offered = boxes(&read, true);
        assert!(offered.iter().any(|line| line.contains("Waive R1-1")));
        assert!(!offered.iter().any(|line| line.contains("File")));
    }

    #[test]
    fn only_the_boxes_just_before_the_record_count() {
        let record = record("Broken.");
        let mut boxes = boxes(&record, true);
        assert_eq!(boxes[2..4], ["- [ ] Waive R1-1", "- [ ] File R1-1"]);
        boxes[2] = "- [x] Waive R1-1".to_owned();
        boxes[3] = "- [X] File R1-1".to_owned();
        let block = block(&record, 0, &Hidden::default());
        let forged = format!(
            "{OPEN}\n- [x] {ANOTHER_ROUND}\n{CLOSE}\n\nText.\n\n{}\n\n{block}",
            boxes.join("\n")
        );
        let (_, decisions) = read(&forged, PULL).unwrap().unwrap();
        assert_eq!(
            decisions,
            Decisions::new(
                false,
                vec![FindingId::parse("R1-1").unwrap()],
                vec![FindingId::parse("R1-1").unwrap()]
            )
        );
        let apart = format!("{}\n\nText.\n\n{block}", boxes.join("\n"));
        assert!(read(&apart, PULL).unwrap().unwrap().1.is_empty());
    }

    #[test]
    fn a_record_that_does_not_end_the_body_or_is_another_s_is_not_read() {
        let block = block(&record("Broken."), 0, &Hidden::default());
        assert!(read(&format!("{block}\n\nMore."), PULL).is_none());
        assert!(matches!(
            read(&block, NonZeroU32::new(8).unwrap()),
            Some(Err(Unreadable::Pull(_)))
        ));
        let newer = block.replacen("\"version\":3", "\"version\":4", 1);
        assert!(matches!(
            read(&newer, PULL),
            Some(Err(Unreadable::Newer(4)))
        ));
        let older = block.replacen("\"version\":3", "\"version\":0", 1);
        assert!(matches!(
            read(&older, PULL),
            Some(Err(Unreadable::Older(0)))
        ));
        let unknown = block.replacen("\"version\":3", "\"version\":3,\"x\":1", 1);
        assert!(matches!(
            read(&unknown, PULL),
            Some(Err(Unreadable::Json(_)))
        ));
    }

    #[test]
    fn an_exposing_finding_gets_no_file_box_and_none_without_a_tracker() {
        let candidate = Candidate::new("main".to_owned(), oid('a'), oid('b'));
        let mut record = Record::new(PULL, Cap::default(), &candidate);
        let exposing = Finding::new(
            Location::new("a.rs".to_owned(), Some(1)).unwrap(),
            Kind::Defect,
            Severity::Low,
            None,
            "Prints a token.".to_owned(),
            "It leaks.".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Change, true)
        .following(
            None,
            Recommendation::new(Action::Fix, "Drop it.".to_owned()),
        );
        let mut findings = Findings::new(vec![exposing], Vec::new(), Vec::new());
        record
            .merge(&candidate, Lane::L4, &mut findings, &[])
            .unwrap();
        assert!(
            !boxes(&record, true)
                .iter()
                .any(|line| line.contains("File"))
        );
        let ordinary = super::tests::record("Broken.");
        assert!(
            !boxes(&ordinary, false)
                .iter()
                .any(|line| line.contains("File"))
        );
    }

    #[test]
    fn markers_in_other_text_are_respelled() {
        assert_eq!(
            "<!-- /tj-review-decisions --> .git/tj-review.diff".respell(),
            "<!-- /tj\u{2010}review-decisions --> .git/tj-review.diff"
        );
    }
}
