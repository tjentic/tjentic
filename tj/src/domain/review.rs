//! A review of a pull request's exact head: the commits it covers, the standards it applies,
//! what the reviewer found, and the `review` status that follows.

/// What a review needs from GitHub, the reviewing client and the checkout.
pub mod ports;
/// A pull request's review record: its findings tracked by ID across reviews, the cap and the
/// handover.
pub mod record;
/// The review itself, from `pending` to its result.
pub mod service;

use std::{collections::BTreeMap, fmt, path::Path};

use self::{
    ports::FileError,
    record::{FindingId, Progress, Recommendation, Record, Since, Verdict},
};

use strum::Display;
use thiserror::Error;

use super::{
    client::{Client, Effort},
    forge::Oid,
    lane::Lane,
    plugin::{self, NameError, Revision},
    standards::Conventions,
};

/// A pull request's base branch: its name, and the commit at its tip.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Base {
    name: String,
    tip: Oid,
}

impl Base {
    /// The branch `name`, at `tip`.
    pub fn new(name: String, tip: Oid) -> Self {
        Self { name, tip }
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The commit at its tip.
    pub fn tip(&self) -> &Oid {
        &self.tip
    }
}

/// A pull request's whole change: its merge base with the base branch, and its head, and for a
/// later review, the change since the head an earlier one reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Candidate {
    base: String,
    merge_base: Oid,
    head: Oid,
    since: Option<Since>,
}

impl Candidate {
    /// The change from `merge_base`, where it left the branch named `base`, to `head`.
    pub(crate) fn new(base: String, merge_base: Oid, head: Oid) -> Self {
        Self {
            base,
            merge_base,
            head,
            since: None,
        }
    }

    /// This change, of which a later review reads only what changed `since` an earlier one.
    #[must_use]
    pub fn with_since(self, since: Since) -> Self {
        Self {
            since: Some(since),
            ..self
        }
    }

    /// What changed since the head an earlier review covered, when this review reads only that.
    pub fn since(&self) -> Option<&Since> {
        self.since.as_ref()
    }

    /// `<tree>..<head>`, the change since an earlier review, or the whole range.
    pub(crate) fn reviewed_range(&self) -> String {
        match &self.since {
            Some(since) => format!("{}..{}", since.tree().as_str(), self.head.as_str()),
            None => self.range(),
        }
    }

    /// The name of the base branch.
    pub fn base(&self) -> &str {
        &self.base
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

    /// The item's reference, as its tracker names it.
    pub(crate) fn reference(&self) -> &str {
        &self.reference
    }

    pub(crate) fn url(&self) -> Option<&str> {
        self.url.as_deref()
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

    /// The file, as the reviewer named it.
    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    pub(crate) fn line(&self) -> Option<u32> {
        self.line
    }

    /// This location with its file as a path from the repository's root, however the reviewer
    /// spelled it: `/` for each `\`, `@` for the brief's full-width `＠`, and neither `./` nor
    /// the folder the reviewer read in front, given each spelling of that folder in
    /// `checkout`. A file that would be left blank stays as the reviewer named it.
    pub(crate) fn relative(&self, checkout: &[String]) -> Self {
        let file = self.file.replace('\\', "/").replace('\u{ff20}', "@");
        let inside = checkout
            .iter()
            .map(|folder| folder.replace('\\', "/"))
            .filter(|folder| !folder.trim_end_matches('/').is_empty())
            .find_map(|folder| {
                file.strip_prefix(folder.trim_end_matches('/'))
                    .and_then(|path| path.strip_prefix('/'))
                    .map(str::to_owned)
            })
            .unwrap_or(file);
        let path = inside.trim_start_matches("./");
        if path.trim().is_empty() {
            return self.clone();
        }
        Self {
            file: path.to_owned(),
            line: self.line,
        }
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
    filed: Option<Filed>,
    /// The fixed finding it says came back.
    reopens: Option<FindingId>,
    recommendation: Option<Recommendation>,
    /// The ID the record tracks it by, once a review's answer is merged into it.
    tracked: Option<FindingId>,
}

impl Finding {
    /// A finding at `location`. `convention` names the rule a standards finding breaks, and
    /// `native` the built-in reviewer's finding it keeps, counting from 0. A finding must say
    /// what is wrong. A standards finding that names no convention breaks no rule the review
    /// applies, so it is a preference.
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
        let kind = if kind == Kind::Standards && convention.is_none() {
            Kind::Preference
        } else {
            kind
        };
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
            filed: None,
            reopens: None,
            recommendation: None,
            tracked: None,
        })
    }

