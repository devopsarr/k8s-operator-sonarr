use std::sync::Arc;

use kube::api::{Api, Patch, PatchParams};
use kube::runtime::controller::Action;
use kube::{Client, ResourceExt};
use serde_json::{Map, Value};
use tracing::{info, warn};

use sonarr::apis::download_client_api;
use sonarr::models::{DownloadClientResource, Field};

use crate::Context;
use crate::crds::download_client::{DownloadClientConfig, DownloadClientType};
use crate::crds::{SonarrDownloadClient, SonarrDownloadClientStatus};
use crate::error::{Error, Result};

use super::tag::get_sonarr_config;
use super::traits::{REQUEUE_DURATION, reconcile_with_finalizer, run_controller};
use super::{read_secret, ready_condition, update_conditions};

/// Start the SonarrDownloadClient controller
pub async fn run(client: Client, context: Arc<Context>) {
    run_controller::<SonarrDownloadClient, _, _>(
        client,
        context,
        "SonarrDownloadClient",
        reconcile,
    )
    .await;
}

async fn reconcile(obj: Arc<SonarrDownloadClient>, ctx: Arc<Context>) -> Result<Action> {
    reconcile_with_finalizer(obj, ctx, reconcile_apply, reconcile_cleanup).await
}

async fn reconcile_apply(dc: Arc<SonarrDownloadClient>, ctx: Arc<Context>) -> Result<Action> {
    let client = &ctx.client;
    let namespace = dc
        .namespace()
        .ok_or(Error::MissingObjectKey(".metadata.namespace"))?;
    let name = dc.name_any();

    info!("Reconciling SonarrDownloadClient: {}/{}", namespace, name);

    let config = get_sonarr_config(&ctx, client, &namespace, &dc.spec.sonarr_instance_ref).await?;

    let implementation = get_implementation_name(&dc.spec.download_client_type);
    let schema = download_client_api::list_download_client_schema(&config)
        .await?
        .into_iter()
        .find(|s| {
            s.implementation
                .as_ref()
                .and_then(|i| i.as_deref())
                .is_some_and(|i| i.eq_ignore_ascii_case(implementation))
        })
        .ok_or_else(|| {
            Error::InvalidConfiguration(format!(
                "Sonarr has no download client implementation '{implementation}'"
            ))
        })?;

    let values = config_values(client, &namespace, &dc.spec.config).await?;
    let schema_fields = schema.fields.clone().flatten().unwrap_or_default();
    let (fields, unknown) = build_fields(&schema_fields, &values);
    if !unknown.is_empty() {
        warn!(
            "SonarrDownloadClient {}/{}: {} does not support {}; ignoring",
            namespace,
            name,
            implementation,
            unknown.join(", ")
        );
    }

    // Build download client resource
    let mut dc_resource = DownloadClientResource::new();
    dc_resource.name = Some(Some(dc.spec.name.clone()));
    dc_resource.implementation = schema.implementation.clone();
    dc_resource.implementation_name = schema.implementation_name.clone();
    dc_resource.config_contract = schema.config_contract.clone();
    dc_resource.protocol = schema.protocol;
    dc_resource.fields = Some(Some(fields));
    dc_resource.enable = Some(dc.spec.enable);
    dc_resource.priority = Some(dc.spec.priority);
    dc_resource.remove_completed_downloads = Some(dc.spec.remove_completed_downloads);
    dc_resource.remove_failed_downloads = Some(dc.spec.remove_failed_downloads);
    dc_resource.tags = Some(Some(dc.spec.tags.clone()));

    let sonarr_dc = if let Some(id) = dc.status.as_ref().and_then(|s| s.id) {
        dc_resource.id = Some(id);
        match download_client_api::update_download_client(
            &config,
            id,
            Some(false),
            Some(dc_resource.clone()),
        )
        .await
        {
            Ok(d) => d,
            Err(_) => {
                dc_resource.id = None;
                download_client_api::create_download_client(&config, Some(false), Some(dc_resource))
                    .await?
            }
        }
    } else {
        let existing = download_client_api::list_download_client(&config).await?;
        if let Some(id) = existing
            .iter()
            .find(|d| d.name.as_ref().and_then(|n| n.as_ref()) == Some(&dc.spec.name))
            .and_then(|d| d.id)
        {
            dc_resource.id = Some(id);
            download_client_api::update_download_client(&config, id, Some(false), Some(dc_resource))
                .await?
        } else {
            download_client_api::create_download_client(&config, Some(false), Some(dc_resource))
                .await?
        }
    };

    // Update status
    let clients_api: Api<SonarrDownloadClient> = Api::namespaced(client.clone(), &namespace);
    let mut conditions = dc
        .status
        .as_ref()
        .map(|s| s.conditions.clone())
        .unwrap_or_default();
    update_conditions(
        &mut conditions,
        ready_condition(true, "Synced", "Download client synchronized with Sonarr"),
    );

    let status = SonarrDownloadClientStatus {
        conditions,
        id: sonarr_dc.id,
        observed_generation: dc.metadata.generation.unwrap_or(0),
    };

    let status_patch = serde_json::json!({ "status": status });
    clients_api
        .patch_status(&name, &PatchParams::default(), &Patch::Merge(&status_patch))
        .await?;

    Ok(Action::requeue(REQUEUE_DURATION))
}

