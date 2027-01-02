//! Builds Codex settings for command-line overrides and app requests, including project
//! plugins and TJ's tools.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use easy_ext::ext;
use toml::{Table, Value};

use super::wire::{HooksAnswer, PluginSetting};
use crate::{
    agents::{
        hook::{self, Carrier, Messages},
        mcp::Host,
    },
    domain::{
        client::Client,
        plugin::{Managed, replica::Replica},
    },
    folders::{Folders, NotUnicodeError, PathExt as _},
};

/// What makes a Codex process load TJ's plugins in a folder: every process that starts or
/// resumes a thread gets it, so none loads plugins TJ didn't choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loading {
    /// The folder it starts in. TJ starts Codex only where the user said yes, so Codex loads the
    /// folder's own settings and hooks and doesn't ask again, whatever its own record says.
    pub folder: PathBuf,
    /// Each plugin, as `<plugin>@<marketplace>`, and whether it is on.
    pub plugins: BTreeMap<String, bool>,
    /// The hooks TJ trusts, by their key in `hooks.state`, with the hash Codex trusts them by.
    pub hooks: BTreeMap<String, String>,
    /// TJ's own hook, for a session with skills that cover some of its steps.
    pub hook: Option<Hook>,
}

/// TJ's hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    /// The command line Codex gives a shell.
    command: String,
    messages: Messages,
}

impl Hook {
    /// `tj` as the hook of the launch whose folder is `scratch`, in a conversation whose
    /// `messages` come from there.
    pub fn new(tj: &Path, scratch: &Path, messages: Messages) -> Result<Self, NotUnicodeError> {
        let mut words = vec![tj.text()?.to_owned()];
        for argument in hook::arguments(Carrier::Context, scratch) {
            words.push(Path::new(&argument).text()?.to_owned());
        }
        Ok(Self {
            command: words.join_for_shell(),
            messages,
        })
    }

    /// The events it runs on, as Codex's settings name them.
    fn events(&self) -> impl Iterator<Item = &'static str> {
        let messages = (self.messages == Messages::Typed).then_some("UserPromptSubmit");
        let all = ["PreToolUse", "PostCompact", "SessionStart"];
        all.into_iter().chain(messages)
    }

    /// Whether `listed` is this one, which no other hook of the user's is taken for.
    fn is(&self, listed: &super::wire::Hook) -> bool {
        listed.source.as_deref() == Some("sessionFlags")
            && listed.command.as_ref() == Some(&self.command)
    }

    /// Its table for each event.
    fn settings(&self) -> impl Iterator<Item = (String, Value)> {
        self.events().map(|event| {
            let mut run = Table::new();
            run.insert("type".to_owned(), "command".into());
            run.insert("command".to_owned(), self.command.as_str().into());
            run.insert("timeout".to_owned(), hook::TIMEOUT.into());
            let mut group = Table::new();
            if event != "PostCompact" {
                // The skills' text goes in the context, whole however long it is.
                run.insert("additionalContextLimit".to_owned(), 0.into());
            }
            if event == "SessionStart" {
                group.insert("matcher".to_owned(), "^(compact|fork)$".into());
            }
            if event == "PreToolUse" {
                // Every server's tools, since Codex gives the hook before TJ has read which ones a
                // personal plugin's skills cover, and an open thread keeps it when they change.
                group.insert("matcher".to_owned(), "^(Bash|apply_patch|mcp__.*)$".into());
            }
            group.insert("hooks".to_owned(), Value::Array(vec![Value::Table(run)]));
            (event.to_owned(), Value::Array(vec![Value::Table(group)]))
        })
    }
}

