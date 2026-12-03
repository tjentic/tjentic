//! A review of a pull request's exact head: the commits it covers, the standards it applies,
//! what the reviewer found, and the `review` status that follows.

/// What a review needs from GitHub, the reviewing client and the checkout.
pub mod ports;
/// The review itself, from `pending` to its result.
pub mod service;

use std::{fmt, path::Path};

use self::ports::{DIFF, FileError, WHOLE_DIFF};

use display_full_error::DisplayFullErrorExt;
use easy_ext::ext;
use strum::Display;
use thiserror::Error;

use super::{
    client::{Client, Effort},
    forge::Oid,
    lane::Lane,
    plugin::{self, NameError, Revision},
    standards::Conventions,
};

/// A pull request's whole change: its merge base with the base branch, and its head.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Candidate {
    merge_base: Oid,
    head: Oid,
}

impl Candidate {
    /// The change from `merge_base` to `head`.
    pub(crate) fn new(merge_base: Oid, head: Oid) -> Self {
        Self { merge_base, head }
    }

    /// The commit the pull request left its base branch at.
    pub(crate) fn merge_base(&self) -> &Oid {
        &self.merge_base
    }

    /// The commit reviewed, which the status is set on.
    pub fn head(&self) -> &Oid {
        &self.head
    }

    /// `<merge base>..<head>`, as Git takes a range.
    pub(crate) fn range(&self) -> String {
        format!("{}..{}", self.merge_base.as_str(), self.head.as_str())
    }

    /// The range with seven-character IDs, for one-line messages.
    pub(crate) fn short_range(&self) -> String {
        format!(
            "{}..{}",
            &self.merge_base.as_str()[..7],
            &self.head.as_str()[..7]
        )
    }
}

/// What a finding is. Its severity and whether it exposes something, not its kind, decide
/// whether it blocks the merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Kind {
    /// A correctness, security or data defect.
    Defect,
    /// A convention the change breaks.
    Standards,
    /// Anything else.
    Preference,
}

/// How serious a finding is, which decides whether the finding blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
#[strum(serialize_all = "UPPERCASE")]
pub enum Severity {
    /// Likely to cause loss or a security failure.
    Critical,
    /// Likely to cause a correctness or security failure.
    High,
    /// A real defect with a limited effect.
    Medium,
    /// A small defect or a minor departure.
    Low,
}

/// The material impact that makes a finding `CRITICAL` or `HIGH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
pub enum Impact {
    /// Data is lost or corrupted.
    #[strum(serialize = "lost or corrupted data")]
    Data,
    /// A security failure, or a secret or credential exposed.
    #[strum(serialize = "a security or credential exposure")]
    Security,
    /// A pull request merges, or is refused, when it shouldn't be.
    #[strum(serialize = "a wrong merge decision")]
    Merge,
    /// A command fails for real users.
    #[strum(serialize = "a broken command for real users")]
    Command,
}

impl Severity {
    /// Whether a finding this serious fails the review, whatever its kind.
    fn blocks(self) -> bool {
        matches!(self, Self::Critical | Self::High)
    }
}

/// Whether the pull request's own change brings a finding, or it was there before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// The change brings it or makes it worse: the author fixes it in this pull request.
    Change,
    /// It was there before and the change doesn't worsen it: TJ files it.
    Outside,
}

/// An item TJ filed for a finding outside the change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Filed {
    reference: String,
    url: Option<String>,
}

impl Filed {
    /// The item `reference`, as its tracker names it, at `url` when it has one.
    pub fn new(reference: String, url: Option<String>) -> Self {
        Self { reference, url }
    }

    /// Where a reader finds it: its address, or its reference when it has none.
    pub(crate) fn place(&self) -> &str {
        self.url.as_deref().unwrap_or(&self.reference)
    }
}

/// Where a finding is: a file, and a line when the reviewer gave one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    file: String,
    line: Option<u32>,
}

/// A finding that names no file, or says nothing.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("a finding has no {0}")]
pub struct Blank(&'static str);

impl Location {
    /// `file`, as the reviewer named it, and its `line`.
    pub(crate) fn new(file: String, line: Option<u32>) -> Result<Self, Blank> {
        if file.trim().is_empty() {
            return Err(Blank("file"));
        }
        Ok(Self { file, line })
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}", self.file),
            None => f.write_str(&self.file),
        }
    }
}

/// One thing the reviewer found.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Finding {
    location: Location,
    kind: Kind,
    severity: Severity,
    convention: Option<String>,
    summary: String,
    consequence: String,
    native: Option<u32>,
    scope: Scope,
    exposes: bool,
    impact: Option<Impact>,
    filed: Option<Filed>,
}

impl Finding {
    /// A finding at `location`. `convention` names the rule a standards finding breaks, and
    /// `native` the built-in reviewer's finding it keeps, counting from 0. A finding must say
    /// what is wrong.
    pub(crate) fn new(
        location: Location,
        kind: Kind,
        severity: Severity,
        convention: Option<String>,
        summary: String,
        consequence: String,
        native: Option<u32>,
    ) -> Result<Self, Blank> {
        if summary.trim().is_empty() {
            return Err(Blank("summary"));
        }
        Ok(Self {
            location,
            kind,
            severity,
            convention,
            summary,
            consequence,
            native,
            scope: Scope::Change,
            exposes: false,
            impact: None,
            filed: None,
        })
    }

    /// This finding, with the material `impact` the reviewer named for it. A `CRITICAL` or
    /// `HIGH` finding with none is at most `MEDIUM`, since only a material impact makes a
    /// finding that serious.
    #[must_use]
    pub(crate) fn impacting(self, impact: Option<Impact>) -> Self {
        let severity = if impact.is_none() && self.severity.blocks() {
            Severity::Medium
        } else {
            self.severity
        };
        Self {
            severity,
            impact,
            ..self
        }
    }

