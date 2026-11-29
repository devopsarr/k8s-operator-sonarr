//! E2E tests for host settings in `Sonarr.spec.config`
//!
//! Patches the shared Sonarr instance with settings that are applied through the host
//! config API (no pod restart), and checks that the auth password is only re-applied
//! when its Secret changes.

use crate::common::*;
use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{Api, DeleteParams, Patch, PatchParams};
use serde_json::{Value, json};
use sonarr_operator::crds::Sonarr;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const SONARR_NAME: &str = "sonarr";
const SONARR_NAMESPACE: &str = "default";
const AUTH_SECRET: &str = "e2e-host-auth";

async fn apply_password(client: &kube::Client, password: &str) {
    let secrets: Api<Secret> = Api::namespaced(client.clone(), SONARR_NAMESPACE);
    let secret = Secret {
        metadata: ObjectMeta {
            name: Some(AUTH_SECRET.to_string()),
            namespace: Some(SONARR_NAMESPACE.to_string()),
            ..Default::default()
        },
        string_data: Some(BTreeMap::from([(
            "password".to_string(),
            password.to_string(),
        )])),
        ..Default::default()
    };
    secrets
        .patch(
            AUTH_SECRET,
            &PatchParams::apply("sonarr-e2e-test").force(),
            &Patch::Apply(&secret),
        )
        .await
        .expect("Failed to apply auth secret");
}

async fn patch_sonarr(api: &Api<Sonarr>, patch: Value) {
    api.patch(SONARR_NAME, &PatchParams::default(), &Patch::Merge(&patch))
        .await
        .expect("Failed to patch Sonarr");
}

/// Force a reconcile by touching an annotation (Secret changes are not watched)
async fn trigger_reconcile(api: &Api<Sonarr>, value: &str) {
    patch_sonarr(
        api,
        json!({ "metadata": { "annotations": { "e2e.devopsarr.io/reconcile": value } } }),
    )
    .await;
}

fn host_config_synced(sonarr: &Sonarr) -> bool {
    sonarr.status.as_ref().is_some_and(|s| {
        s.conditions
            .iter()
            .any(|c| c.type_ == "HostConfigSynced" && c.status == "True")
    })
}

#[tokio::test]
#[ignore = "requires E2E environment - run with: cargo test --test e2e -- --ignored"]
async fn test_host_config_applied_and_password_rotation() {
    let ctx = TestContext::new()
        .await
        .expect("Failed to create test context");
    let api: Api<Sonarr> = Api::namespaced(ctx.client.clone(), SONARR_NAMESPACE);

    let original = ctx
        .sonarr
        .get_host_config()
        .await
        .expect("Failed to get host config");
    let log_size_limit = if original["logSizeLimit"] == 3 { 4 } else { 3 };
    let pod_template_before = deployment_template_hash(&ctx.client).await;

    apply_password(&ctx.client, "first-password").await;
    patch_sonarr(
        &api,
        json!({ "spec": { "config": {
            "trustedNetworks": ["10.0.0.0/8", "192.168.0.0/16"],
            "logSizeLimit": log_size_limit,
            "backup": { "retention": 21 },
            "certificateValidation": "disabledForLocalAddresses",
            "username": "e2eadmin",
            "passwordSecretRef": { "name": AUTH_SECRET, "key": "password" }
        } } }),
    )
    .await;

    let applied = wait_for_host_config(&ctx, &api, |hc| {
        hc["trustedNetworks"] == "10.0.0.0/8, 192.168.0.0/16"
            && hc["logSizeLimit"] == log_size_limit
            && hc["backupRetention"] == 21
            && hc["certificateValidation"] == "disabledForLocalAddresses"
            && hc["username"] == "e2eadmin"
    })
    .await;
    let first_hash = applied["password"].clone();
    assert!(
        first_hash.as_str().is_some_and(|h| !h.is_empty()),
        "user should have a password"
    );
    assert_eq!(
        applied["apiKey"], original["apiKey"],
        "API key must not change"
    );

    // An unrelated reconcile must not re-hash the unchanged password
    trigger_reconcile(&api, "1").await;
    sleep(Duration::from_secs(10)).await;
    let unchanged = ctx.sonarr.get_host_config().await.unwrap();
    assert_eq!(
        unchanged["password"], first_hash,
        "password re-applied without a Secret change"
    );

    // Rotating the Secret re-applies the password
    apply_password(&ctx.client, "second-password").await;
    trigger_reconcile(&api, "2").await;
    wait_for_host_config(&ctx, &api, |hc| hc["password"] != first_hash).await;

    assert_eq!(
        pod_template_before,
        deployment_template_hash(&ctx.client).await,
        "API-applied settings must not roll the Sonarr pod"
    );

    // Stop managing the settings; values stay in Sonarr
    patch_sonarr(
        &api,
        json!({
            "metadata": { "annotations": { "e2e.devopsarr.io/reconcile": null } },
            "spec": { "config": {
                "trustedNetworks": null, "logSizeLimit": null, "backup": null,
                "certificateValidation": null, "username": null, "passwordSecretRef": null
            } }
        }),
    )
    .await;
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), SONARR_NAMESPACE);
    let _ = secrets.delete(AUTH_SECRET, &DeleteParams::default()).await;
}

async fn deployment_template_hash(client: &kube::Client) -> Option<String> {
    use k8s_openapi::api::apps::v1::Deployment;
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), SONARR_NAMESPACE);
    let deployment = deployments.get("sonarr-sonarr").await.ok()?;
    serde_json::to_string(&deployment.spec?.template).ok()
}

async fn wait_for_host_config(
    ctx: &TestContext,
    api: &Api<Sonarr>,
    check: impl Fn(&Value) -> bool,
) -> Value {
    timeout(E2E_TIMEOUT, async {
        loop {
            let sonarr = api.get(SONARR_NAME).await.expect("Failed to get Sonarr");
            if let Ok(hc) = ctx.sonarr.get_host_config().await
                && host_config_synced(&sonarr)
                && check(&hc)
            {
                return hc;
            }
            sleep(Duration::from_secs(2)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!("Timed out waiting for host config to be applied");
    })
}
