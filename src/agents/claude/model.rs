use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The variables that turn on a cloud that serves Claude's models under names of its own.
const CLOUDS: [&str; 3] = [
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// Those of [`Variables::OVERRIDES`] that say which model a family is, which such a cloud needs.
const FAMILIES: [&str; 5] = [
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
];

/// The variables `tj` was started with that say which model Claude runs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Variables(BTreeMap<&'static str, String>);

impl Variables {
    /// The variables by which a developer or a parent session can change the model, its effort or
    /// its thinking under `--model` and `--effort`, each model family's default among them, as
    /// Claude Code 2.1.335 reads them.
    pub(crate) const OVERRIDES: [&str; 10] = [
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_MODEL",
        "ANTHROPIC_SMALL_FAST_MODEL",
        "ANTHROPIC_DEFAULT_FABLE_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        "CLAUDE_CODE_SUBAGENT_MODEL",
        "CLAUDE_CODE_EFFORT_LEVEL",
        "MAX_THINKING_TOKENS",
    ];

    /// Those that `variable` gives.
    pub(super) fn read(variable: impl Fn(&str) -> Option<String>) -> Self {
        let names = CLOUDS.into_iter().chain(FAMILIES);
        Self(
            names
                .filter_map(|name| Some((name, variable(name)?)))
                .collect(),
        )
    }

    /// The `env` of a launch's `--settings`, which wins over the shell's variables and over each
    /// settings file's: every override empty, so the launch runs on its lane's model and effort.
    /// On a cloud with names of its own, each family keeps the model the user gave it, in their
    /// settings' `env`, which is `own`, or in the shell: never one that a repository gives it.
    pub(super) fn fix(&self, own: Option<&Value>) -> Value {
        let given = |name: &str| {
            let own = own.and_then(|own| own.get(name)).and_then(|own| match own {
                Value::String(text) => Some(text.clone()),
                // Claude takes these as their text.
                Value::Number(_) | Value::Bool(_) => Some(own.to_string()),
                Value::Null | Value::Array(_) | Value::Object(_) => None,
            });
            own.or_else(|| self.0.get(name).cloned())
        };
        let on = |name: &str| {
            given(name).is_some_and(|value| {
                let value = value.trim().to_lowercase();
                ["1", "true", "yes", "on"].contains(&value.as_str())
            })
        };
        let cloud = CLOUDS.into_iter().any(on);
        let env: Map<String, Value> = Self::OVERRIDES
            .into_iter()
            .map(|name| {
                let kept = given(name).filter(|_| cloud && FAMILIES.contains(&name));
                (name.to_owned(), kept.unwrap_or_default().into())
            })
            .collect();
        Value::Object(env)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_family_keeps_the_model_its_user_gave_it_only_on_a_cloud_that_names_its_own() {
        let shell = |pairs: &[(&'static str, &str)]| {
            Variables(
                pairs
                    .iter()
                    .map(|&(name, value)| (name, value.to_owned()))
                    .collect(),
            )
        };
        let opus = "ANTHROPIC_DEFAULT_OPUS_MODEL";
        let bedrock = "CLAUDE_CODE_USE_BEDROCK";
        for (variables, own, kept) in [
            (shell(&[(opus, "mine")]), json!({}), ""),
            (shell(&[(opus, "mine"), (bedrock, "1")]), json!({}), "mine"),
            (shell(&[(opus, "mine"), (bedrock, "0")]), json!({}), ""),
            (shell(&[(opus, "mine")]), json!({bedrock: 1}), "mine"),
            (shell(&[(opus, "mine")]), json!({bedrock: true}), "mine"),
            (
                shell(&[(opus, "mine"), (bedrock, "1")]),
                json!({bedrock: 0}),
                "",
            ),
            // Claude takes its settings' over the shell's.
            (
                shell(&[(opus, "mine")]),
                json!({bedrock: "true", opus: "theirs", "ANTHROPIC_MODEL": "other"}),
                "theirs",
            ),
        ] {
            let env = variables.fix(Some(&own));

            assert_eq!(env[opus], kept, "{variables:?} {own}");
            assert_eq!(env["ANTHROPIC_MODEL"], "");
            assert_eq!(env.as_object().unwrap().len(), Variables::OVERRIDES.len());
        }
    }
}
