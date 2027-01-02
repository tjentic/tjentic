//! A project that selects one of two plugins, whose skills' texts are markers to look for in what
//! a client sends.

use std::path::PathBuf;

use serde_json::Value;

use super::profile::Profile;
use crate::local_github::{GitHub, settings};

/// The commit the marketplace is at.
pub(super) const MARKETPLACE: &str = "1111111111111111111111111111111111111111";
/// The pin of `notes`, the plugin the skills cases select, and of `unpicked`, which they don't.
pub(super) const NOTES: &str = "cccccccccccccccccccccccccccccccccccccccc";
const UNPICKED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// The text of `notes`' always-on skill.
pub(super) const ALWAYS: &str = "Marker one: answer in plain words.";
/// The description of `notes`' ordinary skill, which only the client's skill list carries.
pub(super) const LISTED: &str = "Marker two: use when pacing work.";
/// The text of `notes`' ordinary skill, which no request carries until the skill is used.
pub(super) const UNUSED: &str = "Marker three: the pace skill's own text.";
/// The text of `notes`' skill `judge`, which a project can name to judge lanes by.
pub(super) const JUDGES: &str = "Marker four: give every inventory to L6.";

/// A local GitHub whose marketplace pins `notes`, with the always-on skill `voice` and the
/// ordinary skills `pace` and `judge`, and `unpicked`, with an always-on skill of its own.
pub(super) fn github() -> GitHub {
    let github = GitHub::start();
    github.marketplace(MARKETPLACE, &[("notes", NOTES), ("unpicked", UNPICKED)]);
    for (plugin, pin) in [("notes", NOTES), ("unpicked", UNPICKED)] {
        let voice = format!(
            "---\nname: voice\ndescription: {plugin}'s voice\nmetadata:\n  always-on: true\n---\n{plugin}: {ALWAYS}\n"
        );
        let pace = format!("---\nname: pace\ndescription: \"{plugin}: {LISTED}\"\n---\n{UNUSED}\n");
        let judge = format!("---\nname: judge\ndescription: {plugin}'s lanes\n---\n{JUDGES}\n");
        github.publish(
            plugin,
            pin,
            &[
                (
                    ".claude-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}"}}"#),
                ),
                (
                    ".codex-plugin/plugin.json",
                    &format!(r#"{{"name": "{plugin}"}}"#),
                ),
                ("skills/voice/SKILL.md", &voice),
                ("skills/pace/SKILL.md", &pace),
                ("skills/tasks/judge/SKILL.md", &judge),
            ],
            &[],
        );
    }
    github
}

/// A project of `profile`'s that selects `notes` in both clients.
pub(super) fn project(profile: &Profile) -> PathBuf {
    profile.project(
        "project",
        &[
            (".claude/settings.json", &settings(&["notes@acme"])),
            (
                ".codex/config.toml",
                "[plugins.\"notes@acme\"]\nenabled = true\n",
            ),
        ],
    )
}

/// The file of `notes`' skill `name` as `request`, a Codex thread's first, lists it: Codex says once
/// which folder the short name before each skill's path stands for.
pub(super) fn codex_file(request: &Value, name: &str) -> String {
    let request = request.to_string();
    let mut roots = request.split('`').filter(|root| root.contains("/notes/"));
    let root = roots.next_back().expect("the skills' folder is named");
    format!("{root}/{name}/SKILL.md")
}