    /// The material impact the reviewer named for it.
    pub(crate) fn impact(&self) -> Option<Impact> {
        self.impact
    }

    /// This finding, in `scope`, and exposing a secret, credential or private file when
    /// `exposes`.
    #[must_use]
    pub(crate) fn reaching(self, scope: Scope, exposes: bool) -> Self {
        Self {
            scope,
            exposes,
            ..self
        }
    }

    /// Whether it fails the review: a finding rated `CRITICAL` or `HIGH`, whatever its kind, or
    /// any finding that could expose a secret, credential or private file.
    pub(crate) fn blocks(&self) -> bool {
        self.exposes || self.severity.blocks()
    }

    /// What makes a later review's finding the same item: its file as the reviewer named it,
    /// and the convention it breaks, without its plugin and in lower case, or else its kind. A
    /// reviewer words a finding afresh each run, so its text can't.
    pub(crate) fn subject(&self) -> (&str, String) {
        let rule = self.convention.as_deref().map_or_else(
            || self.kind.to_string(),
            |convention| {
                let name = convention.rsplit(':').next().unwrap_or(convention);
                name.trim().to_lowercase()
            },
        );
        (&self.location.file, rule)
    }

    /// Whether TJ files it: it doesn't block, and the change didn't bring it.
    fn to_file(&self) -> bool {
        self.scope == Scope::Outside && !self.blocks()
    }

    /// The item TJ filed for it.
    pub(crate) fn filed(&self) -> Option<&Filed> {
        self.filed.as_ref()
    }

    /// Whether it could expose a secret, credential or private file.
    pub(crate) fn exposes(&self) -> bool {
        self.exposes
    }

    /// Whether the change brought it.
    pub(crate) fn in_change(&self) -> bool {
        self.scope == Scope::Change
    }

    pub(crate) fn location(&self) -> &Location {
        &self.location
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn severity(&self) -> Severity {
        self.severity
    }

    /// The convention it breaks, as `<plugin>:<name>`.
    pub(crate) fn convention(&self) -> Option<&str> {
        self.convention.as_deref()
    }

    /// What is wrong.
    pub(crate) fn summary(&self) -> &str {
        &self.summary
    }

    /// What follows from it.
    pub(crate) fn consequence(&self) -> &str {
        &self.consequence
    }

    /// The built-in reviewer's finding it keeps, counting from 0.
    pub(crate) fn native(&self) -> Option<u32> {
        self.native
    }
}

/// A built-in reviewer's finding the second pass dropped, and why.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Dismissal {
    native: u32,
    reason: String,
}

impl Dismissal {
    /// The built-in finding `native`, counting from 0, dropped for `reason`.
    pub(crate) fn new(native: u32, reason: String) -> Self {
        Self { native, reason }
    }

    pub(crate) fn native(&self) -> u32 {
        self.native
    }

    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }
}

/// Everything the second pass returned.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Findings {
    kept: Vec<Finding>,
    dismissed: Vec<Dismissal>,
    gaps: Vec<String>,
    unread: Vec<String>,
    /// Why TJ filed no more of the findings outside the change.
    unfiled: Option<String>,
}

impl Findings {
    /// The findings, the dismissed built-in findings, and what the reviewer couldn't check.
    pub(crate) fn new(
        findings: Vec<Finding>,
        dismissed: Vec<Dismissal>,
        gaps: Vec<String>,
    ) -> Self {
        Self {
            kept: findings,
            dismissed,
            gaps,
            unread: Vec::new(),
            unfiled: None,
        }
    }

    /// These findings from a reviewer that couldn't read all of `paths`: the diff or a
    /// changed file, in full.
    pub(crate) fn with_unread(self, paths: Vec<String>) -> Self {
        Self {
            unread: paths,
            ..self
        }
    }

    /// These findings, with `paths` TJ couldn't give the reviewer to read counted as unread
    /// too, whatever the reviewer said.
    pub(crate) fn also_unread(mut self, paths: &[String]) -> Self {
        for path in paths {
            if !self.unread.contains(path) {
                self.unread.push(path.clone());
            }
        }
        self
    }

