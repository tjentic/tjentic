//! Matches a delegation lane to an available provider, model release and effort in T3 Code's
//! catalog.

use serde_json::{Value, json};

use crate::{
    agents::codex::wire::Model,
    app::{Open, Result},
    domain::client::{Client, Family},
};

pub(super) fn selection(catalog: &Value, request: &Open) -> Result<Value> {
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
    let model = models
        .iter()
        .filter_map(|m| release(m["id"].as_str()?, family).map(|version| (version, m)))
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, model)| model)
        .ok_or_else(|| format!("T3 Code offers no {}", request.model))?;
    let effort = model["options"]
        .as_array()
        .and_then(|opts| {
            opts.iter().find(|o| {
                matches!(o["id"].as_str(), Some("effort" | "reasoningEffort"))
                    && o["values"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == &request.effort))
            })
        })
        .and_then(|o| o["id"].as_str())
        .ok_or("T3 Code cannot use this lane's effort")?;
    Ok(json!({
        "instanceId": provider["providerInstanceId"],
        "model": model["id"],
        "options": {(effort): request.effort}
    }))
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
