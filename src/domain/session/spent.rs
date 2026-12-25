use crate::domain::lane::Setting;

/// How many tokens a model read and wrote.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    /// Those it read for the first time.
    pub new: u64,
    /// Those it read again from its cache, for a tenth of the price or less.
    pub cached: u64,
    /// Those it wrote.
    pub written: u64,
}

/// What a conversation's own turns spent, on each model and effort in the order it first ran on
/// them. A copy starts at nothing: what its original spent isn't its own.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Spent(Vec<(Option<Setting>, Tokens)>);

impl Spent {
    /// Add `tokens`, spent on `setting`, or on a model or effort its client doesn't say or TJ
    /// doesn't know.
    pub fn add(&mut self, setting: Option<Setting>, tokens: Tokens) {
        if tokens == Tokens::default() {
            return;
        }
        let at = self.0.iter().position(|(on, _)| *on == setting);
        let at = at.unwrap_or_else(|| {
            self.0.push((setting, Tokens::default()));
            self.0.len() - 1
        });
        let sum = &mut self.0[at].1;
        sum.new += tokens.new;
        sum.cached += tokens.cached;
        sum.written += tokens.written;
    }

    /// What it spent on each.
    pub fn each(&self) -> &[(Option<Setting>, Tokens)] {
        &self.0
    }
}
