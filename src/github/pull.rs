//! A pull request as `tj review` reads it, and its `review` status and comment.

/// The comment a review posts.
mod comment;
pub mod filing;
/// How long a review goes on asking GitHub.
pub mod patience;
/// The record that ends the comment, and the boxes before it.
mod record;

use std::{
    collections::HashMap,
    error::Error,
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::AtomicBool},
};

use chrono::{DateTime, Utc};
use easy_ext::ext;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, de::DeserializeOwned};
use thiserror::Error;

use self::{
    comment::{Comment, Note, Pages, Tail},
    patience::Patience,
};
use super::api::{PAGE, RequestError, Response, State, Stop, TIMEOUT, api, read, read_in};
use crate::{
    domain::{
        forge::{Oid, OidError, PullRef, ReferenceError, Repository, RepositoryError},
        item::ports::Requests,
        part::Parts,
        review::{
            Base, Candidate, Report, Reviewer, Status,
            ports::{Cause, Forge, ForgeError},
            record::{self as kept, Posted, Settlement},
            unposted::Written,
        },
    },
    escape::StrExt as _,
    excerpt::StrExt as _,
};

/// The most of one finding, reason or gap the comment or a filed item shows.
const ITEM_LIMIT: usize = 2_000;
/// Where TJ cut text that is too long.
const CUT: &str = "[TJ cut the rest: it is too long to show here.]";
/// What the comment and filed items show in place of the checkout's folder.
pub const CHECKOUT: &str = "<checkout>";
/// The status context a review sets, which rulesets require.
const CONTEXT: &str = "review";
/// GitHub's limit for a commit status's description, in characters.
const DESCRIPTION_LIMIT: usize = 140;
/// The permissions that let a user write to a repository, as GitHub names them.
const WRITERS: [&str; 2] = ["admin", "write"];

/// How the command line names a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Named {
    /// A number or `#N`: a pull request of the clone's repository.
    Number(NonZeroU32),
    /// `owner/repo#N`.
    In(Repository, NonZeroU32),
    /// Its address on GitHub.
    Address(PullRef),
}

/// The text names no pull request.
#[derive(Debug, Error)]
pub enum NamedError {
    /// It is in none of the forms that name one.
    #[error("{text:?} names no pull request: give a number, #N, OWNER/REPO#N or its address")]
    Form {
        /// The text.
        text: String,
    },
    /// It is an address, but not a pull request's.
    #[error("{text:?} names no pull request")]
    Address {
        /// The text.
        text: String,
        /// Why.
        #[source]
        source: ReferenceError,
    },
    /// What comes before its `#` is no repository.
    #[error("{text:?} names no pull request")]
    Repository {
        /// The text.
        text: String,
        /// Why.
        #[source]
        source: RepositoryError,
    },
}

impl Named {
    /// Accept a number, `#N`, `owner/repo#N` or a pull request's address.
    pub fn parse(text: &str) -> Result<Self, NamedError> {
        if text.starts_with("https://") {
            return PullRef::parse(text)
                .map(Self::Address)
                .map_err(|source| NamedError::Address {
                    text: text.to_owned(),
                    source,
                });
        }
        let (repository, digits) = text.rsplit_once('#').unwrap_or(("", text));
        let number = Some(digits)
            .filter(|digits| digits.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|digits| digits.parse().ok())
            .ok_or_else(|| NamedError::Form {
                text: text.to_owned(),
            })?;
        if repository.is_empty() {
            return Ok(Self::Number(number));
        }
        Repository::parse(repository)
            .map(|repository| Self::In(repository, number))
            .map_err(|source| NamedError::Repository {
                text: text.to_owned(),
                source,
            })
    }
}