    /// This finding, saying it is the fixed finding `earlier` come back, when it names one, and
    /// recommending `recommendation` should it reach a handover.
    #[must_use]
    pub(crate) fn following(
        self,
        earlier: Option<FindingId>,
        recommendation: Recommendation,
    ) -> Self {
        Self {
            reopens: earlier,
            recommendation: Some(recommendation),
            ..self
        }
    }

    /// The ID the record tracks it by, or none when it is shown and not tracked.
    pub(crate) fn tracked(&self) -> Option<FindingId> {
        self.tracked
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
    /// and the convention it breaks, `<plugin>:<name>`, or none. A reviewer words a finding
    /// afresh each run, and may rate its kind afresh, so neither can.
    pub(crate) fn subject(&self) -> (&str, &str) {
        (
            &self.location.file,
            self.convention.as_deref().unwrap_or_default(),
        )
    }

    /// Whether TJ files it: it doesn't block, and the change didn't bring it.
    fn to_file(&self) -> bool {
        self.scope == Scope::Outside && !self.blocks()
    }

    /// The item TJ filed for it.
    pub(crate) fn filed(&self) -> Option<&Filed> {
        self.filed.as_ref()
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
}

/// What a finding says on one line: whether it could expose something first, since that makes
/// it block whatever its severity and a cut must keep it, then its summary and consequence, and
/// the built-in finding it keeps.
impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.exposes {
            f.write_str("Could expose a secret, credential or private file: ")?;
        }
        write!(f, "{} {}", self.summary, self.consequence)?;
        match self.native {
            Some(native) => write!(f, " (built-in finding {native})"),
            None => Ok(()),
        }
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
    /// A later review's verdict on each finding open before it.
    verdicts: BTreeMap<FindingId, Verdict>,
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
            verdicts: BTreeMap::new(),
            dismissed,
            gaps,
            unread: Vec::new(),
            unfiled: None,
        }
    }

    /// These findings, with a later review's `verdicts` on the findings open before it.
    #[must_use]
    pub(crate) fn with_verdicts(self, verdicts: BTreeMap<FindingId, Verdict>) -> Self {
        Self { verdicts, ..self }
    }

    /// The verdict on the earlier finding `id`.
    pub(crate) fn verdict(&self, id: FindingId) -> Option<&Verdict> {
        self.verdicts.get(&id)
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

    /// These findings, with each unread entry that `real` knows as another spelling of a path
    /// given as that path.
    pub(crate) fn unread_as(mut self, real: impl Fn(&str) -> Option<String>) -> Self {
        for entry in &mut self.unread {
            if let Some(path) = real(entry) {
                *entry = path;
            }
        }
        self
    }

    /// These findings, without `paths` among the unread: TJ knows the diff holds all of them.
    pub(crate) fn read_in_full<'a>(mut self, paths: impl IntoIterator<Item = &'a str>) -> Self {
        let paths: Vec<&str> = paths.into_iter().collect();
        self.unread.retain(|path| !paths.contains(&path.as_str()));
        self
    }

    /// Every finding the review kept, in the order the reviewer gave them.
    pub(crate) fn kept(&self) -> &[Finding] {
        &self.kept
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

    /// Where the file now is.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// The base's file holding the same content.
    pub(crate) fn from(&self) -> &str {
        &self.from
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

    /// The changed file.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// Where its rendering is, relative to the checkout's root.
    pub(crate) fn file(&self) -> &str {
        &self.file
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
    pub fn held(&self) -> &[Held] {
        &self.held
    }

    /// Every path the change touches.
    pub(crate) fn paths(&self) -> &[String] {
        &self.paths
    }

    /// The binary files TJ wrote out as text for the reviewer.
    pub(crate) fn renderings(&self) -> &[Rendering] {
        &self.renderings
    }

    /// The binary files TJ couldn't write out for the reviewer, which count as unread.
    pub fn unrendered(&self) -> &[String] {
        &self.unrendered
    }

    /// Whether the change touches nothing, as when the base branch already holds the head.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Whether every path is a Markdown file: its name ends in `.md`, in any case, as a file
    /// named only `.md` does too.
    pub(crate) fn is_documentation(&self) -> bool {
        !self.paths.is_empty()
            && self.paths.iter().all(|path| {
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(".md"))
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

    /// What the second pass follows.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

/// What the review applies: the selected plugins at their pins, their conventions and the
/// procedure.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Standards {
    revisions: Vec<Revision>,
    conventions: Conventions,
    procedure: Option<Procedure>,
    /// The selected plugins from another marketplace, which TJ doesn't read yet.
    skipped: Vec<String>,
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
            skipped: Vec::new(),
        }
    }

    /// These standards, naming the selected plugins of another marketplace, by their full
    /// identities, as not applied.
    #[must_use]
    pub fn with_skipped(self, skipped: Vec<String>) -> Self {
        Self { skipped, ..self }
    }

    /// The selected plugins not applied, by their full identities.
    pub(crate) fn skipped(&self) -> &[String] {
        &self.skipped
    }

    /// The plugins applied, each at its pin.
    pub(crate) fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    /// The conventions applied.
    pub(crate) fn conventions(&self) -> &Conventions {
        &self.conventions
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

/// A finished review's part in the record: the record after it, what it did there, and
/// whether TJ can file a finding ticked to follow up, so its comment offers that box.
#[derive(Debug, Clone, Copy)]
pub struct Round<'a> {
    ledger: &'a record::Ledger,
    progress: &'a Progress,
    follows_up: bool,
}

impl<'a> Round<'a> {
    /// `ledger`'s record, after a review that did `progress`, where TJ can file ticked findings when
    /// `follows_up`.
    pub(crate) fn new(
        ledger: &'a record::Ledger,
        progress: &'a Progress,
        follows_up: bool,
    ) -> Self {
        Self {
            ledger,
            progress,
            follows_up,
        }
    }

    pub(crate) fn ledger(&self) -> &'a record::Ledger {
        self.ledger
    }

    pub(crate) fn record(&self) -> &'a Record {
        self.ledger.record()
    }

    pub(crate) fn progress(&self) -> &'a Progress {
        self.progress
    }

    pub(crate) fn follows_up(&self) -> bool {
        self.follows_up
    }
}

