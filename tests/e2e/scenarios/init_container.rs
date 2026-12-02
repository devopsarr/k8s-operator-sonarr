//! E2E test for a Sonarr instance with a user-defined init container
//!
//! Uses its own namespace and Sonarr instance so the shared `default/sonarr` instance
//! is untouched.

use crate::common::*;
use k8s_openapi::api::core::v1::{Namespace, Pod, Secret};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{Api, DeleteParams, ListParams, LogParams, Patch, PatchParams};
use serde_json::json;
use sonarr_operator::crds::Sonarr;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::sleep;

const NAMESPACE: &str = "sonarr-init-e2e";
const NAME: &str = "init";
const TIMEOUT: Duration = Duration::from_secs(360);

fn is_ready(sonarr: &Sonarr) -> bool {
    sonarr.status.as_ref().is_some_and(|s| {
        s.conditions
            .iter()
            .any(|c| c.type_ == "Ready" && c.status == "True")
    })
}

#[tokio::test]
#[ignore = "requires E2E environment - run with: cargo test --test e2e -- --ignored"]
async fn test_sonarr_with_user_init_container() {
    let client = e2e_client().await;
    let params = PatchParams::apply("sonarr-e2e-test").force();

    let namespaces: Api<Namespace> = Api::all(client.clone());
    tokio::time::timeout(TIMEOUT, async {
        // A previous run may still be deleting the namespace
        while namespaces
            .get_opt(NAMESPACE)
            .await
            .ok()
            .flatten()
            .is_some_and(|ns| ns.metadata.deletion_timestamp.is_some())
        {
            sleep(Duration::from_secs(3)).await;
        }
    })
    .await
    .expect("leftover namespace was not deleted");
    namespaces
        .patch(
            NAMESPACE,
            &params,
            &Patch::Apply(&json!({
                "apiVersion": "v1", "kind": "Namespace", "metadata": { "name": NAMESPACE }
            })),
        )
        .await
        .expect("Failed to create namespace");

    let secrets: Api<Secret> = Api::namespaced(client.clone(), NAMESPACE);
    let secret = Secret {
        metadata: ObjectMeta {
            name: Some("init-token".to_string()),
            namespace: Some(NAMESPACE.to_string()),
            ..Default::default()
        },
        string_data: Some(BTreeMap::from([(
            "token".to_string(),
            "from-secret".to_string(),
        )])),
        ..Default::default()
    };
    secrets
        .patch("init-token", &params, &Patch::Apply(&secret))
        .await
        .expect("Failed to create secret");

    let sonarrs: Api<Sonarr> = Api::namespaced(client.clone(), NAMESPACE);
    sonarrs
        .patch(
            NAME,
            &params,
            &Patch::Apply(&json!({
                "apiVersion": "devopsarr.io/v1alpha1",
                "kind": "Sonarr",
                "metadata": { "name": NAME, "namespace": NAMESPACE },
                "spec": {
                    "config": { "authenticationMethod": "None" },
                    "volumes": [{ "name": "media", "emptyDir": {} }],
                    "volumeMounts": [{ "name": "media", "mountPath": "/media" }],
                    "initContainer": {
                        "command": ["sh", "-c",
                            "test -f /config/config.xml && test -d /media && echo token=$TOKEN"],
                        "env": [{
                            "name": "TOKEN",
                            "valueFrom": { "secretKeyRef": { "name": "init-token", "key": "token" } }
                        }]
                    }
                }
            })),
        )
        .await
        .expect("Failed to create Sonarr");

    let ready = tokio::time::timeout(TIMEOUT, async {
        loop {
            if sonarrs.get(NAME).await.is_ok_and(|s| is_ready(&s)) {
                return;
            }
            sleep(Duration::from_secs(3)).await;
        }
    })
    .await;

    let pods: Api<Pod> = Api::namespaced(client.clone(), NAMESPACE);
    let pod = pods
        .list(&ListParams::default())
        .await
        .ok()
        .and_then(|l| l.items.into_iter().next());
    let logs = match pod.as_ref().and_then(|p| p.metadata.name.clone()) {
        Some(pod_name) => pods
            .logs(
                &pod_name,
                &LogParams {
                    container: Some("init-user".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap_or_else(|e| format!("<no logs: {e}>")),
        None => "<no pod>".to_string(),
    };

    let _ = sonarrs.delete(NAME, &DeleteParams::default()).await;
    tokio::time::timeout(TIMEOUT, async {
        while sonarrs.get_opt(NAME).await.ok().flatten().is_some() {
            sleep(Duration::from_secs(3)).await;
        }
    })
    .await
    .expect("Sonarr was not deleted");
    let _ = namespaces.delete(NAMESPACE, &DeleteParams::default()).await;

    assert!(
        ready.is_ok(),
        "Sonarr with a user init container did not become ready\npod: {:?}\ninit-user logs: {logs}",
        pod.and_then(|p| p.status)
    );
    assert!(
        logs.contains("token=from-secret"),
        "init-user should run with the config/media mounts and the Secret env, got: {logs}"
    );
}