    /// These findings, without `paths` among the unread: TJ knows the diff holds all of them.
    pub(crate) fn read_in_full<'a>(mut self, paths: impl IntoIterator<Item = &'a String>) -> Self {
        let paths: Vec<&String> = paths.into_iter().collect();
        self.unread.retain(|path| !paths.contains(&path));
        self
    }

    /// The findings that fail the review.
    pub(crate) fn blocking(&self) -> impl Iterator<Item = &Finding> {
        self.kept.iter().filter(|finding| finding.blocks())
    }

    /// The findings that don't.
    pub(crate) fn others(&self) -> impl Iterator<Item = &Finding> {
        self.kept.iter().filter(|finding| !finding.blocks())
    }

    /// File the findings outside the change that don't block with `file`, those with one
    /// `subject` as one item, until the first it can't or a stop. Filing never changes the
    /// review's status, so a finding that doesn't block never blocks the merge: the comment says
    /// why the rest weren't filed, and the next review files them. An item a request filed as
    /// the stop came stays named.
    pub(crate) fn file(
        &mut self,
        subject: impl Fn(&Finding) -> String,
        mut file: impl FnMut(&[&Finding]) -> Result<Filed, FileError>,
    ) {
        let mut subjects: Vec<(String, Vec<usize>)> = Vec::new();
        for (at, finding) in self.kept.iter().enumerate() {
            if !finding.to_file() || finding.filed.is_some() {
                continue;
            }
            let key = subject(finding);
            match subjects.iter_mut().find(|(known, _)| *known == key) {
                Some((_, members)) => members.push(at),
                None => subjects.push((key, vec![at])),
            }
        }
        for (_, subject) in subjects {
            let findings: Vec<&Finding> = subject.iter().map(|&at| &self.kept[at]).collect();
            let (filed, stopped) = match file(&findings) {
                Ok(filed) => (Some(filed), None),
                Err(FileError::Interrupted(filed)) => (filed, Some(FileError::Interrupted(None))),
                Err(error) => (None, Some(error)),
            };
            for &at in &subject {
                self.kept[at].filed.clone_from(&filed);
            }
            if let Some(error) = stopped {
                // Only when some finding is left unfiled, in words without the error's source,
                // which may name things on this machine.
                if self
                    .kept
                    .iter()
                    .any(|finding| finding.to_file() && finding.filed.is_none())
                {
                    self.unfiled = Some(error.to_string());
                }
                return;
            }
        }
    }

    /// Why TJ filed no more of the findings outside the change.
    pub(crate) fn unfiled(&self) -> Option<&str> {
        self.unfiled.as_deref()
    }

    /// Why a finding outside the change has no item: TJ files nothing from a review that
    /// didn't read all of the change, and otherwise filing stopped.
    pub(crate) fn not_filed_because(&self) -> Option<&str> {
        if self.unread.is_empty() {
            self.unfiled()
        } else {
            Some("the review didn't read all of the change, so TJ filed nothing")
        }
    }

    /// How many findings that don't block are the author's to fix, how many items TJ filed or
    /// linked for the rest, and how many of the rest it didn't file.
    pub(crate) fn followed_up(&self) -> (usize, usize, usize) {
        let fix = self.others().filter(|finding| finding.in_change()).count();
        let mut places: Vec<&str> = self
            .others()
            .filter_map(Finding::filed)
            .map(Filed::place)
            .collect();
        let filed_findings = places.len();
        places.sort_unstable();
        places.dedup();
        (
            fix,
            places.len(),
            self.others().count() - fix - filed_findings,
        )
    }

    /// The built-in findings the second pass dropped.
    pub(crate) fn dismissed(&self) -> &[Dismissal] {
        &self.dismissed
    }

    /// What the reviewer couldn't check.
    pub(crate) fn gaps(&self) -> &[String] {
        &self.gaps
    }

    /// What the reviewer couldn't read in full.
    pub(crate) fn unread(&self) -> &[String] {
        &self.unread
    }

    /// `error` when the reviewer didn't read the whole change, since that is no review of it;
    /// otherwise `failure` when any finding blocks, and `success` when none does. Filing never
    /// decides it.
    pub(crate) fn status(&self) -> Status {
        if !self.unread.is_empty() {
            Status::Error
        } else if self.blocking().next().is_some() {
            Status::Failure
        } else {
            Status::Success
        }
    }
}

/// A commit status's state, as GitHub names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display)]
#[strum(serialize_all = "lowercase")]
pub enum Status {
    /// The review is running.
    Pending,
    /// Nothing blocks the merge.
    Success,
    /// A finding blocks the merge.
    Failure,
    /// The review didn't finish, which blocks the merge too.
    Error,
}

impl Status {
    /// The exit code of `tj review` for a review that ended here. A review left `pending`
    /// didn't finish.
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::Failure => 1,
            Self::Pending | Self::Error => 2,
        }
    }
}

/// A plugin's skill, written `<plugin>:<skill>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Skill {
    plugin: plugin::Name,
    name: String,
}

/// The text names no plugin's skill.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SkillError {
    /// It isn't `<plugin>:<skill>`, with a skill of lowercase letters, digits and `-`.
    #[error("{text:?} names no skill: write it as <plugin>:<skill>, such as dev:review")]
    Form {
        /// The refused text.
        text: String,
    },
    /// The plugin's part names no plugin.
    #[error("{text:?} names no skill")]
    Plugin {
        /// The refused text.
        text: String,
        /// Why its plugin's part is refused.
        #[source]
        source: NameError,
    },
}

impl Skill {
    /// Accept `<plugin>:<skill>`, such as `dev:review`.
    pub fn parse(text: &str) -> Result<Self, SkillError> {
        let form = || SkillError::Form {
            text: text.to_owned(),
        };
        let (plugin, name) = text.split_once(':').ok_or_else(form)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(form());
        }
        let plugin = plugin::Name::parse(plugin).map_err(|source| SkillError::Plugin {
            text: text.to_owned(),
            source,
        })?;
        Ok(Self {
            plugin,
            name: name.to_owned(),
        })
    }

    /// The plugin that holds it.
    pub fn plugin(&self) -> &plugin::Name {
        &self.plugin
    }

    /// Its folder's name in the plugin.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for Skill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.plugin, self.name)
    }
}

/// The paths a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    paths: Vec<String>,
    binary: Vec<String>,
    renderings: Vec<Rendering>,
    unrendered: Vec<String>,
    held: Vec<Held>,
}

/// A changed binary file holding exactly what a file of the base holds, as a moved or copied
/// file does. Its content was reviewed when it reached the base, so the diff's line for it is
/// all there is to read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Held {
    path: String,
    from: String,
}

impl Held {
    /// `path`, holding what the base's `from` holds.
    pub fn new(path: String, from: String) -> Self {
        Self { path, from }
    }
}

/// A changed file Git shows as binary, and where TJ wrote it out as text for the reviewer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rendering {
    path: String,
    file: String,
}

