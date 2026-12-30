//! Matches a delegation lane to an available provider, model release and effort in T3 Code's
//! catalog.

use serde::Serialize;
use serde_json::Value;

use crate::{
    agents::codex::wire::Model,
    app::{Open, Result},
    domain::client::{Client, Family},
};

/// Only a provider offering the selected model and effort can supply this value.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Selection<'a> {
    instance_id: &'a str,
    model: &'a str,
    options: Options<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Options<'a> {
    Effort(&'a str),
    ReasoningEffort(&'a str),
}

pub(super) fn selection<'a>(catalog: &'a Value, request: &'a Open) -> Result<Selection<'a>> {
    let providers = catalog["providers"]
        .as_array()
        .ok_or("T3 Code returned no providers")?;
    let choices: Vec<_> = providers
        .iter()
        .filter(|p| {
            p["driverKind"]
                .as_str()
                .is_some_and(|s| s.trim_end_matches("Agent") == request.agent)
        })
        .collect();
    let provider = match choices.as_slice() {
        [] => return Err(format!("T3 Code has no {} provider", request.agent).into()),
        [only] => *only,
        _ => choices
            .iter()
            .copied()
            .find(|p| p["providerInstanceId"] == catalog["inheritedProviderInstanceId"])
            .ok_or_else(|| {
                format!(
                    "choose one T3 Code provider: {}",
                    choices
                        .iter()
                        .filter_map(|p| p["providerInstanceId"].as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?,
    };
    let models = provider["models"]
        .as_array()
        .ok_or("T3 Code returned no models")?;
    let family = Family::parse(&request.model, Client::parse(&request.agent)?)?;
    let (id, model) = models
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            release(id, family).map(|version| (version, (id, m)))
        })
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, model)| model)
        .ok_or_else(|| format!("T3 Code offers no {}", request.model))?;
    let options = model["options"]
        .as_array()
        .and_then(|opts| {
            opts.iter().find_map(|option| {
                if !option["values"]
                    .as_array()?
                    .iter()
                    .any(|v| v == &request.effort)
                {
                    return None;
                }
                match option["id"].as_str()? {
                    "effort" => Some(Options::Effort(&request.effort)),
                    "reasoningEffort" => Some(Options::ReasoningEffort(&request.effort)),
                    _ => None,
                }
            })
        })
        .ok_or("T3 Code cannot use this lane's effort")?;
    Ok(Selection {
        instance_id: provider["providerInstanceId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("T3 Code returned no provider ID")?,
        model: id,
        options,
    })
}

fn release(id: &str, family: Family) -> Option<Vec<u32>> {
    match family.client() {
        Client::Codex => Model {
            model: id.to_owned(),
        }
        .release(family),
        Client::Claude if id == family.to_string() => Some(Vec::new()),
        Client::Claude => id
            .strip_prefix(&format!("claude-{family}-"))?
            .split('-')
            .map(|part| part.parse().ok())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_selection_requires_a_named_provider_offering_the_lanes_effort() {
        let request = Open {
            title: "Check changes".into(),
            folder: "project".into(),
            id: uuid::Uuid::new_v4(),
            agent: "claude".into(),
            model: "opus".into(),
            effort: "high".into(),
            prompt: "Check the change".into(),
            recipient: None,
        };
        let mut catalog = json!({"providers":[{
            "driverKind":"claudeAgent",
            "models":[{"id":"claude-opus-4-8","options":[{"id":"effort","values":["high"]}]}]
        }]});
        assert!(selection(&catalog, &request).is_err());
        catalog["providers"][0]["providerInstanceId"] = json!("local");
        let chosen = selection(&catalog, &request).unwrap();
        assert_eq!(
            json!(chosen),
            json!({
                "instanceId":"local","model":"claude-opus-4-8","options":{"effort":"high"}
            })
        );
        catalog["providers"][0]["models"][0]["options"][0]["values"] = json!(["low"]);
        assert!(selection(&catalog, &request).is_err());
    }

    #[test]
    fn only_a_release_of_the_requested_family_matches() {
        assert_eq!(release("gpt-5.10-terra", Family::Terra), Some(vec![5, 10]));
        assert_eq!(release("gpt-5.10-terra-mini", Family::Terra), None);
        assert_eq!(release("fable", Family::Fable), Some(vec![]));
        assert_eq!(release("claude-fable-5-2", Family::Fable), Some(vec![5, 2]));
        assert_eq!(release("claude-fable-5-2-mini", Family::Fable), None);
        assert_eq!(release("other-fable-5-2", Family::Fable), None);
    }
}