/// The pull request could not be read, or isn't one this clone can review.
#[derive(Debug, Error)]
pub enum ReadError {
    /// GitHub could not say which repository the clone belongs to.
    #[error("could not find the GitHub repository of {clone}")]
    Clone {
        /// The clone.
        clone: String,
        /// Why.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// GitHub could not return the pull request.
    #[error("could not read pull request {pull}")]
    Request {
        /// The pull request asked.
        pull: PullRef,
        /// Why.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// GitHub could not return the tip of the pull request's base branch.
    #[error("could not read the tip of {branch}, the base branch of pull request {pull}")]
    Branch {
        /// The base branch.
        branch: String,
        /// The pull request.
        pull: PullRef,
        /// Why.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// The pull request is closed or merged, so its status would mark a head that no longer
    /// waits for a merge.
    #[error("pull request {pull} is {state}: tj review reviews only an open pull request")]
    NotOpen {
        /// The pull request.
        pull: PullRef,
        /// `closed` or `merged`.
        state: &'static str,
    },
    /// GitHub returned a name for the clone's repository that isn't `owner/name`.
    #[error("GitHub returned an unusable name for the clone's repository")]
    Repository(#[source] RepositoryError),
    /// GitHub returned an address for the pull request that isn't a pull request's.
    #[error("GitHub returned an unusable address for the pull request")]
    Address(#[source] ReferenceError),
    /// GitHub returned something other than a full object ID for one of its commits.
    #[error("GitHub returned an unusable commit for the pull request")]
    Commit(#[source] OidError),
    /// The pull request belongs to another repository than the clone.
    #[error("run tj review from a clone of {pull}; this is a clone of {clone}")]
    Elsewhere {
        /// The pull request's repository.
        pull: Repository,
        /// The clone's.
        clone: Repository,
    },
}

/// A pull request: where it is, and the commits its base branch and head are at.
#[derive(Debug, Clone)]
pub struct Pull {
    reference: PullRef,
    base: Base,
    /// Whether its base branch is its repository's default one.
    into_default: bool,
    head: Oid,
    hidden: Hidden,
    patience: Patience,
    /// The head GitHub reported after the review, once read: the comment and the terminal
    /// say the same.
    moved: OnceLock<Option<Oid>>,
}

/// Local folders, as text, and what GitHub shows in their place, in the order they're
/// replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Hidden(Vec<(String, &'static str)>);

impl Hidden {
    /// `text` with each hidden folder replaced. Text is hidden before it's cut to fit, since a
    /// cut can split a folder's name so it no longer matches.
    fn apply(&self, text: &str) -> String {
        self.0
            .iter()
            .fold(text.to_owned(), |text, (folder, shown)| {
                text.hide(folder, shown)
            })
    }

    /// `path`, which the pull request names, with each hidden folder replaced and then each
    /// character that could hide or reorder text escaped. In that order, since an escape
    /// inside a folder's name would keep it from matching.
    fn path(&self, path: &str) -> String {
        self.apply(path).visible()
    }
}

impl Pull {
    /// This pull request, posting `shown` in place of `folder` wherever the review's comment
    /// or status would name it, as the reviewer or an error can. The comment and the status
    /// are public, and a local path shows your user name and folders. Hide a folder before
    /// one that holds it. A root folder, such as `/`, is never hidden.
    #[must_use]
    pub fn hiding(mut self, folder: &Path, shown: &'static str) -> Self {
        let canonical = fs::canonicalize(folder).ok();
        for folder in [Some(folder), canonical.as_deref()]
            .into_iter()
            .flatten()
            .filter(|folder| folder.parent().is_some())
        {
            // Without a trailing separator, which `hide` would take for more of the path.
            let text = folder
                .display()
                .to_string()
                .trim_end_matches(['/', '\\'])
                .to_owned();
            // Windows paths can reach the text with either separator, and with each backslash
            // doubled inside JSON, as the first pass's output is.
            for text in [text.replace('\\', "\\\\"), text.replace('\\', "/"), text] {
                if !text.is_empty() && !self.hidden.0.iter().any(|(hidden, _)| *hidden == text) {
                    self.hidden.0.push((text, shown));
                }
            }
        }
        self
    }

    /// Where the review files its findings outside the change, each work item affecting one of
    /// the base branch's `parts`: `target`, recording each
    /// request in `requests`, without which it files nothing, so a retry never files it twice,
    /// holding the file `lock` while it searches and files and reading the time from `clock`,
    /// until `interrupted` is set.
    pub fn filing<R: Requests>(
        &self,
        parts: Parts,
        target: filing::Target,
        requests: Option<R>,
        lock: PathBuf,
        clock: fn() -> DateTime<Utc>,
        interrupted: Arc<AtomicBool>,
    ) -> filing::Filing<'_, R> {
        filing::Filing::new(self, parts, target, requests, lock, clock, interrupted)
    }

    /// Read the pull request `named` from GitHub, refusing one of another repository than
    /// the one the clone at `clone` belongs to, after any rename. While the connection fails,
    /// here and in what it is asked later, GitHub is asked again as `patience` allows.
    pub fn read(named: &Named, clone: &Path, patience: &Patience) -> Result<Self, ReadError> {
        let own: Hosted = patience
            .ask(RequestError::dropped, || {
                read_in(
                    clone,
                    &["repos/{owner}/{repo}"],
                    Stop::Apart(patience.stop()),
                    TIMEOUT,
                )
            })
            .map_err(|source| ReadError::Clone {
                clone: clone.display().to_string(),
                source: source.into(),
            })?;
        let own = Repository::parse(&own.full_name).map_err(ReadError::Repository)?;
        let asked = match named {
            Named::Number(number) => PullRef::new(own.clone(), *number),
            Named::In(repository, number) => PullRef::new(repository.clone(), *number),
            Named::Address(address) => address.clone(),
        };
        let pull = Self::open(&asked, patience)?;
        if !pull.repository().is(&own) {
            return Err(ReadError::Elsewhere {
                pull: pull.repository().clone(),
                clone: own,
            });
        }
        Ok(pull)
    }

    /// The open pull request `asked`, with its base branch's tip, as GitHub has them now.
    fn open(asked: &PullRef, patience: &Patience) -> Result<Self, ReadError> {
        fn ask<T: DeserializeOwned>(path: &str, patience: &Patience) -> Result<T, RequestError> {
            patience.ask(RequestError::dropped, || {
                read(&[path], Stop::Apart(patience.stop()))
            })
        }
        let repository = asked.repository();
        let request = |source: RequestError| ReadError::Request {
            pull: asked.clone(),
            source: source.into(),
        };
        let path = format!("repos/{repository}/pulls/{}", asked.number());
        let returned: Returned = ask(&path, patience).map_err(request)?;
        let base = returned.base.branch.clone();
        let mut pull = Self::try_from(returned)?;
        pull.patience = patience.clone();
        // A pull request's own `base.sha` can stay where its base branch was long after the
        // branch moves, even across pushes to the head (seen on #189). The review would then
        // cover base commits the head has merged since, so it takes the branch's tip.
        let path = format!(
            "repos/{repository}/git/ref/heads/{}",
            utf8_percent_encode(&base, BRANCH)
        );
        let branch: Branch = ask(&path, patience).map_err(|source| ReadError::Branch {
            branch: base,
            pull: asked.clone(),
            source: source.into(),
        })?;
        pull.base = Base::new(
            pull.base.name().to_owned(),
            Oid::parse(&branch.object.sha).map_err(ReadError::Commit)?,
        );
        Ok(pull)
    }

    /// The repository it belongs to.
    pub fn repository(&self) -> &Repository {
        self.reference.repository()
    }

    /// Its base branch.
    pub fn base(&self) -> &Base {
        &self.base
    }

    /// Whether it merges into its repository's default branch. Not so where GitHub didn't say.
    pub fn targets_default(&self) -> bool {
        self.into_default
    }

    /// The commit its base branch is at.
    pub fn base_head(&self) -> &Oid {
        self.base.tip()
    }

    /// The commit its head is at.
    pub fn head(&self) -> &Oid {
        &self.head
    }

    /// Its number in its repository.
    pub fn number(&self) -> NonZeroU32 {
        NonZeroU32::new(self.reference.number()).expect("a pull request's reference is never 0")
    }

    /// Where it is on GitHub, which names it in TJ's text as its full URL.
    pub fn reference(&self) -> &PullRef {
        &self.reference
    }

    /// The address to fetch its commits from.
    pub fn clone_url(&self) -> String {
        format!("https://github.com/{}.git", self.repository())
    }

    /// The head GitHub reports now, when it isn't `reviewed`: the pull request moved on during
    /// the review. `None` also when GitHub can't say, since the review is reported either way.
    /// GitHub is asked once; later calls give the same answer.
    pub fn moved_on(&self, reviewed: &Oid) -> Option<Oid> {
        self.moved
            .get_or_init(|| {
                let path = format!(
                    "repos/{}/pulls/{}",
                    self.repository(),
                    self.reference.number()
                );
                // Reporting finishes even after a stop.
                let returned: Returned =
                    read(&[&path], Stop::Apart(&AtomicBool::new(false))).ok()?;
                Oid::parse(&returned.head.sha)
                    .ok()
                    .filter(|head| head != reviewed)
            })
            .clone()
    }

    /// Set the head's `review` status.
    fn set(
        &self,
        head: &Oid,
        status: Status,
        description: &str,
        target: &str,
    ) -> Result<(), RequestError> {
        let fields = [
            format!("state={status}"),
            format!("context={CONTEXT}"),
            format!("description={}", self.hidden.apply(description).fit()),
            format!("target_url={target}"),
        ];
        let mut args = vec![format!(
            "repos/{}/statuses/{}",
            self.repository(),
            head.as_str()
        )];
        for field in fields {
            args.extend(["-f".to_owned(), field]);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        // Setting it again changes nothing, so a lost reply doesn't matter. Posting finishes
        // even after a stop, so the status never stays pending.
        self.patience.ask(RequestError::dropped, || {
            api(&args, None, Stop::Apart(&AtomicBool::new(false)))
                .map_err(RequestError::Exchange)?
                .success::<serde::de::IgnoredAny>()
                .map(drop)
        })
    }

    /// Post each of `texts`, a comment's parts, as a new comment, in order, returning the
    /// first. A comment is posted whole or not at all: when GitHub refuses a part, TJ deletes
    /// the parts it posted before it, so no reader meets findings a retry numbers again. When
    /// the reply to a part is lost, TJ looks for it as [`Self::look`] does and never posts it
    /// again: a part that is there counts as posted, one that isn't counts as refused, and when
    /// the list can't be read TJ deletes nothing and names the parts posted. The failure
    /// carries the whole comment for the terminal.
    fn post(&self, texts: &[String]) -> Result<kept::Comment, ForgeError> {
        let whole = || texts.join("\n");
        let mut posted: Vec<kept::Comment> = Vec::new();
        for text in texts {
            let source = match self.create(text) {
                Ok(comment) => {
                    posted.push(comment);
                    continue;
                }
                Err(source) => source,
            };
            let sent = source.sent();
            // One refused for who asks, not for its text, would be refused in a new review too.
            let refused = source
                .refused()
                .is_some_and(|status| status != http::StatusCode::FORBIDDEN);
            let mut error = ForgeError::new("post the review comment", source.into());
            if refused {
                error = error.refused();
            }
            if sent {
                match self.look(text) {
                    Ok(Some(comment)) => {
                        posted.push(comment);
                        continue;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        let urls: Vec<&str> = posted.iter().map(kept::Comment::url).collect();
                        return Err(error.unconfirmed(format!(
                            "GitHub may have posted the part it didn't confirm, and TJ couldn't \
                             check, so it deleted nothing. Parts posted before it: {}\n\n{}",
                            if urls.is_empty() {
                                "none".to_owned()
                            } else {
                                urls.join(", ")
                            },
                            whole()
                        )));
                    }
                }
            }
            let left: Vec<&str> = posted
                .iter()
                .filter(|part| self.delete(part).is_err())
                .map(kept::Comment::url)
                .collect();
            return Err(error.unposted(if left.is_empty() {
                whole()
            } else {
                format!(
                    "TJ couldn't delete these parts it posted before GitHub refused the next, \
                     so delete them yourself: {}\n\n{}",
                    left.join(", "),
                    whole()
                )
            }));
        }
        // The last part's ID, which holds the record, as a later run reads it, but the first
        // part's address: a status links there.
        let first = posted.first().expect("a comment's pages are never none");
        let last = posted.last().expect("a comment's pages are never none");
        Ok(kept::Comment::new(last.id(), first.url().to_owned()))
    }

    /// Post `body` as a new review comment, trying again only while no connection opens, since
    /// GitHub may have posted one whose reply was lost.
    fn create(&self, body: &str) -> Result<kept::Comment, RequestError> {
        let path = format!(
            "repos/{}/issues/{}/comments",
            self.repository(),
            self.reference.number()
        );
        let posted: Created = self.patience.ask(
            |error: &RequestError| error.dropped() && !error.sent(),
            || {
                api(
                    &[&path, "-F", "body=@-"],
                    Some(body),
                    Stop::Apart(&AtomicBool::new(false)),
                )
                .map_err(RequestError::Exchange)
                .and_then(Response::success)
            },
        )?;
        Ok(kept::Comment::new(posted.id, posted.html_url))
    }

    /// The newest comment on the pull request whose text is `body`, after a request to post it
    /// whose reply was lost. GitHub may still be posting it, so TJ lists the comments again
    /// after each pause until it is there.
    fn look(&self, body: &str) -> Result<Option<kept::Comment>, RequestError> {
        let looked = self.patience.ask(Option::is_none, || {
            let listed = self.comments().map_err(Some)?;
            listed
                .into_iter()
                .rev()
                .find(|listed| listed.says(body))
                .map(|listed| kept::Comment::new(listed.id, listed.html_url))
                .ok_or(None)
        });
        match looked {
            Ok(comment) => Ok(Some(comment)),
            Err(None) => Ok(None),
            Err(Some(error)) => Err(error),
        }
    }

    /// Delete each comment that is one of `parts`, which an earlier run posted before it
    /// failed, so posting them all never leaves one twice. The failure names each part TJ
    /// couldn't delete and carries the whole comment for the terminal.
    fn clear(&self, parts: &[String]) -> Result<(), ForgeError> {
        let whole = || parts.join("\n");
        let comments = self.comments().map_err(|source| {
            ForgeError::new(
                "list the comments an earlier try may have posted",
                source.into(),
            )
            .unposted(whole())
        })?;
        let mut left: Vec<String> = Vec::new();
        let mut refused = false;
        let mut failure = None;
        for listed in comments {
            if !parts.iter().any(|part| listed.says(part)) {
                continue;
            }
            let part = kept::Comment::new(listed.id, listed.html_url);
            if let Err(source) = self.delete(&part) {
                left.push(part.url().to_owned());
                refused |= source.refused().is_some();
                failure.get_or_insert(source);
            }
        }
        if let Some(source) = failure {
            let error = ForgeError::new("delete the parts an earlier try posted", source.into())
                .unposted(format!(
                    "TJ couldn't delete these parts an earlier run posted, so delete them \
                     yourself: {}\n\n{}",
                    left.join(", "),
                    whole()
                ));
            // A new review deletes nothing, so it can post where this one can't.
            return Err(if refused { error.refused() } else { error });
        }
        Ok(())
    }

    /// Delete a part of a comment TJ posted.
    fn delete(&self, comment: &kept::Comment) -> Result<(), RequestError> {
        let path = format!(
            "repos/{}/issues/comments/{}",
            self.repository(),
            comment.id()
        );
        // One already deleted by a request whose reply was lost is gone, as asked. Finishes even
        // after a stop, so no part is left behind.
        self.patience.ask(RequestError::dropped, || {
            let response = api(
                &["--method", "DELETE", &path],
                None,
                Stop::Apart(&AtomicBool::new(false)),
            )
            .map_err(RequestError::Exchange)?;
            if response.rejection().gone() {
                return Ok(());
            }
            response.done()
        })
    }

    /// `report`'s comment, as many parts as it needs, the last ending with its record when it
    /// finished.
    fn pages(&self, report: &Report<'_>) -> Result<Pages, ForgeError> {
        let tail = report
            .round()
            .filter(|_| report.status() != Status::Error)
            .map(|round| Tail::new(round.ledger(), round.follows_up(), &self.hidden))
            .transpose()
            .map_err(|source| {
                ForgeError::new("fit the review record in a comment", source.into())
                    .unposted(self.draft(report))
            })?;
        let mut pages = Comment::new(*report, &self.hidden, tail.as_ref()).pages();
        let reviewed = report.candidate().head();
        // Any review, one that ends in `error` too, says a push during it, as the terminal does.
        // After a stop the comment comes first, since TJ may be killed before GitHub answers.
        if !report.is_stopped()
            && let Some(now) = self.moved_on(reviewed)
        {
            pages = pages.lead(&format!(
                "**This pull request moved on to `{}` during the review.** This review and its \
                 status are for `{}` only: the new head needs a new review.\n\n",
                now.as_str(),
                reviewed.as_str()
            ));
        }
        Ok(pages)
    }

    /// Every comment on the pull request, oldest first.
    fn comments(&self) -> Result<Vec<Listed>, RequestError> {
        let path = format!(
            "repos/{}/issues/{}/comments",
            self.repository(),
            self.reference.number()
        );
        let mut comments = Vec::new();
        for page in 1.. {
            let page = format!("page={page}");
            let size = format!("per_page={PAGE}");
            let listed: Vec<Listed> = self.patience.ask(RequestError::dropped, || {
                read(
                    &["--method", "GET", &path, "-f", &size, "-f", &page],
                    Stop::Apart(&AtomicBool::new(false)),
                )
            })?;
            let last = listed.len() < PAGE;
            comments.extend(listed);
            if last {
                break;
            }
        }
        Ok(comments)
    }

    /// Whether `login` can write to the repository, asking GitHub once per run of `known`. A
    /// user GitHub doesn't know as a collaborator can't.
    fn writes(&self, login: &str, known: &mut HashMap<String, bool>) -> Result<bool, RequestError> {
        if let Some(writes) = known.get(login) {
            return Ok(*writes);
        }
        let path = format!(
            "repos/{}/collaborators/{}/permission",
            self.repository(),
            utf8_percent_encode(login, BRANCH)
        );
        let response = self.patience.ask(RequestError::dropped, || {
            api(&[&path], None, Stop::Apart(&AtomicBool::new(false)))
                .map_err(RequestError::Exchange)
        })?;
        let writes = if response.status == http::StatusCode::NOT_FOUND {
            false
        } else {
            let permission: Permission = response.success()?;
            WRITERS.contains(&permission.permission.as_str())
        };
        known.insert(login.to_owned(), writes);
        Ok(writes)
    }

    /// The newest record from someone with write access, after any newer ones that couldn't be
    /// read, which are skipped, and how many were skipped when none could be read. A record in
    /// a later version than this `tj` reads is refused.
    pub fn newest(&self) -> Result<(Option<Posted>, usize), ForgeError> {
        let reading =
            |source: RequestError| ForgeError::new("read the review record", source.into());
        let mut known = HashMap::new();
        let mut skipped = 0;
        let comments = self.comments().map_err(reading)?;
        for (index, listed) in comments.iter().enumerate().rev() {
            let Some(found) = listed
                .body
                .as_deref()
                .and_then(|body| record::read(body, self.number()))
            else {
                continue;
            };
            let Some(user) = &listed.user else {
                continue;
            };
            if !self.writes(&user.login, &mut known).map_err(reading)? {
                continue;
            }
            match found {
                Ok((record, decisions)) => {
                    // The record's own ID, but the first part's address: a status links there.
                    let comment = kept::Comment::new(
                        listed.id,
                        Listed::first_part(&comments, index).to_owned(),
                    );
                    return Ok((
                        Some(Posted::new(record, decisions, comment).after_skipping(skipped)),
                        0,
                    ));
                }
                Err(error @ record::Unreadable::Newer(_)) => {
                    return Err(ForgeError::new("read the review record", error.into()));
                }
                Err(_) => skipped += 1,
            }
        }
        Ok((None, skipped))
    }
}

impl Forge for Pull {
    fn base(&self) -> &Base {
        &self.base
    }

    fn now(&self) -> Result<(Oid, Base), ForgeError> {
        Self::open(&self.reference, &self.patience)
            .map(|pull| (pull.head, pull.base))
            .map_err(|source| ForgeError::new("read the pull request again", source.into()))
    }

    fn start(&self, candidate: &Candidate, reviewer: &Reviewer) -> Result<(), ForgeError> {
        let description = format!(
            "TJ is reviewing {} with {}",
            candidate.short_range(),
            reviewer.agent()
        );
        self.set(
            candidate.head(),
            Status::Pending,
            &description,
            &self.reference.to_string(),
        )
        .map_err(|source| ForgeError::new("set the review status", source.into()))
    }

    fn write(&self, report: &Report<'_>) -> Result<Written, ForgeError> {
        Ok(Written::new(
            report.status(),
            report.to_string(),
            self.pages(report)?.into_texts(),
        ))
    }

    fn finish(&self, head: &Oid, written: &Written) -> Result<kept::Comment, ForgeError> {
        let comment = self.post(written.parts())?;
        self.set(head, written.status(), written.verdict(), comment.url())
            .map_err(|source| ForgeError::new("set the review status", source.into()))?;
        Ok(comment)
    }

    fn finish_again(&self, head: &Oid, written: &Written) -> Result<kept::Comment, ForgeError> {
        self.clear(written.parts())?;
        self.finish(head, written)
    }

    fn amend(&self, comment: &kept::Comment, report: &Report<'_>) -> Result<(), ForgeError> {
        let failed = |source: Cause| ForgeError::new("update the review comment", source);
        let pages = self.pages(report)?;
        let comments = self.comments().map_err(|source| failed(source.into()))?;
        let last = comments
            .iter()
            .position(|listed| listed.id == comment.id())
            .ok_or_else(|| failed(AmendError::Gone.into()))?;
        let parts = Listed::parts(&comments, last);
        let texts = pages.texts();
        if texts.len() != parts.len() {
            return Err(failed(
                AmendError::Parts {
                    posted: parts.len(),
                    needed: texts.len(),
                }
                .into(),
            ));
        }
        let edit = |id: u64, text: &str| {
            let path = format!("repos/{}/issues/comments/{id}", self.repository());
            self.patience.ask(RequestError::dropped, || {
                api(
                    &["--method", "PATCH", &path, "-F", "body=@-"],
                    Some(text),
                    Stop::Apart(&AtomicBool::new(false)),
                )
                .map_err(RequestError::Exchange)
                .and_then(Response::success::<serde::de::IgnoredAny>)
                .map(drop)
            })
        };
        let changed: Vec<(&Listed, &str)> = parts
            .iter()
            .zip(texts)
            .map(|(&index, text)| (&comments[index], text.as_str()))
            .filter(|(listed, text)| {
                listed.body.as_deref().unwrap_or_default().trim_end() != text.trim_end()
            })
            .collect();
        let mut edited: Vec<&Listed> = Vec::new();
        for &(listed, text) in &changed {
            if let Err(source) = edit(listed.id, text) {
                // One part changing alone is whole whichever text it has. Several can move a
                // row between them, so a comment half edited could show it in neither or
                // twice: put back the parts already edited, and this one when GitHub may have
                // applied its edit, so it reads as first posted.
                if changed.len() == 1 {
                    return Err(failed(source.into()));
                }
                if source.sent() {
                    edited.push(listed);
                }
                let restored = edited
                    .iter()
                    .all(|part| edit(part.id, part.body.as_deref().unwrap_or_default()).is_ok());
                return Err(failed(if restored {
                    source.into()
                } else {
                    AmendError::Mixed(source).into()
                }));
            }
            edited.push(listed);
        }
        Ok(())
    }

    fn draft(&self, report: &Report<'_>) -> String {
        Comment::new(*report, &self.hidden, None).to_string()
    }

    fn abandon(&self, head: &Oid, reason: &str) -> Result<(), ForgeError> {
        let description = format!("Review did not finish: {reason}");
        self.set(
            head,
            Status::Error,
            &description,
            &self.reference.to_string(),
        )
        .map_err(|source| ForgeError::new("set the review status", source.into()))
    }

    fn record(&self) -> Result<Option<Posted>, ForgeError> {
        self.newest().map(|(posted, _)| posted)
    }

    fn settle(&self, settlement: &Settlement<'_>) -> Result<String, ForgeError> {
        let url = if settlement.posts() {
            let tail = Tail::new(settlement.ledger(), settlement.follows_up(), &self.hidden)
                .map_err(|source| {
                    ForgeError::new("fit the review record in a comment", source.into())
                })?;
            let pages = Note::new(*settlement, &self.hidden, &tail).pages();
            self.post(pages.texts())?.url().to_owned()
        } else {
            settlement.ledger().read().map_or_else(
                || self.reference.to_string(),
                |comment| comment.url().to_owned(),
            )
        };
        self.set(
            settlement.head(),
            settlement.status(),
            &settlement.description(|file| self.hidden.path(file)),
            &url,
        )
        .map_err(|source| ForgeError::new("set the review status", source.into()))?;
        Ok(url)
    }
}

/// Text as a status, the comment or a filed item shows it.
#[ext(StrExt)]
impl str {
    /// The text as one inert line: a code span, in which nothing links, mentions, embeds or
    /// renders as HTML, whatever the reviewer wrote.
    fn inline(&self) -> String {
        let mut line = self.one_line();
        if line.is_empty() {
            return line;
        }
        if let Some((end, _)) = line.char_indices().nth(ITEM_LIMIT) {
            line.truncate(end);
            line = format!("{line} {CUT}");
        }
        let longest = line
            .backtick_runs()
            .filter(|(_, is_ticks)| *is_ticks)
            .map(|(run, _)| run.len())
            .max()
            .unwrap_or(0);
        let fence = "`".repeat(longest + 1);
        // The spaces let the text start or end with a backtick; Markdown strips one each side.
        format!("{fence} {line} {fence}")
    }

    /// The text with `folder` replaced by `shown` unless an ASCII letter or digit follows it,
    /// which makes another name, so with `/home/al`, `/home/alice` stays. Anything else may end
    /// the path, as `_` or `下` can in prose, so it is replaced, which leaks nothing. A folder of
    /// one name, such as `/root`, must also start a path, with no name running into it, so
    /// `src/root/a` stays, and so does `/root.d`, another name. A longer one, such as
    /// `/home/alice`, is replaced whatever runs into it, as in `-isystem/home/alice`, and before
    /// any full stop, as in `/home/alice.bak`, since no path holds it by chance.
    fn hide(&self, folder: &str, shown: &str) -> String {
        let one_name = folder
            .trim_end_matches(['/', '\\'])
            .matches(['/', '\\'])
            .count()
            <= 1;
        let is_name =
            |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '@');
        let mut hidden = String::with_capacity(self.len());
        let mut kept = 0;
        for (start, _) in self.match_indices(folder) {
            let end = start + folder.len();
            let starts = !one_name
                || self[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !is_name(c));
            let mut after = self[end..].chars();
            // A full stop that ends a sentence ends a path of one name; one before more of a name
            // doesn't.
            let ends = match after.next() {
                Some('.') if one_name => after.next(),
                next => next,
            }
            .is_none_or(|c| !c.is_ascii_alphanumeric());
            if starts && ends {
                hidden.push_str(&self[kept..start]);
                hidden.push_str(shown);
                kept = end;
            }
        }
        hidden.push_str(&self[kept..]);
        hidden
    }

    /// The text in a table cell.
    fn cell(&self) -> String {
        self.inline().replace('|', "\\|")
    }

    /// The text split into runs of backticks and runs of anything else, each marked whether it
    /// is backticks.
    fn backtick_runs(&self) -> impl Iterator<Item = (&str, bool)> {
        let mut rest = self;
        std::iter::from_fn(move || {
            let first = rest.chars().next()?;
            let ticks = first == '`';
            let end = rest
                .find(|c: char| (c == '`') != ticks)
                .unwrap_or(rest.len());
            let (run, after) = rest.split_at(end);
            rest = after;
            Some((run, ticks))
        })
    }

    /// The text on one line, cut to fit a status's description.
    fn fit(&self) -> String {
        let line = self.one_line();
        if line.chars().count() <= DESCRIPTION_LIMIT {
            return line;
        }
        line.cut(DESCRIPTION_LIMIT - 1)
    }

    /// The text's first `limit` characters, then `…` where it has more.
    fn cut(&self, limit: usize) -> String {
        match self.char_indices().nth(limit) {
            Some((end, _)) => format!("{}…", &self[..end]),
            None => self.to_owned(),
        }
    }
}

/// A repository as GitHub returns it.
#[derive(Deserialize)]
struct Hosted {
    full_name: String,
}

/// What a branch name keeps percent-encoded in an API path. Git allows `#`, `%`, `?` and
/// braces in a branch name; unencoded, GitHub would read them as part of the address and `gh`
/// would expand `{branch}`, so another branch's tip could become the base.
const BRANCH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.');

/// A pull request as GitHub returns it.
#[derive(Deserialize)]
struct Returned {
    html_url: String,
    state: State,
    merged: bool,
    base: Side,
    head: Side,
}

/// One side of a pull request.
#[derive(Deserialize)]
struct Side {
    #[serde(rename = "ref")]
    branch: String,
    sha: String,
    /// `null` once its repository is deleted, as a fork can be.
    #[serde(default)]
    repo: Option<Home>,
}

/// The repository one side of a pull request is in.
#[derive(Deserialize)]
struct Home {
    default_branch: String,
}

/// A branch's reference as GitHub returns it.
#[derive(Deserialize)]
struct Branch {
    object: Target,
}

/// The commit a reference points to.
#[derive(Deserialize)]
struct Target {
    sha: String,
}

/// A comment as GitHub returns it once posted.
#[derive(Deserialize)]
struct Created {
    id: u64,
    html_url: String,
}

/// Why TJ couldn't bring a comment it posted up to date.
#[derive(Debug, Error)]
enum AmendError {
    /// The comment is no longer on the pull request.
    #[error("the review comment is gone")]
    Gone,
    /// The update needs another number of parts than TJ posted, so it can't edit them in place.
    #[error("the update needs {needed} comments, but TJ posted {posted}")]
    Parts { posted: usize, needed: usize },
    /// GitHub refused an edit, and TJ couldn't put back the parts it had already edited.
    #[error("the review comment mixes edited and unedited parts, so a finding may show in none")]
    Mixed(#[source] RequestError),
}

/// A comment as GitHub lists it.
#[derive(Deserialize)]
struct Listed {
    id: u64,
    html_url: String,
    body: Option<String>,
    user: Option<User>,
}

impl Listed {
    /// Whether its text is `body`, as TJ posted it.
    fn says(&self, body: &str) -> bool {
        self.body.as_deref().map(str::trim_end) == Some(body.trim_end())
    }

    /// The address of the first part of the comment whose last part is `comments[last]`, where
    /// its heading, range and first findings are.
    fn first_part(comments: &[Self], last: usize) -> &str {
        comments[Self::parts(comments, last)[0]].html_url.as_str()
    }

    /// The index of each part of the comment whose last part is `comments[last]`, first to
    /// last. Each part before the last ends by naming the next, from the same author; where
    /// that chain breaks, only the last part.
    fn parts(comments: &[Self], last: usize) -> Vec<usize> {
        fn author(listed: &Listed) -> Option<&str> {
            listed.user.as_ref().map(|user| user.login.as_str())
        }
        let Some((mut part, count)) = comments[last].part() else {
            return vec![last];
        };
        let mut parts = vec![last];
        let mut index = last;
        while part > 1 {
            let Some(earlier) = (0..index)
                .rev()
                .find(|&earlier| author(&comments[earlier]) == author(&comments[last]))
            else {
                return vec![last];
            };
            let continues = format!("**Continued in part {part} of {count}, the next comment.**");
            if !comments[earlier]
                .body
                .as_deref()
                .is_some_and(|body| body.trim_end().ends_with(&continues))
            {
                return vec![last];
            }
            parts.push(earlier);
            index = earlier;
            part -= 1;
        }
        parts.reverse();
        parts
    }

    /// Which part of a continued comment this is, and of how many, from its heading.
    fn part(&self) -> Option<(usize, usize)> {
        let heading = self.body.as_deref()?.lines().next()?;
        let rest = heading.strip_prefix("## TJ review of `")?;
        let (_, numbers) = rest.split_once("`, part ")?;
        let (part, count) = numbers.split_once(" of ")?;
        Some((part.parse().ok()?, count.trim().parse().ok()?))
    }
}

/// A comment's author.
#[derive(Deserialize)]
struct User {
    login: String,
}

/// A user's permission on a repository, as GitHub returns it.
#[derive(Deserialize)]
struct Permission {
    permission: String,
}

impl TryFrom<Returned> for Pull {
    type Error = ReadError;

    fn try_from(returned: Returned) -> Result<Self, ReadError> {
        let address = PullRef::parse(&returned.html_url).map_err(ReadError::Address)?;
        if let State::Closed = returned.state {
            return Err(ReadError::NotOpen {
                pull: address,
                state: if returned.merged { "merged" } else { "closed" },
            });
        }
        let commit = |sha: &str| Oid::parse(sha).map_err(ReadError::Commit);
        let base_repository = returned.base.repo.as_ref();
        let into_default =
            base_repository.is_some_and(|home| home.default_branch == returned.base.branch);
        Ok(Self {
            reference: address,
            into_default,
            base: Base::new(returned.base.branch, commit(&returned.base.sha)?),
            head: commit(&returned.head.sha)?,
            hidden: Hidden::default(),
            patience: Patience::default(),
            moved: OnceLock::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A comment by `author` with `body`, at `#n`.
    fn listed(n: u64, author: &str, body: &str) -> Listed {
        serde_json::from_value(serde_json::json!({
            "id": n,
            "html_url": format!("#{n}"),
            "body": body,
            "user": {"login": author},
        }))
        .expect("a listed comment parses")
    }

    #[test]
    fn the_first_part_is_found_by_following_each_part_back() {
        let first = "## TJ review of `h`\n\n**Continued in part 2 of 3, the next comment.**\n";
        let second =
            "## TJ review of `h`, part 2 of 3\n\n**Continued in part 3 of 3, the next comment.**\n";
        let last = "## TJ review of `h`, part 3 of 3\n\nrecord\n";
        let cases: [(&str, Vec<Listed>, &str); 5] = [
            (
                "one comment",
                vec![listed(1, "you", "## TJ review of `h`\n")],
                "#1",
            ),
            (
                "a whole chain",
                vec![
                    listed(1, "you", first),
                    listed(2, "you", second),
                    listed(3, "you", last),
                ],
                "#1",
            ),
            (
                "another author between parts",
                vec![
                    listed(1, "you", first),
                    listed(2, "someone", "thanks"),
                    listed(3, "you", second),
                    listed(4, "you", last),
                ],
                "#1",
            ),
            (
                "a broken chain",
                vec![
                    listed(1, "you", first),
                    listed(2, "you", "other"),
                    listed(3, "you", last),
                ],
                "#3",
            ),
            (
                "a part with no earlier part",
                vec![listed(1, "you", second)],
                "#1",
            ),
        ];
        for (case, comments, expected) in cases {
            assert_eq!(
                Listed::first_part(&comments, comments.len() - 1),
                expected,
                "{case}"
            );
        }
    }

    /// An open pull request at `address`, from base `a…` to head `b…`, as GitHub returns it.
    pub(super) fn open(address: &str) -> Returned {
        Returned {
            html_url: address.to_owned(),
            state: State::Open,
            merged: false,
            base: Side {
                branch: "main".to_owned(),
                sha: "a".repeat(40),
                repo: None,
            },
            head: Side {
                branch: "feature".to_owned(),
                sha: "b".repeat(40),
                repo: None,
            },
        }
    }

    #[test]
    fn reviewer_text_cannot_mention_link_or_embed() {
        assert_eq!(
            "@team see ![x](https://e/a.png) <img src=x> GH-1 #2\nnext".inline(),
            "` @team see ![x](https://e/a.png) <img src=x> GH-1 #2 next `"
        );
        assert_eq!("a `b` c``".inline(), "``` a `b` c`` ```");
        assert_eq!("".inline(), "");
        assert_eq!("a|b".cell(), "` a\\|b `");
        let long = "x".repeat(ITEM_LIMIT + 5).inline();
        assert!(long.ends_with(&format!("{CUT} `")));
        assert!(long.starts_with(&format!("` {}", "x".repeat(ITEM_LIMIT))));
    }

    #[test]
    fn a_pull_request_is_named_by_number_reference_or_address() {
        let twelve = NonZeroU32::new(12).unwrap();
        assert_eq!(Named::parse("12").unwrap(), Named::Number(twelve));
        assert_eq!(Named::parse("#12").unwrap(), Named::Number(twelve));
        assert_eq!(
            Named::parse("o/r#12").unwrap(),
            Named::In(Repository::parse("o/r").unwrap(), twelve)
        );
        assert!(matches!(
            Named::parse("https://github.com/o/r/pull/12").unwrap(),
            Named::Address(_)
        ));
        for text in [
            "",
            "#",
            "0",
            "-1",
            "+1",
            "o/r#",
            "o#1",
            "https://github.com/o/r/issues/1",
            "x",
        ] {
            assert!(Named::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_windows_folder_is_hidden_in_each_spelling_it_reaches_text_in() {
        let returned = open("https://github.com/O/R/pull/3");
        let pull = Pull::try_from(returned)
            .unwrap()
            .hiding(Path::new(r"C:\Users\alice\checkout"), "<checkout>");

        let text = pull.hidden.apply(
            r#"C:\Users\alice\checkout\a.rs, C:/Users/alice/checkout/b.rs and {"file":"C:\\Users\\alice\\checkout\\c.rs"}"#,
        );

        assert!(!text.contains("alice"), "{text}");
        assert_eq!(text.matches("<checkout>").count(), 3, "{text}");
    }

    #[test]
    fn a_folder_is_hidden_only_where_a_path_names_it_whole() {
        let hidden = Hidden(vec![("/root".to_owned(), "~")]);

        assert_eq!(
            hidden.apply("/root/a.rs, (/root) and /root. Not src/root/b.rs, /rootless or /root.d"),
            "~/a.rs, (~) and ~. Not src/root/b.rs, /rootless or /root.d"
        );
    }

    #[test]
    fn a_longer_folder_is_hidden_whatever_runs_into_it_where_its_name_ends() {
        let hidden = Hidden(vec![("/home/alice".to_owned(), "~")]);

        assert_eq!(
            hidden.apply(
                r"+/home/alice/x \n/home/alice -isystem/home/alice _/home/alice_ @/home/alice..."
            ),
            r"+~/x \n~ -isystem~ _~_ @~..."
        );
        assert_eq!(hidden.apply("目录/home/alice下"), "目录~下");
        assert_eq!(
            hidden.apply("/home/alice.Rename it, or /home/alice.bak/notes"),
            "~.Rename it, or ~.bak/notes"
        );
        let shorter = Hidden(vec![("/home/al".to_owned(), "~")]);
        assert_eq!(
            shorter.apply("/home/alice/x and /home/al/x"),
            "/home/alice/x and ~/x"
        );
    }

    #[test]
    fn a_folder_is_hidden_in_a_path_before_its_characters_are_escaped() {
        let hidden = Hidden(vec![("/home/al\u{202e}ice".to_owned(), "~")]);

        assert_eq!(
            hidden.path("/home/al\u{202e}ice/a\u{202e}b.rs"),
            r"~/a\u{202e}b.rs"
        );
    }

    #[test]
    fn a_root_folder_is_never_hidden() {
        let pull = Pull::try_from(open("https://github.com/O/R/pull/3"))
            .unwrap()
            .hiding(Path::new("/"), "~");

        assert_eq!(pull.hidden.apply("/a/b"), "/a/b");
    }

    #[test]
    fn a_folder_given_with_a_trailing_separator_is_hidden_too() {
        let pull = Pull::try_from(open("https://github.com/O/R/pull/3"))
            .unwrap()
            .hiding(Path::new("/home/alice/"), "~");

        assert_eq!(pull.hidden.apply("/home/alice/notes.txt"), "~/notes.txt");
    }

    #[test]
    fn a_closed_or_merged_pull_request_is_not_reviewed() {
        for (merged, state) in [(false, "closed"), (true, "merged")] {
            let error = Pull::try_from(Returned {
                state: State::Closed,
                merged,
                ..open("https://github.com/O/R/pull/3")
            })
            .unwrap_err();

            assert!(
                matches!(error, ReadError::NotOpen { state: said, .. } if said == state),
                "{error}"
            );
        }
    }

    #[test]
    fn a_returned_pull_request_needs_its_address_and_full_commits() {
        let returned = |url: &str, sha: &str| Returned {
            html_url: url.to_owned(),
            state: State::Open,
            merged: false,
            base: Side {
                branch: "main".to_owned(),
                sha: "a".repeat(40),
                repo: None,
            },
            head: Side {
                branch: "feature".to_owned(),
                sha: sha.to_owned(),
                repo: None,
            },
        };
        let pull =
            Pull::try_from(returned("https://github.com/O/R/pull/3", &"B".repeat(40))).unwrap();
        assert_eq!(
            pull.reference().to_string(),
            "https://github.com/O/R/pull/3"
        );
        assert_eq!(pull.head().as_str(), "b".repeat(40));
        assert_eq!(pull.clone_url(), "https://github.com/O/R.git");
        assert!(Pull::try_from(returned("https://github.com/O/R/pull/3", "abc")).is_err());
        assert!(
            Pull::try_from(returned("https://github.com/O/R/issues/3", &"b".repeat(40))).is_err()
        );
    }

    #[test]
    fn a_description_is_one_line_within_the_limit() {
        assert_eq!(" a \n b ".fit(), "a b");
        let long = "é".repeat(200);
        let cut = long.fit();
        assert_eq!(cut.chars().count(), DESCRIPTION_LIMIT);
        assert!(cut.ends_with('…'));
    }
}
