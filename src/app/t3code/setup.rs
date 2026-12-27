//! T3 Code's local server settings. The server supplies a default instance for each
//! built-in driver even when the file has no entry for it.

use std::{
    env, fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use tempfile::NamedTempFile;

use crate::{domain::client::Client, folders::PathExt as _, setup::Report};

use super::super::Result;

pub(in crate::app) fn configure(
    home: Option<&Path>,
    programs: &[(Client, PathBuf)],
    report: &mut Report,
) {
    let Some(base) = env::var_os("T3CODE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".t3")))
    else {
        report.note(
            "To configure T3 Code set T3CODE_HOME to its full data directory and rerun tj setup",
        );
        return;
    };
    if !base.is_absolute() {
        report.problem(
            "Set T3CODE_HOME to the full path of T3 Code's data directory and rerun tj setup",
        );
        return;
    }
    let file = base.join("userdata/settings.json");
    match update(&file, programs) {
        Ok(lines) => {
            for line in lines {
                report.note(line);
            }
        }
        Err(error) => report.problem(format!(
            "Cannot configure T3 Code at {}. {error}. Check Settings → Providers and rerun tj setup",
            file.display()
        )),
    }
}

fn update(file: &Path, programs: &[(Client, PathBuf)]) -> Result<Vec<String>> {
    let folder = file.parent().expect("settings.json is under userdata");
    if !folder.try_exists()?
        && which::which("t3").is_err()
        && !folder
            .with_file_name("bin")
            .join(format!("t3{}", env::consts::EXE_SUFFIX))
            .try_exists()?
    {
        return Ok(vec![
            "T3 Code not detected. To use it, open it once on this machine and rerun tj setup"
                .into(),
        ]);
    }
    let original = read(file)?;
    let mut settings: Value = match &original {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => json!({}),
    };
    let mut lines = Vec::new();
    let mut changed = false;
    let settings_map = settings.as_object_mut().ok_or("expected a JSON object")?;
    let mut providers = settings_map
        .remove("providerInstances")
        .unwrap_or_else(|| json!({}));
    let legacy = settings_map.get("providers");
    if legacy.is_some_and(|p| !p.is_object()) {
        return Err("expected providers to be an object".into());
    }
    let instances = providers
        .as_object_mut()
        .ok_or("expected providerInstances to be an object")?;
    for (id, instance) in instances.iter() {
        if !valid_id(id) || !instance["driver"].as_str().is_some_and(valid_id) {
            return Err("invalid provider instance ID or driver".into());
        }
    }
    for driver in ["codex", "claudeAgent"] {
        let Some((client, program)) = programs
            .iter()
            .find(|(client, _)| driver.trim_end_matches("Agent") == client.as_str())
        else {
            continue;
        };
        let path = program.text()?;
        // Until T3 migrates a legacy provider, adding a config can hide its credentials.
        let inherited = legacy.is_some_and(|p| p.get(driver).is_some())
            && instances
                .get(driver)
                .and_then(|instance| instance.get("config"))
                .is_none();
        if inherited {
            lines.push(format!("T3 Code {driver} uses legacy settings. Save it in Settings → Providers and rerun tj setup"));
        } else {
            instances
                .entry(driver)
                .or_insert_with(|| json!({"driver":driver}));
        }
        for (id, instance) in instances.iter_mut() {
            if id == driver && inherited {
                continue;
            }
            if instance["driver"] == driver {
                changed |= set_command(id, instance, *client, path, &mut lines)?;
            } else if id == driver {
                lines.push(format!("T3 Code {id} uses a different driver. In Settings → Providers add {} with Command {path}", client.product()));
            }
        }
    }
    if changed {
        settings_map.insert("providerInstances".into(), providers);
        folder.create_private()?;
        let mut staged = NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(&mut staged, &settings)?;
        writeln!(staged)?;
        if read(file)? != original {
            return Err("settings changed during setup".into());
        }
        if original.is_some() {
            staged.persist(file)?;
        } else {
            staged.persist_noclobber(file)?;
        }
        if serde_json::from_slice::<Value>(&fs::read(file)?)? != settings {
            return Err("could not verify the saved settings".into());
        }
    }
    lines.push(format!("Checked {}. In Settings → Providers verify the local environment can find each native CLI on PATH, then open a new chat. Run tj setup separately on each linked machine", file.display()));
    Ok(lines)
}

fn read(file: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(file) {
        Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
            Err("expected a writable regular settings file".into())
        }
        Ok(_) => {
            let mut opened = fs::File::open(file)?;
            // Replacing one name of a hard link would silently detach the user's dotfiles.
            #[cfg(unix)]
            let links = std::os::unix::fs::MetadataExt::nlink(&opened.metadata()?);
            #[cfg(windows)]
            let links = winapi_util::file::information(&opened)?.number_of_links();
            if links != 1 {
                return Err(
                    "settings have hard links. Change provider commands at their source".into(),
                );
            }
            let mut bytes = Vec::new();
            opened.read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// The server ignores instance IDs outside its provider slug schema.
fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_alphabetic())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn set_command(
    id: &str,
    instance: &mut Value,
    client: Client,
    path: &str,
    lines: &mut Vec<String>,
) -> Result<bool> {
    let config = &instance["config"];
    if instance.get("config").is_some_and(|c| !c.is_object())
        || [instance.get("enabled"), config.get("enabled")]
            .into_iter()
            .flatten()
            .any(|e| !e.is_boolean())
    {
        return Err(format!("invalid provider configuration or enabled flag for {id}").into());
    }
    if instance["enabled"] == false || config["enabled"] == false {
        lines.push(format!("T3 Code {id} stays disabled. To use it, enable it in Settings → Providers and rerun tj setup"));
        return Ok(false);
    }
    if config["setupMode"] == "managed" {
        lines.push(format!("T3 Code {id} uses its managed runtime. For TJ choose Use existing CLI in Settings → Providers and rerun tj setup"));
        return Ok(false);
    }
    let binary = config
        .get("binaryPath")
        .or_else(|| instance.get("binaryPath"));
    let current = match binary {
        Some(command) => command
            .as_str()
            .ok_or_else(|| format!("expected a string for {id}'s binaryPath"))?
            .trim(),
        None => "",
    };
    let change = current != path;
    if change {
        if !current.is_empty() && current != client.as_str() {
            lines.push(format!("T3 Code {id} keeps its custom command. To use TJ, set Command in Settings → Providers → {id} to {path}"));
            return Ok(false);
        }
        instance["config"]["binaryPath"] = json!(path);
    }
    lines.push(format!("T3 Code {id} command in settings is {path}"));
    Ok(change)
}