/// A finished review, as TJ reports it on the pull request.
#[derive(Debug, Clone, Copy)]
pub struct Report<'a> {
    candidate: &'a Candidate,
    reviewer: &'a Reviewer,
    standards: &'a Standards,
    outcome: Outcome<'a>,
    round: Option<Round<'a>>,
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
            round: None,
        }
    }

    /// This report, with the review's `round` in the record, which a review that finished has.
    #[must_use]
    pub(crate) fn with_round(self, round: Round<'a>) -> Self {
        Self {
            round: Some(round),
            ..self
        }
    }

    /// The review's part in the record, when it finished.
    pub(crate) fn round(&self) -> Option<Round<'a>> {
        self.round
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

    /// The status it sets: `error` when a pass failed or the reviewer didn't read the whole
    /// change, and otherwise the record's: `failure` while a tracked finding blocks, and
    /// `success` when none does.
    pub(crate) fn status(&self) -> Status {
        match (self.outcome, self.round) {
            (Outcome::Incomplete(_), _) => Status::Error,
            (Outcome::Reviewed { findings, .. }, _) if !findings.unread().is_empty() => {
                Status::Error
            }
            (Outcome::Reviewed { .. }, Some(round)) => round.record().status(),
            (Outcome::Reviewed { findings, .. }, None) => findings.status(),
        }
    }
}