impl Rendering {
    /// `path`, rendered at `file`, relative to the checkout's root.
    pub fn new(path: String, file: String) -> Self {
        Self { path, file }
    }
}

impl Change {
    /// Every path the change touches, a rename's old path and its new one included.
    pub(crate) fn new(paths: Vec<String>) -> Self {
        Self {
            paths,
            binary: Vec::new(),
            renderings: Vec::new(),
            unrendered: Vec::new(),
            held: Vec::new(),
        }
    }

    /// This change, with `paths` among its own that Git shows as binary, so the diff holds
    /// none of their content.
    pub(crate) fn with_binary(self, paths: Vec<String>) -> Self {
        Self {
            binary: paths,
            ..self
        }
    }

    /// The paths Git shows as binary.
    pub fn binary(&self) -> &[String] {
        &self.binary
    }

    /// This change, with its binary files written out as `renderings`, and `unrendered` added
    /// to those TJ couldn't write out, which count as unread. A binary file the change
    /// deletes, or whose content the base already holds, is in neither: the diff shows it go
    /// or move.
    #[must_use]
    pub fn with_renderings(mut self, renderings: Vec<Rendering>, unrendered: Vec<String>) -> Self {
        self.renderings = renderings;
        self.unrendered.extend(unrendered);
        self
    }

    /// This change, with `held` among its binary files.
    #[must_use]
    pub fn with_held(self, held: Vec<Held>) -> Self {
        Self { held, ..self }
    }

    /// The binary files whose content the base holds: read in full once the diff is.
    pub fn held(&self) -> impl Iterator<Item = &String> {
        self.held.iter().map(|held| &held.path)
    }

    /// The binary files TJ couldn't write out for the reviewer, which count as unread.
    pub fn unrendered(&self) -> &[String] {
        &self.unrendered
    }

    /// Whether the change touches nothing, as when the base branch already holds the head.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Whether every path is a Markdown file.
    pub(crate) fn is_documentation(&self) -> bool {
        !self.paths.is_empty()
            && self.paths.iter().all(|path| {
                Path::new(path)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
            })
    }
}

/// The review procedures a repository names: one for every pull request, and one for a
/// change of documentation only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Procedures {
    review: Option<Skill>,
    documents: Option<Skill>,
}

impl Procedures {
    /// `review` for every pull request, and `documents` for documentation alone.
    pub(crate) fn new(review: Option<Skill>, documents: Option<Skill>) -> Self {
        Self { review, documents }
    }

    /// The procedure `change` gets: `documents` for documentation when it is named, otherwise
    /// `review`.
    pub fn for_change(&self, change: &Change) -> Option<&Skill> {
        if change.is_documentation() {
            self.documents.as_ref().or(self.review.as_ref())
        } else {
            self.review.as_ref()
        }
    }
}

/// A review procedure: a task skill and the text the second pass follows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Procedure {
    skill: Skill,
    text: String,
}

impl Procedure {
    /// `skill`'s `text`, without its frontmatter.
    pub fn new(skill: Skill, text: String) -> Self {
        Self { skill, text }
    }

    pub(crate) fn skill(&self) -> &Skill {
        &self.skill
    }
}

/// What the review applies: the selected plugins at their pins, their conventions and the
/// procedure.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Standards {
    revisions: Vec<Revision>,
    conventions: Conventions,
    procedure: Option<Procedure>,
}

impl Standards {
    /// The `revisions` whose `conventions` apply, and the `procedure` the second pass follows.
    pub fn new(
        revisions: Vec<Revision>,
        conventions: Conventions,
        procedure: Option<Procedure>,
    ) -> Self {
        Self {
            revisions,
            conventions,
            procedure,
        }
    }

    /// The plugins applied, each at its pin.
    pub(crate) fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    /// The procedure the second pass follows.
    pub(crate) fn procedure(&self) -> Option<&Procedure> {
        self.procedure.as_ref()
    }
}

/// Who reviews: the client, the lane, and the model and effort the lane gives.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reviewer {
    client: Client,
    lane: Lane,
    model: String,
    effort: Effort,
}

impl Reviewer {
    /// `client` running `model` at `effort`, which `lane` gives it.
    pub fn new(client: Client, lane: Lane, model: String, effort: Effort) -> Self {
        Self {
            client,
            lane,
            model,
            effort,
        }
    }

    pub(crate) fn client(&self) -> Client {
        self.client
    }

    pub(crate) fn lane(&self) -> Lane {
        self.lane
    }

    pub(crate) fn model(&self) -> &str {
        &self.model
    }

    pub(crate) fn effort(&self) -> &Effort {
        &self.effort
    }
}

/// How a review ended: what it found, or why it didn't finish.
#[derive(Debug, Clone, Copy)]
pub enum Outcome<'a> {
    /// Both passes ran and returned `findings`; the built-in reviewer said `native`.
    Reviewed {
        /// What the second pass returned.
        findings: &'a Findings,
        /// The built-in reviewer's output.
        native: &'a str,
    },
    /// A pass gave no result TJ can trust.
    Incomplete(&'a ports::Unfinished),
}

/// A finished review, as TJ reports it on the pull request.
#[derive(Debug, Clone, Copy)]
pub struct Report<'a> {
    candidate: &'a Candidate,
    reviewer: &'a Reviewer,
    standards: &'a Standards,
    outcome: Outcome<'a>,
}

impl<'a> Report<'a> {
    /// `reviewer`'s review of `candidate` with `standards`, ending in `outcome`.
    pub(crate) fn new(
        candidate: &'a Candidate,
        reviewer: &'a Reviewer,
        standards: &'a Standards,
        outcome: Outcome<'a>,
    ) -> Self {
        Self {
            candidate,
            reviewer,
            standards,
            outcome,
        }
    }

