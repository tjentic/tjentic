//! Codex's plugins: the settings that turn them on in a repository.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::project::selection::{ParseError, SettingsFile};

/// Where a repository says which plugins Codex turns on.
pub(crate) const SETTINGS: SettingsFile = SettingsFile {
    folder: ".codex",
    name: "config.toml",
    enabled: Settings::enabled,
};

/// The parts of `.codex/config.toml` read here.
#[derive(Deserialize)]
struct Settings {
    #[serde(default)]
    plugins: Plugins,
}

/// Codex's `[plugins]` table.
#[derive(Default, Deserialize)]
struct Plugins {
    /// `[plugins._default]`, which is no plugin.
    #[serde(rename = "_default")]
    fallback: Option<Entry>,
    #[serde(flatten)]
    listed: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    enabled: Option<bool>,
}

impl Settings {
    fn enabled(text: &str) -> Result<BTreeSet<String>, ParseError> {
        let plugins = toml::from_str::<Self>(text)
            .map_err(|source| ParseError::Toml(Box::new(source)))?
            .plugins;
        // Codex turns a listed plugin on unless it, or else `_default`, says otherwise.
        let fallback = plugins
            .fallback
            .and_then(|plugin| plugin.enabled)
            .unwrap_or(true);
        Ok(plugins
            .listed
            .into_iter()
            .filter(|(_, plugin)| plugin.enabled.unwrap_or(fallback))
            .map(|(identity, _)| identity)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identities(enabled: &[&str]) -> BTreeSet<String> {
        enabled
            .iter()
            .map(|&identity| identity.to_owned())
            .collect()
    }

    #[test]
    fn codex_turns_a_listed_plugin_on_unless_it_says_otherwise() {
        let enabled = Settings::enabled(
            "model = \"sol\"\n[plugins.\"example@tommystandards\"]\n\
             [plugins.\"alpha@tommystandards\"]\nenabled = true\n\
             [plugins.\"omega@tommystandards\"]\nenabled = false\n",
        )
        .unwrap();

        assert_eq!(
            enabled,
            identities(&["alpha@tommystandards", "example@tommystandards"])
        );
    }

    #[test]
    fn codex_default_settles_only_the_plugins_that_do_not_say() {
        let enabled = Settings::enabled(
            "[plugins._default]\nenabled = false\n[plugins.\"example@tommystandards\"]\n\
             [plugins.\"alpha@tommystandards\"]\nenabled = true\n",
        )
        .unwrap();

        assert_eq!(enabled, identities(&["alpha@tommystandards"]));
    }

    #[test]
    fn codex_settings_without_plugins_enable_none() {
        for text in ["", "model = \"sol\"\n", "[plugins]\n"] {
            assert_eq!(Settings::enabled(text).unwrap(), identities(&[]));
        }
    }
}
