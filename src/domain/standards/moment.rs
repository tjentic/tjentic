//! What an agent does that no one file, command or tool shows, by the name a skill gives it.

use strum::{Display, EnumString, VariantNames};

use super::step::{Command, Step};

/// Something an agent does in several ways. A skill names it, and TJ knows the ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, VariantNames)]
#[strum(serialize_all = "kebab-case")]
pub enum Moment {
    /// It is about to change something for the first time.
    Plan,
    /// It starts reviewing something itself.
    Review,
    /// It is about to get a review's findings.
    Findings,
    /// It reads or reruns a check that failed.
    FailedCheck,
    /// It is about to finish something, so a report comes next.
    Report,
}

impl Moment {
    /// Whether `step` shows it. Every write shows [`Self::Plan`]: an agent is given a skill once,
    /// so only the first write brings one.
    pub fn shown_by(self, step: &Step) -> bool {
        let runs = |commands: &[&str]| {
            let mut given = step.commands().iter();
            given.any(|given| commands.iter().any(|command| given.starts_with(command)))
        };
        let reads = |parts: &[&str]| step.commands().iter().any(|command| command.reads(parts));
        let shown = match self {
            Self::Plan => !step.written().is_empty(),
            Self::Review => runs(&["gh pr diff", "codex review"]),
            Self::Findings => {
                let views = ["gh pr view --comments", "gh pr view -c"];
                let issues = ["gh issue view --comments", "gh issue view -c"];
                runs(&["tj review"])
                    || runs(&views)
                    || runs(&issues)
                    || step.commands().iter().any(Command::views_findings)
                    || reads(&["pulls", "comments"])
                    || reads(&["pulls", "reviews"])
                    || reads(&["issues", "comments"])
            }
            Self::FailedCheck => {
                runs(&["gh pr checks", "gh run view", "gh run rerun"])
                    || reads(&["actions", "runs"])
                    || reads(&["actions", "jobs"])
            }
            Self::Report => runs(&[
                "git push",
                "gh pr create",
                "gh pr ready",
                "gh pr merge",
                "gh issue close",
            ]),
        };
        shown || step.shown().contains(&self)
    }

    /// Whether an agent that lost a skill naming only this is sure to be given it by a later
    /// step, before it next needs it.
    pub fn returns(self) -> bool {
        matches!(self, Self::Plan | Self::Report)
    }
}

impl Command {
    /// Whether it asks GitHub's API for an address that has `parts` among its own, in order.
    fn reads(&self, parts: &[&str]) -> bool {
        self.starts_with("gh api")
            && self.words().any(|word| {
                let address = word.split(['?', '#']).next().unwrap_or(word);
                let mut named = address.split('/');
                parts.iter().all(|part| named.any(|name| name == *part))
            })
    }

    /// Whether it is `gh pr view` or `gh issue view` with comments or reviews among its `--json`
    /// fields.
    fn views_findings(&self) -> bool {
        (self.starts_with("gh pr view --json") || self.starts_with("gh issue view --json"))
            && self.words().any(|word| {
                let fields = word.strip_prefix("--json=").unwrap_or(word);
                let mut fields = fields.split(',');
                fields.any(|field| matches!(field, "comments" | "reviews" | "latestReviews"))
            })
    }
}

#[cfg(test)]
mod tests;