/// The words of a command.
#[ext(SliceExt)]
impl [String] {
    /// It as one line for the shell Codex runs a hook's command in: the
    /// [environment's own](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/core/src/session/mod.rs#L6357),
    /// which on Windows is
    /// [PowerShell](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/shell-command/src/shell_detect.rs#L363).
    fn join_for_shell(&self) -> String {
        if cfg!(windows) {
            // PowerShell ends a quoted word at a curly quote too, and takes two of any as one.
            let quote = |word: &String| {
                let doubled = word.chars().flat_map(|char| {
                    let times = if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(char) {
                        2
                    } else {
                        1
                    };
                    std::iter::repeat_n(char, times)
                });
                format!("'{}'", doubled.collect::<String>())
            };
            // `&` runs the first word, which quotes alone would make a value.
            let words: Vec<String> = self.iter().map(quote).collect();
            format!("& {}", words.join(" "))
        } else {
            shlex::try_join(self.iter().map(String::as_str)).expect("a path has no NUL byte")
        }
    }
}

impl Loading {
    /// What a start in `folder` loads: TJ's `copies` on, as Codex knows
    /// them, and every plugin `managed` covers that `configured` turns on, off. Every other plugin
    /// stays as Codex's settings have it.
    pub fn new(
        folder: PathBuf,
        copies: &[Replica],
        managed: &Managed,
        configured: &BTreeMap<String, PluginSetting>,
    ) -> Self {
        let mut plugins: BTreeMap<String, bool> = configured
            .iter()
            .filter(|(identity, setting)| {
                setting.enabled != Some(false) && managed.covers(identity)
            })
            .map(|(identity, _)| (identity.clone(), false))
            .collect();
        for copy in copies {
            if let Some(marketplace) = copy.marketplace() {
                plugins.insert(format!("{}@{marketplace}", copy.revision().plugin()), true);
            }
        }
        Self {
            folder,
            plugins,
            hooks: BTreeMap::new(),
            hook: None,
        }
    }

    /// Trust TJ's own hook among `hooks`, and where `vouched` each that one of TJ's copies brings,
    /// by the hash Codex reports for it: the part of its `currentHash` before any `/`. Codex then
    /// runs them without asking, and every other hook stays Codex's choice. A yes to the folder
    /// accepts what its default branch accepted, so it doesn't vouch for a marketplace that only
    /// the checked-out branch names.
    pub fn trust_hooks(&mut self, hooks: &HooksAnswer, vouched: bool) {
        for hook in hooks.data.iter().flat_map(|entry| &entry.hooks) {
            let copys = hook
                .plugin_id
                .as_ref()
                .is_some_and(|plugin| self.plugins.get(plugin) == Some(&true));
            let ours = (vouched && copys) || self.hook.as_ref().is_some_and(|own| own.is(hook));
            if let (true, Some(hash)) = (ours, hook.current_hash.split('/').next()) {
                self.hooks.insert(hook.key.clone(), hash.to_owned());
            }
        }
    }

    /// Whether Codex lists TJ's hook among `hooks` for each of its events, or needs none.
    pub fn runs_hook(&self, hooks: &HooksAnswer) -> bool {
        self.hook.as_ref().is_none_or(|own| {
            let hooks = hooks.data.iter().flat_map(|entry| &entry.hooks);
            hooks.filter(|hook| own.is(hook)).count() == own.events().count()
        })
    }

    /// The `-c` settings, in order.
    pub fn settings(&self) -> Result<Vec<(String, Value)>, NotUnicodeError> {
        let mut level = Table::new();
        level.insert("trust_level".to_owned(), "trusted".into());
        // Codex splits dotted command-line keys, so keep paths and plugin names inside inline tables.
        let mut projects = Table::new();
        projects.insert(self.folder.text()?.to_owned(), Value::Table(level));
        let mut settings = vec![
            // On whatever the user's settings say, for TJ's launch only (Tommy, 4 Dec 2026).
            ("features.plugins".to_owned(), Value::Boolean(true)),
            ("features.hooks".to_owned(), Value::Boolean(true)),
            // A background model writes Codex's own memories, with nothing to say what replaces
            // one, so a session gets TJ's notes alone.
            ("features.memories".to_owned(), Value::Boolean(false)),
            ("projects".to_owned(), Value::Table(projects)),
        ];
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
        // One table, since a later `-c hooks` would replace an earlier one.
        let mut hooks = Table::new();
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
            hooks.insert("state".to_owned(), Value::Table(state));
        }
        hooks.extend(self.hook.iter().flat_map(Hook::settings));
        if !hooks.is_empty() {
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
        let mut settings = tools(&self.tj, Host::Terminal)?;
        settings.extend([
            // WORKAROUND(codex 0.172.0,
            // https://learn.chatgpt.com/docs/config-file/config-reference): Codex's screen serves
            // a tool that starts threads on a model of the agent's choice, which no setting turns
            // off, but only while no other server has this name. Remove when a setting does.
            (
                "mcp_servers.codex_tui.command".to_owned(),
                "/usr/bin/true".into(),
            ),
            ("mcp_servers.codex_tui.enabled".to_owned(), false.into()),
            // The tab keeps the title TJ gave it.
            ("tui.terminal_title".to_owned(), Value::Array(Vec::new())),
            (
                "developer_instructions".to_owned(),
                self.instructions.as_str().into(),
            ),
        ]);
        Ok(settings)
    }
}

