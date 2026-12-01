use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::{Api, Client};

use crate::crds::SecretKeySelector;
use crate::error::{Error, Result};

pub(crate) fn now() -> k8s_openapi::apimachinery::pkg::apis::meta::v1::Time {
    k8s_openapi::apimachinery::pkg::apis::meta::v1::Time(k8s_openapi::jiff::Timestamp::now())
}

/// Create a Ready condition with the given status and message
pub fn ready_condition(status: bool, reason: &str, message: &str) -> Condition {
    Condition {
        type_: "Ready".to_string(),
        status: if status { "True" } else { "False" }.to_string(),
        reason: reason.to_string(),
        message: message.to_string(),
        last_transition_time: now(),
        observed_generation: None,
    }
}

/// Create a Progressing condition
pub fn progressing_condition(status: bool, reason: &str, message: &str) -> Condition {
    Condition {
        type_: "Progressing".to_string(),
        status: if status { "True" } else { "False" }.to_string(),
        reason: reason.to_string(),
        message: message.to_string(),
        last_transition_time: now(),
        observed_generation: None,
    }
}

/// Update conditions list, replacing existing conditions of the same type
pub fn update_conditions(conditions: &mut Vec<Condition>, new_condition: Condition) {
    if let Some(existing) = conditions
        .iter_mut()
        .find(|c| c.type_ == new_condition.type_)
    {
        if existing.status != new_condition.status || existing.reason != new_condition.reason {
            *existing = new_condition;
        }
    } else {
        conditions.push(new_condition);
    }
}

/// A secret value together with the resourceVersion it was read at
pub struct SecretValue {
    pub value: String,
    pub resource_version: Option<String>,
}

/// Read one key of a Secret, with errors that name the Secret and key
pub async fn read_secret(
    client: &Client,
    namespace: &str,
    selector: &SecretKeySelector,
) -> Result<SecretValue> {
    let secrets: Api<Secret> = Api::namespaced(client.clone(), namespace);
    let secret = secrets.get(&selector.name).await.map_err(|e| {
        Error::InvalidConfiguration(format!("cannot read Secret '{}': {e}", selector.name))
    })?;
    let bytes = secret
        .data
        .as_ref()
        .and_then(|d| d.get(&selector.key))
        .ok_or_else(|| {
            Error::InvalidConfiguration(format!(
                "Secret '{}' has no key '{}'",
                selector.name, selector.key
            ))
        })?;
    let value = String::from_utf8(bytes.0.clone()).map_err(|_| {
        Error::InvalidConfiguration(format!(
            "Secret '{}' key '{}' is not valid UTF-8",
            selector.name, selector.key
        ))
    })?;
    Ok(SecretValue {
        value,
        resource_version: secret.metadata.resource_version,
    })
}