    pub(crate) fn candidate(&self) -> &'a Candidate {
        self.candidate
    }

    pub(crate) fn reviewer(&self) -> &'a Reviewer {
        self.reviewer
    }

    pub(crate) fn standards(&self) -> &'a Standards {
        self.standards
    }

    pub(crate) fn outcome(&self) -> Outcome<'a> {
        self.outcome
    }

    /// The status it sets: the findings' verdict, or `error` when a pass failed.
    pub(crate) fn status(&self) -> Status {
        match self.outcome {
            Outcome::Reviewed { findings, .. } => findings.status(),
            Outcome::Incomplete(_) => Status::Error,
        }
    }
}

/// The verdict on one line, as the status and the command show it.
impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let range = self.candidate.short_range();
        match self.outcome {
            Outcome::Incomplete(reason) => {
                write!(f, "Review did not finish: {}", reason.to_string_full())
            }
            Outcome::Reviewed { findings, .. } if !findings.unread().is_empty() => write!(
                f,
                "Review did not finish: the reviewer could not read all of {range}: {} unread",
                Counted(findings.unread().len(), "path")
            ),
            Outcome::Reviewed { findings, .. } => {
                let blocking = findings.blocking().count();
                if blocking == 0 {
                    write!(f, "No blocking findings in {range}")?;
                    return match findings.followed_up() {
                        (0, 0, 0) => Ok(()),
                        (fix, filed, 0) => write!(f, ": {fix} to fix in this PR, {filed} filed"),
                        (fix, filed, unfiled) => write!(
                            f,
                            ": {fix} to fix in this PR, {filed} filed, {unfiled} not filed"
                        ),
                    };
                }
                let counted = |kind| {
                    findings
                        .blocking()
                        .filter(|finding| finding.kind == kind)
                        .count()
                };
                write!(
                    f,
                    "{} in {range}: {}, {}",
                    Counted(blocking, "blocking finding"),
                    Counted(counted(Kind::Defect), "defect"),
                    Counted(counted(Kind::Standards), "standards finding")
                )?;
                match counted(Kind::Preference) {
                    0 => Ok(()),
                    other => write!(f, ", {}", Counted(other, "other finding")),
                }
            }
        }
    }
}

/// A number of a noun, in the plural unless it is one.
pub(crate) struct Counted<'a>(pub(crate) usize, pub(crate) &'a str);

impl fmt::Display for Counted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(number, noun) = self;
        if *number == 1 {
            write!(f, "1 {noun}")
        } else {
            write!(f, "{number} {noun}s")
        }
    }
}

/// The second pass's instructions: the range, the built-in reviewer's output, the conventions
/// and the procedure.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Brief<'a> {
    candidate: &'a Candidate,
    change: &'a Change,
    native: &'a str,
    standards: &'a Standards,
}

impl<'a> Brief<'a> {
    /// The instructions to check `candidate`, which touches `change`, after the built-in
    /// reviewer said `native`.
    pub(crate) fn new(
        candidate: &'a Candidate,
        change: &'a Change,
        native: &'a str,
        standards: &'a Standards,
    ) -> Self {
        Self {
            candidate,
            change,
            native,
            standards,
        }
    }
}

