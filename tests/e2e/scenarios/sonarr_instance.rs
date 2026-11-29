//! E2E tests for the shared Sonarr instance status and connectivity

use crate::common::*;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{Api, Patch, PatchParams};
use serde_json::json;
use sonarr_operator::crds::*;
use std::time::Duration;

const SONARR_NAME: &str = "sonarr";
const SONARR_NAMESPACE: &str = "default";

fn condition<'a>(sonarr: &'a Sonarr, type_: &str) -> Option<&'a str> {
    sonarr
        .status
        .as_ref()?
        .conditions
        .iter()
        .find(|c| c.type_ == type_)
        .map(|c| c.status.as_str())
}

#[tokio::test]
#[ignore = "requires E2E environment - run with: cargo test --test e2e -- --ignored"]
async fn test_ready_instance_is_not_progressing() {
    let ctx = TestContext::new()
        .await
        .expect("Failed to create test context");
    let api: Api<Sonarr> = Api::namespaced(ctx.client.clone(), SONARR_NAMESPACE);
    let sonarr = api.get(SONARR_NAME).await.expect("Failed to get Sonarr");

    assert_eq!(condition(&sonarr, "Ready"), Some("True"));
    assert_eq!(
        condition(&sonarr, "Progressing"),
        Some("False"),
        "a ready instance must not report Progressing=True"
    );
}

/// With an Ingress enabled, status.url points to the external host. Child resources
/// must keep working through the in-cluster Service.
#[tokio::test]
#[ignore = "requires E2E environment - run with: cargo test --test e2e -- --ignored"]
async fn test_child_resources_use_internal_url_with_ingress() {
    let mut ctx = TestContext::new()
        .await
        .expect("Failed to create test context");
    setup_e2e_namespace(&ctx.client)
        .await
        .expect("Failed to setup namespace");
    let api: Api<Sonarr> = Api::namespaced(ctx.client.clone(), SONARR_NAMESPACE);

    let set_ingress = |ingress: serde_json::Value| {
        let api = api.clone();
        async move {
            api.patch(
                SONARR_NAME,
                &PatchParams::default(),
                &Patch::Merge(&json!({ "spec": { "ingress": ingress } })),
            )
            .await
            .expect("Failed to patch Sonarr ingress");
        }
    };
    set_ingress(json!({ "enabled": true, "host": "sonarr.e2e.invalid" })).await;

    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let url = api
                .get(SONARR_NAME)
                .await
                .ok()
                .and_then(|s| s.status)
                .and_then(|s| s.url);
            if url.as_deref() == Some("http://sonarr.e2e.invalid/") {
                return;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await
    .expect("status.url did not switch to the Ingress host");

    let tag_name = unique_name("e2e-ingress-tag");
    ctx.register_cleanup("SonarrTag", E2E_NAMESPACE, &tag_name);
    let tag = SonarrTag {
        metadata: ObjectMeta {
            name: Some(tag_name.clone()),
            namespace: Some(E2E_NAMESPACE.to_string()),
            ..Default::default()
        },
        spec: SonarrTagSpec {
            sonarr_instance_ref: SonarrInstanceRef {
                name: SONARR_NAME.to_string(),
                namespace: Some(SONARR_NAMESPACE.to_string()),
            },
            label: tag_name.clone(),
        },
        status: None,
    };
    apply_resource(&ctx.client, &tag)
        .await
        .expect("Failed to create tag");
    let ready =
        wait_for_ready::<SonarrTag>(&ctx.client, E2E_NAMESPACE, &tag_name, E2E_TIMEOUT).await;

    ctx.cleanup().await;
    set_ingress(serde_json::Value::Null).await;

    ready.expect("Tag did not sync while an Ingress was enabled");
}
