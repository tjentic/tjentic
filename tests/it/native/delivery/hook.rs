//! TJ's hook as Codex runs it on each platform, with `tj` and the launch in folders whose names a
//! shell would split: through PowerShell on Windows and the user's own shell elsewhere.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};

use serde_json::json;
use tj::{
    agents::{
        codex::settings::{Hook, Loading},
        hook::{Launch, Messages},
    },
    domain::{
        client::Client as Agent,
        plugin::Managed,
        standards::{
            TagName,
            coverage::{Coverage, Keys, Listed},
        },
    },
    skills::{Selected, held::Answers},
};

use super::{
    super::{client::Client, model::Model, profile::Profile},
    occurrences,
};

/// A line only the covering skill holds.
const LINE: &str = "Give each item the parts it affects.";

#[test]
#[ignore = "needs the clients clients.toml pins on PATH; CI's native jobs run it"]
fn codex_runs_the_hook_from_a_folder_whose_name_a_shell_would_split() {
    let model = Model::start();
    let profile = Profile::new(&model);
    let project = profile.project(
        "project",
        &[(
            ".tjentic/config.toml",
            "[gates.skills.unread]\nmode = \"refuse\"\n",
        )],
    );
    let folder = profile.folder("R&D it's here");
    fs::create_dir_all(&folder).unwrap();
    let tj = folder.join(format!("tj{}", env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_tj"), &tj).unwrap();
    let skill = folder.join("SKILL.md");
    fs::write(&skill, format!("---\nname: items\n---\n{LINE}\n")).unwrap();
    let launch = Launch {
        client: Agent::Codex,
        folder: project.clone(),
        always_on: BTreeSet::new(),
        skills: Selected::new(vec![covers_items(&skill)]),
        answers: Answers::Untold,
        copy_of: None,
    };
    launch.write(&folder).unwrap();
    let mut loading = Loading::new(project.clone(), &[], &Managed::default(), &BTreeMap::new());
    loading.hook = Some(Hook::new(&tj, &folder, Messages::Typed).unwrap());
    let mut options = vec![
        "--dangerously-bypass-hook-trust".to_owned(),
        // Codex otherwise starts the turn without a server that is still starting.
        "-c".to_owned(),
        "mcp_servers.tj.required=true".to_owned(),
    ];
    for (key, value) in loading.settings().unwrap() {
        options.extend(["-c".to_owned(), format!("{key}={value}")]);
    }
    let call = model.call_tj("create_item", json!({ "title": "x" }));

    Client::Codex.print_with(&profile, &project, "Create the item.", &options);

    let output = model.output(&call).expect("an answer to the call");
    assert!(
        output.contains("notes:items covers tj item create"),
        "{output}"
    );
    let requests = model.requests();
    let given = requests
        .iter()
        .any(|request| occurrences(request, LINE) == 1);
    assert!(given, "no request has the skill's text: {requests:#?}");
}

/// The skill in `file`, which covers creating an item.
fn covers_items(file: &Path) -> Listed {
    Listed::new(
        TagName::parse("notes").unwrap(),
        "items".to_owned(),
        file.to_path_buf(),
        Coverage::parse(Keys {
            commands: vec!["tj item create".to_owned()],
            ..Keys::default()
        })
        .unwrap(),
    )
    .unwrap()
}