/// The verdict on one line, as the status and the command show it.
impl fmt::Display for Report<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let range = self.candidate.short_range();
        match self.outcome {
            Outcome::Incomplete(reason) => {
                // Only what failed: the errors behind it can hold a client's or Git's output
                // and local paths, which the terminal shows instead.
                write!(f, "Review did not finish: {reason}")
            }
            Outcome::Reviewed { findings, .. } if !findings.unread().is_empty() => write!(
                f,
                "Review did not finish: the reviewer could not read all of {range}: {} unread",
                Counted(findings.unread().len(), "path")
            ),
            Outcome::Reviewed { findings, .. } => {
                if let Some(round) = self.round {
                    let record = round.record();
                    let blocking = record.blockers().count();
                    if record.handover() {
                        return write!(
                            f,
                            "Handed over after round {}: {} in {range} wait for a decision",
                            record.round(),
                            Counted(blocking, "blocking finding")
                        );
                    }
                    if blocking > 0 {
                        return write!(
                            f,
                            "{} in {range} after round {}",
                            Counted(blocking, "blocking finding"),
                            record.round()
                        );
                    }
                }
                // A finished review's record has no blocking finding open by now.
                let blocking = match self.round {
                    Some(_) => 0,
                    None => findings.blocking().count(),
                };
                if blocking == 0 {
                    write!(f, "No blocking findings in {range}")?;
                    let (mut fix, filed, unfiled) = findings.followed_up();
                    // With a record, what the author has to fix is what it holds open in the
                    // change, whichever round found it.
                    if let Some(round) = self.round {
                        fix = round
                            .record()
                            .open()
                            .filter(|tracked| !tracked.blocks() && tracked.effect().in_change())
                            .count();
                    }
                    return match (fix, filed, unfiled) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn candidate() -> Candidate {
        Candidate::new(
            "main".to_owned(),
            Oid::parse(BASE).unwrap(),
            Oid::parse(HEAD).unwrap(),
        )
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
    fn a_standards_finding_that_names_no_convention_is_a_preference() {
        let named = |convention: Option<&str>| {
            Finding::new(
                Location::new("a.rs".to_owned(), None).unwrap(),
                Kind::Standards,
                Severity::Low,
                convention.map(str::to_owned),
                "x".to_owned(),
                "y".to_owned(),
                None,
            )
            .unwrap()
            .kind()
        };
        assert_eq!(named(Some("rust:naming")), Kind::Standards);
        assert_eq!(named(None), Kind::Preference);
    }

    #[test]
    fn a_finding_reads_as_one_line_saying_first_what_it_could_expose() {
        let finding = Finding::new(
            Location::new("a.rs".to_owned(), None).unwrap(),
            Kind::Defect,
            Severity::Low,
            None,
            "x is wrong.".to_owned(),
            "It breaks.".to_owned(),
            Some(2),
        )
        .unwrap();
        assert_eq!(
            finding.to_string(),
            "x is wrong. It breaks. (built-in finding 2)"
        );
        assert!(
            finding
                .reaching(Scope::Change, true)
                .to_string()
                .starts_with("Could expose a secret, credential or private file: x is wrong.")
        );
    }

    #[test]
    fn a_candidate_names_its_whole_range() {
        assert_eq!(candidate().range(), format!("{BASE}..{HEAD}"));
        assert_eq!(candidate().short_range(), "aaaaaaa..bbbbbbb");
    }

    #[test]
    fn a_finding_s_subject_names_its_whole_convention_or_none() {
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
        assert_eq!(finding(Some("python:errors")).subject().1, "python:errors");
        assert_ne!(
            finding(Some("rust:errors")).subject(),
            finding(Some("python:errors")).subject()
        );
        assert_eq!(finding(None).subject(), ("app.py", ""));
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
        assert!(Change::new(vec!["docs/.md".to_owned(), "A.MD".to_owned()]).is_documentation());
        assert!(!Change::new(vec!["md".to_owned()]).is_documentation());
    }
}
