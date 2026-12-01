//! E2E tests for in-pod TLS issued by cert-manager
//!
//! Uses its own namespace and Sonarr instance so the shared `default/sonarr` instance
//! is untouched. Requires cert-manager in the cluster.

use crate::common::*;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::core::v1::{Namespace, Secret, Service};
use kube::api::{Api, DeleteParams, DynamicObject, Patch, PatchParams};
use kube::core::{ApiResource, GroupVersionKind};
use serde_json::json;
use sonarr_operator::crds::Sonarr;
use std::future::Future;
use std::time::Duration;
use tokio::time::sleep;

const NAMESPACE: &str = "sonarr-tls-e2e";
const NAME: &str = "tls";
const SERVICE: &str = "tls-sonarr";
const DEPLOYMENT: &str = "tls-sonarr";
const TLS_SECRET: &str = "tls-sonarr-tls";
const TLS_PORT: i32 = 9898;
const HASH_ANNOTATION: &str = "devopsarr.io/tls-keystore-hash";
const TIMEOUT: Duration = Duration::from_secs(360);

fn cert_manager_api(kind: &str, plural: &str) -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("cert-manager.io", "v1", kind),
        plural,
    )
}

/// Poll `check` until it returns `Some`, panicking with `what` on timeout
async fn wait_for<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Some(value) = check().await {
                return value;
            }
            sleep(Duration::from_secs(3)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Timed out waiting for {what}"))
}

/// GET a path on the Sonarr Service through the API server's service proxy
async fn proxy_get(client: &kube::Client, scheme: &str, port: i32, path: &str) -> Option<u16> {
    let request = http::Request::get(format!(
        "/api/v1/namespaces/{NAMESPACE}/services/{scheme}:{SERVICE}:{port}/proxy{path}"
    ))
    .body(kube::client::Body::from(Vec::new()))
    .ok()?;
    client.send(request).await.ok().map(|r| r.status().as_u16())
}

fn condition(sonarr: &Sonarr, type_: &str) -> Option<String> {
    sonarr
        .status
        .as_ref()?
        .conditions
        .iter()
        .find(|c| c.type_ == type_)
        .map(|c| c.status.clone())
}

async fn pod_hash(deployments: &Api<Deployment>) -> Option<String> {
    deployments
        .get(DEPLOYMENT)
        .await
        .ok()?
        .spec?
        .template
        .metadata?
        .annotations?
        .get(HASH_ANNOTATION)
        .cloned()
}

async fn diagnostics(client: &kube::Client) -> String {
    let sonarrs: Api<Sonarr> = Api::namespaced(client.clone(), NAMESPACE);
    let certs: Api<DynamicObject> = Api::namespaced_with(
        client.clone(),
        NAMESPACE,
        &cert_manager_api("Certificate", "certificates"),
    );
    format!(
        "Sonarr status: {:?}\nCertificate: {:?}",
        sonarrs.get(NAME).await.ok().and_then(|s| s.status),
        certs.get(DEPLOYMENT).await.ok().map(|c| c.data),
    )
}

