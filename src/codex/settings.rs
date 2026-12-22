//! The settings TJ gives Codex on its command line, each as `-c key=value` with the value in
//! TOML. Codex splits a key on every dot, so a name that holds one, such as a folder or a
//! plugin's marketplace, goes inside an inline table, which Codex merges with the user's own.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::PathBuf,
};

use toml::{Table, Value};

use super::wire::{HooksAnswer, PluginSetting};
use crate::{
    domain::plugin::{Displaced, replica::Replica},
    folders::{Folders, NotUnicodeError, PathExt as _},
};

/// Whether Codex loads a folder's own settings, hooks and the plugins its repository selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// It does.
    Trusted,
    /// It doesn't, and doesn't ask.
    Untrusted,
}

impl Trust {
    /// Codex's name for it, as `trust_level` takes it.
    fn level(self) -> &'static str {
        match self {
            Self::Trusted => "trusted",
            Self::Untrusted => "untrusted",
        }
    }
}

/// What makes a Codex process load TJ's plugins in a folder: every process that starts or
/// resumes a thread gets it, so none loads plugins TJ didn't choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loading {
    /// The folder whose trust TJ decided, and how. `None` leaves it to Codex's own record.
    pub trust: Option<(PathBuf, Trust)>,
    /// Each plugin, as `<plugin>@<marketplace>`, and whether it is on.
    pub plugins: BTreeMap<String, bool>,
    /// The hooks TJ trusts, by their key in `hooks.state`, with the hash Codex trusts them by.
    pub hooks: BTreeMap<String, String>,
}

impl Loading {
    /// TJ's `copies` on, as Codex knows them, and every plugin `configured` turns on that is
    /// `displaced`, or that is Codex's own copy of one of them, off. Other plugins stay as
    /// Codex's settings have them.
    pub fn new(
        trust: Option<(PathBuf, Trust)>,
        copies: &[Replica],
        displaced: &Displaced,
        configured: &BTreeMap<String, PluginSetting>,
    ) -> Self {
        // Off even where `displaced` leaves the identity on, as it does for one a branch takes
        // from where it moved the marketplace, so only TJ's copy loads.
        let held: BTreeSet<String> = displaced.pinned().map_or_else(BTreeSet::new, |pinned| {
            copies
                .iter()
                .map(|copy| format!("{}@{pinned}", copy.revision().plugin()))
                .collect()
        });
        let mut plugins: BTreeMap<String, bool> = configured
            .iter()
            .filter(|(identity, setting)| {
                setting.enabled != Some(false)
                    && (displaced.covers(identity) || held.contains(*identity))
            })
            .map(|(identity, _)| (identity.clone(), false))
            .collect();
        for copy in copies {
            if let Some(marketplace) = copy.marketplace() {
                plugins.insert(format!("{}@{marketplace}", copy.revision().plugin()), true);
            }
        }
        Self {
            trust,
            plugins,
            hooks: BTreeMap::new(),
        }
    }

    /// Trust each of `hooks` that one of TJ's copies brings, by the hash Codex reports for it:
    /// the part of its `currentHash` before the `/`. Codex then runs them without asking, and
    /// hooks from anywhere else stay Codex's choice.
    pub fn trust_hooks(&mut self, hooks: &HooksAnswer) {
        for hook in hooks.data.iter().flat_map(|entry| &entry.hooks) {
            let ours = hook
                .plugin_id
                .as_ref()
                .is_some_and(|plugin| self.plugins.get(plugin) == Some(&true));
            if let (true, Some((hash, _))) = (ours, hook.current_hash.split_once('/')) {
                self.hooks.insert(hook.key.clone(), hash.to_owned());
            }
        }
    }

    /// The `-c` settings, in order.
    pub fn settings(&self) -> Result<Vec<(String, Value)>, NotUnicodeError> {
        let mut settings = vec![
            // On whatever the user's settings say, for TJ's launch only (Tommy, 4 Dec 2026).
            ("features.plugins".to_owned(), Value::Boolean(true)),
            ("features.hooks".to_owned(), Value::Boolean(true)),
        ];
        if let Some((folder, trust)) = &self.trust {
            let mut level = Table::new();
            level.insert("trust_level".to_owned(), trust.level().into());
            let mut projects = Table::new();
            projects.insert(folder.text()?.to_owned(), Value::Table(level));
            settings.push(("projects".to_owned(), Value::Table(projects)));
        }
        if !self.plugins.is_empty() {
            let plugins = self
                .plugins
                .iter()
                .map(|(identity, enabled)| {
                    let mut setting = Table::new();
                    setting.insert("enabled".to_owned(), Value::Boolean(*enabled));
                    (identity.clone(), Value::Table(setting))
                })
                .collect();
            settings.push(("plugins".to_owned(), Value::Table(plugins)));
        }
        if !self.hooks.is_empty() {
            let state = self
                .hooks
                .iter()
                .map(|(key, hash)| {
                    let mut trusted = Table::new();
                    trusted.insert("trusted_hash".to_owned(), hash.as_str().into());
                    (key.clone(), Value::Table(trusted))
                })
                .collect();
            let mut hooks = Table::new();
            hooks.insert("state".to_owned(), Value::Table(state));
            settings.push(("hooks".to_owned(), Value::Table(hooks)));
        }
        Ok(settings)
    }
}