/// Session tools and behaviour shared by Codex's own screen and app conversations.
pub(super) fn tools(
    tj: &std::path::Path,
    host: Host,
) -> Result<Vec<(String, Value)>, NotUnicodeError> {
    // Codex omits its session markers from the server environment.
    let args = host
        .arguments(Some(Client::Codex))
        .into_iter()
        .map(Value::from)
        .collect();
    let variables = Folders::VARIABLES
        .into_iter()
        .chain(TOOL_VARIABLES)
        .map(Value::from)
        .collect();
    Ok(vec![
        ("mcp_servers.tj.command".to_owned(), tj.text()?.into()),
        ("mcp_servers.tj.args".to_owned(), Value::Array(args)),
        (
            "mcp_servers.tj.env_vars".to_owned(),
            Value::Array(variables),
        ),
        (
            "mcp_servers.tj.tool_timeout_sec".to_owned(),
            // `wait`'s, for a subagent. A tool may also first build a new `tj`.
            3600.into(),
        ),
        // A subagent starts only through TJ's `lane`, which has the work judged first and sets its
        // model. Both settings are needed: either alone leaves some models Codex's own subagent
        // tools (0.172.0).
        ("agents.enabled".to_owned(), false.into()),
        ("features.multi_agent_v2".to_owned(), false.into()),
        // Called by themselves, TJ's tools can wait and show who calls them.
        (
            "features.code_mode.direct_only_tool_namespaces".to_owned(),
            Value::Array(vec!["mcp__tj".into()]),
        ),
        // Codex alone knows when its turns run, and holds off idle sleep for each.
        ("features.prevent_idle_sleep".to_owned(), true.into()),
    ])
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
        Name, Revision,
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

    fn managed() -> Managed {
        Managed::new(Some("acme".to_owned()), std::collections::BTreeSet::new())
    }

    fn folder() -> PathBuf {
        PathBuf::from("/home/me/.cache/work")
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
    fn tj_s_copies_are_on_and_every_other_plugin_of_the_marketplace_is_off() {
        let configured = BTreeMap::from([
            ("example@acme".to_owned(), setting(Some(true))),
            ("omega@acme".to_owned(), setting(None)),
            ("alpha@acme".to_owned(), setting(Some(false))),
            ("tool@elsewhere".to_owned(), setting(Some(true))),
        ]);

        let loading = Loading::new(
            folder(),
            &[copy("example", "tj-k-7")],
            &managed(),
            &configured,
        );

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
    fn only_the_hooks_of_tj_s_copies_are_trusted_by_the_hash_before_the_slash() {
        let mut loading = Loading::new(
            folder(),
            &[copy("example", "tj-k-7")],
            &managed(),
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

        loading.trust_hooks(&hooks, false);
        assert_eq!(loading.hooks, BTreeMap::new(), "nobody vouches for them");

        loading.trust_hooks(&hooks, true);
        assert_eq!(
            loading.hooks,
            BTreeMap::from([(
                "example@tj-k-7:hooks/hooks.json:session_start:0:0".to_owned(),
                "sha256:ab".to_owned()
            )])
        );
    }

    #[test]
    fn only_tj_s_own_hook_is_trusted_beside_its_copies_and_settings_give_it_with_its_hashes() {
        let mut loading = Loading::new(folder(), &[], &Managed::default(), &BTreeMap::new());
        loading.hook = Some(own(Messages::Given));
        let command =
            parsed(&loading.settings().unwrap())["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .to_owned();
        let listed = |source: &str, command: &str, key: &str| {
            serde_json::json!({"key": key, "currentHash": "sha256:ab", "source": source,
                               "command": command})
        };
        let ours = [
            listed("sessionFlags", &command, "pre"),
            listed("sessionFlags", &command, "post"),
            listed("sessionFlags", &command, "start"),
        ];
        let theirs = [
            listed("user", &command, "copied"),
            listed("sessionFlags", "rm x", "other"),
        ];
        let answer = |hooks: &[serde_json::Value]| -> HooksAnswer {
            serde_json::from_value(serde_json::json!({"data": [{"hooks": hooks}]})).unwrap()
        };

        assert!(!loading.runs_hook(&answer(&theirs)));
        let all = answer(&[&ours[..], &theirs[..]].concat());
        assert!(loading.runs_hook(&all));
        // TJ's own needs nobody to vouch for a marketplace.
        loading.trust_hooks(&all, false);

        let settings = parsed(&loading.settings().unwrap());
        let hooks = settings["hooks"].as_table().unwrap();
        assert_eq!(
            hooks.keys().map(String::as_str).collect::<Vec<_>>(),
            ["PostCompact", "PreToolUse", "SessionStart", "state"]
        );
        let trusted = hooks["state"].as_table().unwrap();
        assert_eq!(
            trusted.keys().map(String::as_str).collect::<Vec<_>>(),
            ["post", "pre", "start"]
        );
        for event in ["PreToolUse", "SessionStart"] {
            let run = &hooks[event][0]["hooks"][0];
            assert_eq!(
                run["additionalContextLimit"].as_integer(),
                Some(0),
                "{event}"
            );
        }
    }

    #[test]
    fn codex_s_own_hook_gets_the_messages_only_where_no_relay_sees_them_first() {
        for (messages, hooked) in [(Messages::Typed, true), (Messages::Given, false)] {
            let mut loading = Loading::new(folder(), &[], &Managed::default(), &BTreeMap::new());
            loading.hook = Some(own(messages));

            let settings = parsed(&loading.settings().unwrap());

            let hooks = settings["hooks"].as_table().unwrap();
            assert_eq!(
                hooks.contains_key("UserPromptSubmit"),
                hooked,
                "{messages:?}"
            );
            let matcher = hooks["PreToolUse"][0]["matcher"].as_str();
            assert_eq!(matcher, Some("^(Bash|apply_patch|mcp__.*)$"));
        }
    }

    fn own(messages: Messages) -> Hook {
        Hook::new(Path::new("/bin/tj"), Path::new("/a b"), messages).unwrap()
    }

    #[test]
    fn a_name_with_dots_stays_one_key_inside_its_inline_table() {
        let loading = Loading {
            folder: folder(),
            plugins: BTreeMap::from([("example.v2@tj-k-7".to_owned(), true)]),
            hooks: BTreeMap::from([(
                "example.v2@tj-k-7:hooks/hooks.json:session_start:0:0".to_owned(),
                "sha256:ab".to_owned(),
            )]),
            hook: None,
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
        assert_eq!(settings["features.memories"].as_bool(), Some(false));
    }

    #[test]
    fn the_app_names_the_client_and_requests_app_tools() {
        let settings = parsed(&tools(std::path::Path::new("/bin/tj"), Host::App).unwrap());
        assert_eq!(
            settings["mcp_servers.tj.args"],
            Value::Array(vec![
                "mcp".into(),
                "--host".into(),
                "codex".into(),
                "--app".into()
            ])
        );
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
            Some(3600)
        );
        assert_eq!(
            settings["developer_instructions"].as_str(),
            Some("Ünïcode \"quoted\"\nlines")
        );
    }
}