#[tokio::test]
#[ignore = "requires E2E environment with cert-manager - run with: cargo test --test e2e -- --ignored"]
async fn test_tls_with_cert_manager() {
    let client = e2e_client().await;
    let params = PatchParams::apply("sonarr-e2e-test").force();

    let namespaces: Api<Namespace> = Api::all(client.clone());
    // A previous run may still be deleting the namespace
    wait_for("leftover namespace to be deleted", || async {
        let ns = namespaces.get_opt(NAMESPACE).await.ok()?;
        ns.is_none_or(|ns| ns.metadata.deletion_timestamp.is_none())
            .then_some(())
    })
    .await;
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

    let issuers: Api<DynamicObject> = Api::namespaced_with(
        client.clone(),
        NAMESPACE,
        &cert_manager_api("Issuer", "issuers"),
    );
    let issuer: DynamicObject = serde_json::from_value(json!({
        "apiVersion": "cert-manager.io/v1",
        "kind": "Issuer",
        "metadata": { "name": "selfsigned", "namespace": NAMESPACE },
        "spec": { "selfSigned": {} }
    }))
    .unwrap();
    issuers
        .patch("selfsigned", &params, &Patch::Apply(&issuer))
        .await
        .expect("Failed to create Issuer (is cert-manager installed?)");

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
                    "tls": {
                        "enabled": true,
                        "port": TLS_PORT,
                        "certManager": { "issuerRef": { "name": "selfsigned" } }
                    }
                }
            })),
        )
        .await
        .expect("Failed to create Sonarr");

    let ready = tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Ok(s) = sonarrs.get(NAME).await
                && condition(&s, "Ready").as_deref() == Some("True")
                && condition(&s, "TLSReady").as_deref() == Some("True")
            {
                return;
            }
            sleep(Duration::from_secs(3)).await;
        }
    })
    .await;
    if ready.is_err() {
        panic!(
            "Sonarr with TLS did not become ready\n{}",
            diagnostics(&client).await
        );
    }

    // HTTPS is served by Sonarr itself; plain HTTP keeps working for probes
    wait_for("HTTPS /ping to answer 200", || async {
        (proxy_get(&client, "https", TLS_PORT, "/ping").await == Some(200)).then_some(())
    })
    .await;
    assert_eq!(proxy_get(&client, "http", 8989, "/ping").await, Some(200));

    let services: Api<Service> = Api::namespaced(client.clone(), NAMESPACE);
    let https_port = services
        .get(SERVICE)
        .await
        .unwrap()
        .spec
        .unwrap()
        .ports
        .unwrap()
        .into_iter()
        .find(|p| p.name.as_deref() == Some("https"))
        .expect("Service should expose an https port");
    assert_eq!(https_port.port, TLS_PORT);

    // A reissued certificate rolls the pod (Sonarr only reads it at startup)
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), NAMESPACE);
    let first_hash = pod_hash(&deployments)
        .await
        .expect("pod template should carry the keystore hash");
    let secrets: Api<Secret> = Api::namespaced(client.clone(), NAMESPACE);
    secrets
        .delete(TLS_SECRET, &DeleteParams::default())
        .await
        .expect("Failed to delete TLS secret");
    let mut touch = 0;
    let second_hash = wait_for("pod template hash to change after reissue", || {
        touch += 1;
        let sonarrs = sonarrs.clone();
        let deployments = deployments.clone();
        let first_hash = first_hash.clone();
        async move {
            // Secrets are not watched; nudge a reconcile instead of waiting for the requeue
            let _ = sonarrs
                .patch(
                    NAME,
                    &PatchParams::default(),
                    &Patch::Merge(&json!({ "metadata": { "annotations": {
                        "e2e.devopsarr.io/reconcile": touch.to_string()
                    } } })),
                )
                .await;
            pod_hash(&deployments).await.filter(|h| *h != first_hash)
        }
    })
    .await;
    assert_ne!(first_hash, second_hash);

    // Disabling TLS removes the Certificate and the https port
    sonarrs
        .patch(
            NAME,
            &PatchParams::default(),
            &Patch::Merge(&json!({ "spec": { "tls": { "enabled": false } } })),
        )
        .await
        .expect("Failed to disable TLS");
    let certificates: Api<DynamicObject> = Api::namespaced_with(
        client.clone(),
        NAMESPACE,
        &cert_manager_api("Certificate", "certificates"),
    );
    wait_for("Certificate removal and http-only Service", || async {
        let cert_gone = certificates.get_opt(DEPLOYMENT).await.ok()?.is_none();
        let ports = services.get(SERVICE).await.ok()?.spec?.ports?;
        let condition_gone = sonarrs
            .get(NAME)
            .await
            .ok()
            .is_some_and(|s| condition(&s, "TLSReady").is_none());
        (cert_gone && ports.len() == 1 && condition_gone).then_some(())
    })
    .await;

    let _ = sonarrs.delete(NAME, &DeleteParams::default()).await;
    wait_for("Sonarr deletion", || async {
        sonarrs.get_opt(NAME).await.ok()?.is_none().then_some(())
    })
    .await;
    let _ = namespaces.delete(NAMESPACE, &DeleteParams::default()).await;
}