/// The variables, beyond [`Folders::VARIABLES`], that TJ's tools need to reach the same
/// accounts, network, temporary folders and Codex history as the session, since Codex passes its
/// servers only the variables it is told to.
pub const TOOL_VARIABLES: [&str; 24] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "XDG_RUNTIME_DIR",
    "GH_CONFIG_DIR",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "AZURE_DEVOPS_EXT_PAT",
    "AZURE_CONFIG_DIR",
    // A proxy or certificate authority that `gh` and the trackers' requests go through.
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    // The Codex settings an app-server a tool starts needs, to read the history the screen
    // writes and trust the certificates it trusts.
    "CODEX_SQLITE_HOME",
    "CODEX_CA_CERTIFICATE",
];

/// The settings only the interactive client gets: TJ's tools, the tab's title and TJ's
/// instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The running `tj`, which serves TJ's tools.
    pub tj: PathBuf,
    /// The developer instructions, the user's own joined with TJ's, as Codex replaces the
    /// user's with any given here.
    pub instructions: String,
}

impl Screen {
    /// The `-c` settings, in order: TJ's tools as dotted keys, so the user's own servers stay.
    pub fn settings(&self) -> Result<Vec<(String, Value)>, NotUnicodeError> {
        let variables = Folders::VARIABLES
            .into_iter()
            .chain(TOOL_VARIABLES)
            .map(Value::from)
            .collect();
        Ok(vec![
            ("mcp_servers.tj.command".to_owned(), self.tj.text()?.into()),
            (
                "mcp_servers.tj.args".to_owned(),
                Value::Array(vec!["mcp".into(), "--host".into(), "codex".into()]),
            ),
            (
                "mcp_servers.tj.env_vars".to_owned(),
                Value::Array(variables),
            ),
            // Creating an item can wait for another caller's create, then for each tracker.
            ("mcp_servers.tj.tool_timeout_sec".to_owned(), 300.into()),
            // The tab keeps the title TJ gave it.
            ("tui.terminal_title".to_owned(), Value::Array(Vec::new())),
            (
                "developer_instructions".to_owned(),
                self.instructions.as_str().into(),
            ),
        ])
    }
}