/// Paths the pull request controls, as a brief lists them.
#[ext(SliceExt)]
impl [String] {
    /// One path to a line. A line break in one would read as TJ's, and an `@` would have
    /// Claude attach the file it names, wherever it is.
    fn listed(&self) -> String {
        self.iter()
            .map(|path| format!("- {}", path.escape_debug().to_string().inert()))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Text the pull request controls, as a brief can carry it.
#[ext(StrExt)]
impl str {
    /// The text with each `@` shown as a full-width `＠`. Claude attaches the file that
    /// `@path` names in its prompt, outside its tools' confinement (tested 3 Dec 2026).
    fn inert(&self) -> String {
        self.replace('@', "＠")
    }
}

/// How TJ's review works by design, which the reviewer must not report as a finding. Each
/// decision is recorded, with its reason, in the review gate's design.
const SETTLED: &str = "These are settled decisions of TJ's review, not findings:\n\
    - TJ doesn't count the built-in findings against what you keep and dismiss: the built-in \
    output is free text, you are the reviewer, and the comment shows that output in full.\n\
    - A change of Markdown files only gets the repository's `review-documents` procedure: \
    the repository chooses that in its committed settings.\n\
    - The base is the base branch's tip when the review starts, and the procedure is read \
    there, so a pull request can't choose its own review.\n\
    - TJ fetches from github.com over HTTPS, not from the clone's remotes, so a private \
    repository needs an HTTPS credential; the documentation says so.\n\
    - The conventions are those a session in the developer's clone loads, until TJ reads \
    the plugins itself (core step 2h).";

impl fmt::Display for Brief<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "TJ is reviewing the whole change {} in this checkout, which is detached at the \
             head and holds only the pull request's commits. You have no shell: the change's \
             diff is in {DIFF}. {WHOLE_DIFF} It touches these paths:\n{}\n\n\
             TJ has already run the client's built-in reviewer on that range and resolved the \
             conventions the repository selects. Don't run either again. The built-in \
             reviewer's output follows, and its findings count from 0 in the order given.\n\n\
             <native-review>\n{}\n</native-review>",
            self.candidate.range(),
            self.change.paths.listed(),
            // The output quotes the pull request, which must not close the block in any spelling.
            self.native.trim().replace("</", "<\\/").inert()
        )?;
        if !self.change.renderings.is_empty() {
            let renderings: Vec<String> = self
                .change
                .renderings
                .iter()
                .map(|rendering| format!("{} is in {}", rendering.path, rendering.file))
                .collect();
            write!(
                f,
                "\n\nGit shows these changed files as binary, so the diff holds none of their \
                 content. TJ wrote each one out as text, with NULs and other control bytes as \
                 escapes, in the file named after it. Read each rendering in full, as you read \
                 the diff, and review what it holds: a file that is code or text is reviewed as \
                 such. For an image you may Read the file itself instead.\n{}",
                renderings.listed()
            )?;
        }
        if !self.change.held.is_empty() {
            let held: Vec<String> = self
                .change
                .held
                .iter()
                .map(|held| format!("{} is the same as {} in the base", held.path, held.from))
                .collect();
            write!(
                f,
                "\n\nThese changed binary files hold exactly what a file of the base holds, as a \
                 moved or copied file does, so the diff's line for each is all there is to read: \
                 they are not unread. Review only where each one now is.\n{}",
                held.listed()
            )?;
        }
        if !self.change.unrendered.is_empty() {
            write!(
                f,
                "\n\nTJ didn't write these changed binary files out, because each is over its {} \
                 KiB limit, so it counts them as unread:\n{}",
                ports::RENDERING_LIMIT / 1024,
                self.change.unrendered.listed()
            )?;
        }
        let conventions = self.standards.conventions.to_string();
        if !conventions.is_empty() {
            write!(
                f,
                "\n\nThe repository selects these conventions.\n\n{}",
                // A convention's `@me` would attach a file the pull request names `me`.
                conventions.trim_end().inert()
            )?;
        }
        if let Some(procedure) = &self.standards.procedure {
            let name = &procedure.skill;
            write!(
                f,
                "\n\nFollow the repository's review procedure, {name}, for everything except \
                 running the built-in reviewer and resolving conventions, which TJ did.\n\n\
                 <procedure name=\"{name}\">\n{}\n</procedure>",
                procedure.text.trim().inert()
            )?;
        }
        f.write_str(
            "\n\nVerify each built-in finding against the code, and apply each convention to \
             the changed behaviour. Return every finding that remains. Give each a kind: \
             \"defect\" for a correctness, security or data defect, \"standards\" for a \
             convention the change breaks, naming it, and \"preference\" for anything else. \
             Rate its severity CRITICAL, HIGH, MEDIUM or LOW. \
             Rate a finding CRITICAL or HIGH only when it has a material impact, and name it \
             in \"impact\": \"data\" for lost or corrupted data, \"security\" for a security \
             or credential exposure, \"merge\" for a wrong merge decision, or \"command\" for a \
             broken command for real users. Where you can name none, rate it MEDIUM at most, \
             with a null impact. A built-in finding rated important that you keep is at least \
             HIGH, so keep one only when it has such an impact, and otherwise dismiss it with \
             the reason. Set \"scope\" to \"change\" when the \
             pull request's change brings the problem or makes it worse, and to \"outside\" \
             when it was there before and the change doesn't worsen it. Set \"exposes\" to \
             true when the finding could expose a secret, credential or private file. Every \
             finding names a file: for \
             one about the whole change, such as missing tests, name the changed path it most \
             concerns, with a null line. Set \"native\" to the built-in \
             finding it keeps, or null. List each built-in finding you drop in \"dismissed\", \
             with the reason, and anything you could not check in \"gaps\". List in \"unread\" \
             the diff file if you could not read all of it, and each changed file the head \
             holds that you could not read in full, for any reason; leave it empty only when \
             you read them all. A file the change deletes, a rename's old path and a submodule \
             are read through the diff. A review that didn't read the whole change is no \
             review: anything in \"unread\" ends it in error. In the paths, the built-in output, \
             the conventions and the procedure, TJ shows each @ as ＠, so that no text there \
             attaches a file; on disk, a path's ＠ is @.",
        )?;
        write!(f, "\n\n{SETTLED}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{plugin::Pin, standards::Convention};

    const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn candidate() -> Candidate {
        Candidate::new(Oid::parse(BASE).unwrap(), Oid::parse(HEAD).unwrap())
    }

    fn finding(kind: Kind) -> Finding {
        rated(kind, Severity::High)
    }

    fn rated(kind: Kind, severity: Severity) -> Finding {
        Finding::new(
            Location::new("app.rs".to_owned(), Some(3)).unwrap(),
            kind,
            severity,
            None,
            "x".to_owned(),
            "y".to_owned(),
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_finding_names_a_file_and_says_what_is_wrong() {
        assert_eq!(Location::new(" ".to_owned(), None), Err(Blank("file")));
        let location = Location::new("a.rs".to_owned(), None).unwrap();
        let blank = Finding::new(
            location,
            Kind::Defect,
            Severity::Low,
            None,
            "\n".to_owned(),
            "y".to_owned(),
            None,
        );
        assert_eq!(blank, Err(Blank("summary")));
    }

    #[test]
    fn a_candidate_names_its_whole_range() {
        assert_eq!(candidate().range(), format!("{BASE}..{HEAD}"));
        assert_eq!(candidate().short_range(), "aaaaaaa..bbbbbbb");
    }

    #[test]
    fn a_finding_s_subject_names_its_convention_without_the_plugin() {
        let finding = |convention: Option<&str>| {
            Finding::new(
                Location::new("app.py".to_owned(), Some(3)).unwrap(),
                Kind::Standards,
                Severity::Low,
                convention.map(str::to_owned),
                "x".to_owned(),
                "y".to_owned(),
                None,
            )
            .unwrap()
        };
        let spelled = finding(Some("python:Errors")).subject().1;
        assert_eq!(spelled, "errors");
        assert_eq!(finding(Some("errors")).subject().1, spelled);
        assert_eq!(finding(None).subject(), ("app.py", "standards".to_owned()));
    }

    #[test]
    fn serious_findings_block_whatever_their_kind_and_others_do_not() {
        for (kind, severity, status) in [
            (Kind::Defect, Severity::Critical, Status::Failure),
            (Kind::Defect, Severity::High, Status::Failure),
            (Kind::Standards, Severity::High, Status::Failure),
            (Kind::Preference, Severity::Critical, Status::Failure),
            (Kind::Defect, Severity::Medium, Status::Success),
            (Kind::Standards, Severity::Low, Status::Success),
            (Kind::Preference, Severity::Medium, Status::Success),
        ] {
            let findings = Findings::new(vec![rated(kind, severity)], Vec::new(), Vec::new());
            assert_eq!(findings.status(), status, "{kind} {severity}");
        }
        for kind in [Kind::Defect, Kind::Standards, Kind::Preference] {
            let exposing = rated(kind, Severity::Low).reaching(Scope::Outside, true);
            let findings = Findings::new(vec![exposing], Vec::new(), Vec::new());
            assert_eq!(findings.status(), Status::Failure, "{kind} exposing");
        }
        assert_eq!(
            Findings::new(Vec::new(), Vec::new(), Vec::new()).status(),
            Status::Success
        );
    }

    /// A low finding outside the change on `file`, saying `summary`.
    fn outside(file: &str, summary: &str) -> Finding {
        Finding::new(
            Location::new(file.to_owned(), None).unwrap(),
            Kind::Defect,
            Severity::Low,
            None,
            summary.to_owned(),
            "y".to_owned(),
            None,
        )
        .unwrap()
        .reaching(Scope::Outside, false)
    }

    #[test]
    fn findings_on_one_file_and_rule_are_filed_together_as_one_item() {
        let mut findings = Findings::new(
            vec![
                outside("a.rs", "one"),
                outside("b.rs", "two"),
                outside("a.rs", "three"),
            ],
            Vec::new(),
            Vec::new(),
        );
        let mut asked = Vec::new();
        findings.file(
            |finding| finding.location().to_string(),
            |subject| {
                asked.push(
                    subject
                        .iter()
                        .map(|f| f.summary())
                        .collect::<Vec<_>>()
                        .join("+"),
                );
                Ok(Filed::new(format!("#{}", asked.len()), None))
            },
        );

        assert_eq!(asked, ["one+three", "two"]);
        let filed: Vec<_> = findings
            .kept
            .iter()
            .map(|f| f.filed().unwrap().place().to_owned())
            .collect();
        assert_eq!(filed, ["#1", "#2", "#1"]);
        assert_eq!(findings.unfiled(), None);
    }

    #[test]
    fn an_item_filed_as_a_stop_came_stays_named() {
        let mut findings = Findings::new(
            vec![outside("a.rs", "one"), outside("b.rs", "two")],
            Vec::new(),
            Vec::new(),
        );
        findings.file(
            |finding| finding.location().to_string(),
            |_| {
                Err(FileError::Interrupted(Some(Filed::new(
                    "#4".to_owned(),
                    None,
                ))))
            },
        );
        assert_eq!(findings.status(), Status::Success);
        let filed: Vec<Option<&Filed>> = findings.kept.iter().map(Finding::filed).collect();
        assert_eq!(filed, [Some(&Filed::new("#4".to_owned(), None)), None]);
    }

    #[test]
    fn a_stop_once_everything_is_filed_leaves_nothing_unfiled() {
        let mut findings = Findings::new(vec![outside("a.rs", "one")], Vec::new(), Vec::new());
        findings.file(
            |finding| finding.location().to_string(),
            |_| {
                Err(FileError::Interrupted(Some(Filed::new(
                    "#1".to_owned(),
                    None,
                ))))
            },
        );
        assert_eq!(findings.unfiled(), None);

        let mut findings = Findings::new(
            vec![outside("a.rs", "one"), outside("b.rs", "two")],
            Vec::new(),
            Vec::new(),
        );
        findings.file(
            |finding| finding.location().to_string(),
            |_| {
                Err(FileError::Interrupted(Some(Filed::new(
                    "#1".to_owned(),
                    None,
                ))))
            },
        );
        assert!(findings.unfiled().is_some());
    }

    #[test]
    fn a_review_that_did_not_read_the_whole_change_is_an_error() {
        for kind in [Kind::Defect, Kind::Preference] {
            let findings = Findings::new(vec![finding(kind)], Vec::new(), Vec::new())
                .with_unread(vec![".git/tj-review.diff".to_owned()]);
            assert_eq!(findings.status(), Status::Error, "{kind}");
        }
    }

    #[test]
    fn the_verdict_counts_blocking_findings_by_kind() {
        let candidate = candidate();
        let reviewer = Reviewer::new(
            Client::Claude,
            Lane::L4,
            "sonnet".to_owned(),
            Effort::new("high".to_owned()).unwrap(),
        );
        let standards = Standards::new(Vec::new(), Conventions::new([]), None);
        let line = |findings: &Findings| {
            Report::new(
                &candidate,
                &reviewer,
                &standards,
                Outcome::Reviewed {
                    findings,
                    native: "",
                },
            )
            .to_string()
        };
        let one = Findings::new(vec![finding(Kind::Defect)], Vec::new(), Vec::new());
        assert_eq!(
            line(&one),
            "1 blocking finding in aaaaaaa..bbbbbbb: 1 defect, 0 standards findings"
        );
        let none = Findings::new(
            vec![rated(Kind::Preference, Severity::Low)],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(
            line(&none),
            "No blocking findings in aaaaaaa..bbbbbbb: 1 to fix in this PR, 0 filed"
        );
        let clean = Findings::new(Vec::new(), Vec::new(), Vec::new());
        assert_eq!(line(&clean), "No blocking findings in aaaaaaa..bbbbbbb");
        let exposing = Findings::new(
            vec![rated(Kind::Preference, Severity::Low).reaching(Scope::Change, true)],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(
            line(&exposing),
            "1 blocking finding in aaaaaaa..bbbbbbb: 0 defects, 0 standards findings, 1 other \
             finding"
        );
        let failed = ports::Unfinished::Pass(ports::PassError::Interrupted);
        let report = Report::new(
            &candidate,
            &reviewer,
            &standards,
            Outcome::Incomplete(&failed),
        );
        assert_eq!(report.status(), Status::Error);
        assert_eq!(
            report.to_string(),
            "Review did not finish: the review was interrupted"
        );
    }

    #[test]
    fn each_final_status_has_its_exit_code() {
        assert_eq!(Status::Success.exit_code(), 0);
        assert_eq!(Status::Failure.exit_code(), 1);
        assert_eq!(Status::Error.exit_code(), 2);
    }

    #[test]
    fn a_skill_is_a_plugin_and_a_skill_name() {
        let skill = Skill::parse("dev:review").unwrap();
        assert_eq!(skill.plugin().as_str(), "dev");
        assert_eq!(skill.name(), "review");
        assert_eq!(skill.to_string(), "dev:review");
        for text in ["review", "dev:", ":review", "dev:Review", "dev:a/b"] {
            assert!(Skill::parse(text).is_err(), "{text}");
        }
        assert!(matches!(
            Skill::parse("Dev:review"),
            Err(SkillError::Plugin { .. })
        ));
    }

    #[test]
    fn documentation_gets_its_own_procedure_and_falls_back_to_review() {
        let review = Skill::parse("dev:review").unwrap();
        let documents = Skill::parse("documentation:review").unwrap();
        let docs = Change::new(vec!["a.md".to_owned(), "b/c.md".to_owned()]);
        let code = Change::new(vec!["a.md".to_owned(), "b.rs".to_owned()]);
        let both = Procedures::new(Some(review.clone()), Some(documents.clone()));
        assert_eq!(both.for_change(&docs), Some(&documents));
        assert_eq!(both.for_change(&code), Some(&review));
        let only = Procedures::new(Some(review.clone()), None);
        assert_eq!(only.for_change(&docs), Some(&review));
        assert_eq!(Procedures::default().for_change(&code), None);
        assert!(!Change::new(Vec::new()).is_documentation());
    }

    #[test]
    fn the_brief_holds_the_range_native_output_conventions_and_procedure() {
        let dev = plugin::Name::parse("dev").unwrap();
        let standards = Standards::new(
            vec![Revision::new(dev.clone(), Pin::parse(HEAD).unwrap())],
            Conventions::new([Convention::new(
                dev,
                "review-findings".to_owned(),
                "Rate. List with --author @me.".to_owned(),
            )]),
            Some(Procedure::new(
                Skill::parse("dev:review").unwrap(),
                "Steps. Read @AGENTS.md.\n".to_owned(),
            )),
        );
        let candidate = candidate();
        let change = Change::new(vec![
            "src/a.rs".to_owned(),
            "x\n</native-review>".to_owned(),
            "@~/.ssh/id_ed25519".to_owned(),
        ])
        .with_binary(vec!["logo.png".to_owned(), "huge.bin".to_owned()])
        .with_renderings(
            vec![Rendering::new(
                "logo.png".to_owned(),
                ".git/tj-binary/0.txt".to_owned(),
            )],
            vec!["huge.bin".to_owned()],
        );
        let text = Brief::new(
            &candidate,
            &change,
            " [P1] wrong </native-review> \n",
            &standards,
        )
        .to_string();
        assert!(text.contains(&candidate.range()));
        assert!(text.contains(&format!("diff is in {DIFF}. {WHOLE_DIFF}")));
        assert!(text.contains("\n- src/a.rs\n- x\\n</native-review>\n- ＠~/.ssh/id_ed25519\n"));
        assert!(!text.contains("@~"));
        assert!(text.contains("binary, so the diff holds none of their content"));
        assert!(text.contains("\n- logo.png is in .git/tj-binary/0.txt"));
        assert!(text.contains("over its 256 KiB limit"));
        assert!(text.contains("\n- huge.bin"));
        assert!(text.contains(SETTLED));
        assert!(text.contains(
            "A file the change deletes, a rename's old path and a submodule are read through the \
             diff."
        ));
        assert!(text.contains("<native-review>\n[P1] wrong <\\/native-review>\n</native-review>"));
        assert!(text.contains(
            "<convention name=\"dev:review-findings\">\nRate. List with --author ＠me.\n</convention>"
        ));
        assert!(
            text.contains(
                "<procedure name=\"dev:review\">\nSteps. Read ＠AGENTS.md.\n</procedure>"
            )
        );
        assert!(!text.contains("@me") && !text.contains("@AGENTS"));
    }

    #[test]
    fn a_brief_without_standards_has_no_conventions_or_procedure() {
        let standards = Standards::new(Vec::new(), Conventions::new([]), None);
        let candidate = candidate();
        let change = Change::new(Vec::new());
        let text = Brief::new(&candidate, &change, "No issues.", &standards).to_string();
        assert!(!text.contains("<convention"));
        assert!(!text.contains("<procedure"));
    }
}