/// Spec config as Sonarr field values, keyed by Sonarr's camelCase field names,
/// with secret references replaced by the secret values
async fn config_values(
    client: &Client,
    namespace: &str,
    config: &DownloadClientConfig,
) -> Result<Map<String, Value>> {
    let mut values = match serde_json::to_value(config)? {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    values.retain(|_, v| !v.is_null());

    let secrets = [
        ("passwordSecretRef", "password", &config.password_secret_ref),
        ("apiKeySecretRef", "apiKey", &config.api_key_secret_ref),
        (
            "secretTokenSecretRef",
            "secretToken",
            &config.secret_token_secret_ref,
        ),
    ];
    for (ref_key, field, selector) in secrets {
        values.remove(ref_key);
        if let Some(selector) = selector {
            let secret = read_secret(client, namespace, selector).await?;
            values.insert(field.to_string(), Value::String(secret.value));
        }
    }

    Ok(values)
}

/// Fill the implementation's schema fields with the configured values. Returns the
/// fields and the configured keys the implementation does not have.
fn build_fields(schema: &[Field], values: &Map<String, Value>) -> (Vec<Field>, Vec<String>) {
    let fields = schema
        .iter()
        .map(|field| {
            let mut field = field.clone();
            if let Some(value) = field
                .name
                .as_ref()
                .and_then(|n| n.as_deref())
                .and_then(|n| values.get(n))
            {
                field.value = Some(Some(value.clone()));
            }
            field
        })
        .collect::<Vec<_>>();

    let known = |key: &str| {
        schema
            .iter()
            .any(|f| f.name.as_ref().and_then(|n| n.as_deref()) == Some(key))
    };
    // Bool flags are always serialized; only report them when they were turned on
    let unknown = values
        .iter()
        .filter(|(k, v)| !known(k) && **v != Value::Bool(false))
        .map(|(k, _)| k.clone())
        .collect();

    (fields, unknown)
}

fn get_implementation_name(dc_type: &DownloadClientType) -> &'static str {
    match dc_type {
        DownloadClientType::Aria2 => "Aria2",
        DownloadClientType::Deluge => "Deluge",
        DownloadClientType::Flood => "Flood",
        DownloadClientType::Hadouken => "Hadouken",
        DownloadClientType::NzbGet => "Nzbget",
        DownloadClientType::NzbVortex => "NzbVortex",
        DownloadClientType::Pneumatic => "Pneumatic",
        DownloadClientType::QBittorrent => "QBittorrent",
        DownloadClientType::RTorrent => "RTorrent",
        DownloadClientType::SABnzbd => "Sabnzbd",
        DownloadClientType::TorrentBlackhole => "TorrentBlackhole",
        DownloadClientType::TorrentDownloadStation => "TorrentDownloadStation",
        DownloadClientType::Transmission => "Transmission",
        DownloadClientType::UsenetBlackhole => "UsenetBlackhole",
        DownloadClientType::UsenetDownloadStation => "UsenetDownloadStation",
        DownloadClientType::UTorrent => "UTorrent",
        DownloadClientType::Vuze => "Vuze",
    }
}

async fn reconcile_cleanup(dc: Arc<SonarrDownloadClient>, ctx: Arc<Context>) -> Result<Action> {
    let client = &ctx.client;
    let namespace = dc
        .namespace()
        .ok_or(Error::MissingObjectKey(".metadata.namespace"))?;

    info!(
        "Cleaning up SonarrDownloadClient: {}/{}",
        namespace,
        dc.name_any()
    );

    if let Some(id) = dc.status.as_ref().and_then(|s| s.id)
        && let Ok(config) =
            get_sonarr_config(&ctx, client, &namespace, &dc.spec.sonarr_instance_ref).await
    {
        let _ = download_client_api::delete_download_client(&config, id).await;
    }

    Ok(Action::await_change())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, value: Value) -> Field {
        Field {
            name: Some(Some(name.to_string())),
            value: Some(Some(value)),
            ..Field::new()
        }
    }

    #[test]
    fn fills_schema_fields_and_keeps_defaults() {
        let schema = vec![
            field("host", Value::String("localhost".into())),
            field("port", Value::from(9091)),
            field("password", Value::Null),
            field("tvCategory", Value::String("tv-sonarr".into())),
        ];
        let values = serde_json::json!({
            "host": "transmission.media.svc",
            "password": "s3cret",
        });
        let (fields, unknown) = build_fields(&schema, values.as_object().unwrap());

        let get = |n: &str| {
            fields
                .iter()
                .find(|f| f.name == Some(Some(n.to_string())))
                .and_then(|f| f.value.clone().flatten())
        };
        assert_eq!(
            get("host"),
            Some(Value::String("transmission.media.svc".into()))
        );
        assert_eq!(get("password"), Some(Value::String("s3cret".into())));
        assert_eq!(get("port"), Some(Value::from(9091)));
        assert_eq!(get("tvCategory"), Some(Value::String("tv-sonarr".into())));
        assert!(unknown.is_empty());
    }

    #[test]
    fn reports_unsupported_settings() {
        let schema = vec![field("host", Value::Null)];
        let values = serde_json::json!({
            "host": "x",
            "rpcPath": "/rpc",
            "addPaused": false,
            "useSsl": true,
        });
        let (_, mut unknown) = build_fields(&schema, values.as_object().unwrap());
        unknown.sort();
        assert_eq!(unknown, vec!["rpcPath", "useSsl"]);
    }

    #[test]
    fn config_serializes_to_sonarr_field_names() {
        let config = DownloadClientConfig {
            url_base: Some("/transmission".into()),
            tv_directory: Some("/downloads/tv".into()),
            ..Default::default()
        };
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(value["urlBase"], "/transmission");
        assert_eq!(value["tvDirectory"], "/downloads/tv");
        assert!(value.get("useSsl").is_some());
    }
}