/// `settings` as `-c` arguments.
pub fn arguments(settings: &[(String, Value)]) -> Vec<OsString> {
    settings
        .iter()
        .flat_map(|(key, value)| ["-c".into(), format!("{key}={value}").into()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::plugin::{
        Identity, Name, Revision,
        replica::{Generation, Place},
    };

    fn copy(plugin: &str, marketplace: &str) -> Replica {
        Replica::new(
            Generation::new(7).unwrap(),
            Revision::new(
                Name::parse(plugin).unwrap(),
                crate::domain::plugin::Pin::parse(&"a".repeat(40)).unwrap(),
            ),
            Place::Codex(PathBuf::from("/codex")),
            PathBuf::from("/codex/plugins/cache/x"),
            Some(marketplace.to_owned()),
        )
    }

    fn setting(enabled: Option<bool>) -> PluginSetting {
        PluginSetting { enabled }
    }

    /// The `-c` values parsed back as TOML, by key, as Codex reads them.
    fn parsed(settings: &[(String, Value)]) -> BTreeMap<String, Value> {
        arguments(settings)
            .chunks(2)
            .map(|pair| {
                let text = pair[1].to_str().unwrap();
                let (key, value) = text.split_once('=').unwrap();
                let document: Table = format!("value = {value}").parse().unwrap();
                (key.to_owned(), document["value"].clone())
            })
            .collect()
    }

    #[test]
    fn tj_s_copies_are_on_and_every_other_copy_of_a_pinned_plugin_is_off() {
        let configured = BTreeMap::from([
            ("example@acme".to_owned(), setting(Some(true))),
            ("omega@acme".to_owned(), setting(None)),
            ("alpha@acme".to_owned(), setting(Some(false))),
            ("tool@elsewhere".to_owned(), setting(Some(true))),
        ]);
        let displaced = Displaced::new(Some("acme".to_owned()), [].into());

        let loading = Loading::new(None, &[copy("example", "tj-k-7")], &displaced, &configured);

        assert_eq!(
            loading.plugins,
            BTreeMap::from([
                ("omega@acme".to_owned(), false),
                ("example@tj-k-7".to_owned(), true),
                ("example@acme".to_owned(), false),
            ])
        );
    }

    #[test]
    fn codexs_own_copy_of_a_plugin_tj_holds_is_off_though_tj_leaves_that_identity_on() {
        let configured = BTreeMap::from([
            ("example@acme".to_owned(), setting(Some(true))),
            ("moved@acme".to_owned(), setting(Some(true))),
        ]);
        // The branch moved `acme`, and the personal layer pins `example` from where it was.
        let left = ["example@acme", "moved@acme"].map(|each| Identity::parse(each).unwrap());
        let displaced = Displaced::new(Some("acme".to_owned()), [].into()).leaving(&left.into());

        let loading = Loading::new(None, &[copy("example", "tj-k-7")], &displaced, &configured);

        assert_eq!(
            loading.plugins,
            BTreeMap::from([
                ("example@tj-k-7".to_owned(), true),
                ("example@acme".to_owned(), false),
            ])
        );
    }

    #[test]
    fn without_a_pinned_marketplace_codex_keeps_its_own_plugins() {
        let configured = BTreeMap::from([("example@acme".to_owned(), setting(Some(true)))]);

        let loading = Loading::new(None, &[], &Displaced::default(), &configured);

        assert_eq!(loading.plugins, BTreeMap::new());
    }

    #[test]
    fn only_the_hooks_of_tj_s_copies_are_trusted_by_the_hash_before_the_slash() {
        let mut loading = Loading::new(
            None,
            &[copy("example", "tj-k-7")],
            &Displaced::default(),
            &BTreeMap::new(),
        );
        let hooks: HooksAnswer = serde_json::from_value(serde_json::json!({"data": [{"hooks": [
            {"key": "example@tj-k-7:hooks/hooks.json:session_start:0:0",
             "currentHash": "sha256:ab/cd", "pluginId": "example@tj-k-7"},
            {"key": "tool@elsewhere:hooks/hooks.json:stop:0:0",
             "currentHash": "sha256:ef/01", "pluginId": "tool@elsewhere"},
            {"key": "user:stop:0:0", "currentHash": "sha256:23/45"},
        ]}]}))
        .unwrap();

        loading.trust_hooks(&hooks);

        assert_eq!(
            loading.hooks,
            BTreeMap::from([(
                "example@tj-k-7:hooks/hooks.json:session_start:0:0".to_owned(),
                "sha256:ab".to_owned()
            )])
        );
    }

    #[test]
    fn a_name_with_dots_stays_one_key_inside_its_inline_table() {
        let loading = Loading {
            trust: Some((PathBuf::from("/home/me/.cache/work"), Trust::Trusted)),
            plugins: BTreeMap::from([("example.v2@tj-k-7".to_owned(), true)]),
            hooks: BTreeMap::from([(
                "example.v2@tj-k-7:hooks/hooks.json:session_start:0:0".to_owned(),
                "sha256:ab".to_owned(),
            )]),
        };

        let settings = parsed(&loading.settings().unwrap());

        assert_eq!(
            settings["projects"]["/home/me/.cache/work"]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(
            settings["plugins"]["example.v2@tj-k-7"]["enabled"].as_bool(),
            Some(true)
        );
        assert_eq!(
            settings["hooks"]["state"]["example.v2@tj-k-7:hooks/hooks.json:session_start:0:0"]
                ["trusted_hash"]
                .as_str(),
            Some("sha256:ab")
        );
        assert_eq!(settings["features.hooks"].as_bool(), Some(true));
    }

    #[test]
    fn the_screen_runs_tj_s_tools_with_the_variables_they_need() {
        let screen = Screen {
            tj: PathBuf::from("/bin/tj"),
            instructions: "Ünïcode \"quoted\"\nlines".to_owned(),
        };

        let settings = parsed(&screen.settings().unwrap());

        assert_eq!(settings["mcp_servers.tj.command"].as_str(), Some("/bin/tj"));
        assert_eq!(
            settings["mcp_servers.tj.args"],
            Value::Array(vec!["mcp".into(), "--host".into(), "codex".into()])
        );
        let variables = settings["mcp_servers.tj.env_vars"].as_array().unwrap();
        assert!(variables.contains(&Value::from("CODEX_HOME")));
        assert!(variables.contains(&Value::from("GH_TOKEN")));
        assert_eq!(
            settings["mcp_servers.tj.tool_timeout_sec"].as_integer(),
            Some(300)
        );
        assert_eq!(
            settings["developer_instructions"].as_str(),
            Some("Ünïcode \"quoted\"\nlines")
        );
    }
}
