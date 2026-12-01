//! E2E tests for SonarrDownloadClient against a real NZBGet instance
//!
//! Sonarr tests the connection when a download client is saved, so a Ready client
//! proves that the configured fields, including the password read from a Secret,
//! reached Sonarr. NZBGet uses plain HTTP basic auth with no IP whitelist, so the
//! test does not depend on image or network specifics.

use crate::common::*;
use k8s_openapi::api::apps::v1::{Deployment, DeploymentSpec};
use k8s_openapi::api::core::v1::{
    Container, ContainerPort, EnvVar, Pod, PodSpec, PodTemplateSpec, Probe, Secret, Service,
    ServicePort, ServiceSpec, TCPSocketAction,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{Api, DeleteParams, ListParams, LogParams, Patch, PatchParams};
use sonarr_operator::crds::download_client::{DownloadClientConfig, DownloadClientType};
use sonarr_operator::crds::*;
use std::collections::BTreeMap;
use std::time::Duration;

const CLIENT: &str = "nzbget";
const CLIENT_PORT: i32 = 6789;
const CLIENT_USER: &str = "e2e";
const CLIENT_PASSWORD: &str = "e2e-nzbget-pass";

async fn deploy_nzbget(client: &kube::Client) {
    let labels = BTreeMap::from([("app".to_string(), CLIENT.to_string())]);
    let env = |name: &str, value: &str| EnvVar {
        name: name.to_string(),
        value: Some(value.to_string()),
        ..Default::default()
    };
    let deployment = Deployment {
        metadata: ObjectMeta {
            name: Some(CLIENT.to_string()),
            namespace: Some(E2E_NAMESPACE.to_string()),
            ..Default::default()
        },
        spec: Some(DeploymentSpec {
            replicas: Some(1),
            selector: LabelSelector {
                match_labels: Some(labels.clone()),
                ..Default::default()
            },
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels.clone()),
                    ..Default::default()
                }),
                spec: Some(PodSpec {
                    containers: vec![Container {
                        name: CLIENT.to_string(),
                        image: Some("lscr.io/linuxserver/nzbget:latest".to_string()),
                        env: Some(vec![
                            env("NZBGET_USER", CLIENT_USER),
                            env("NZBGET_PASS", CLIENT_PASSWORD),
                        ]),
                        ports: Some(vec![ContainerPort {
                            container_port: CLIENT_PORT,
                            ..Default::default()
                        }]),
                        // The daemon starts listening a few seconds after the container
                        readiness_probe: Some(Probe {
                            tcp_socket: Some(TCPSocketAction {
                                port: IntOrString::Int(CLIENT_PORT),
                                ..Default::default()
                            }),
                            period_seconds: Some(2),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                }),
            },
            ..Default::default()
        }),
        ..Default::default()
    };
    let service = Service {
        metadata: ObjectMeta {
            name: Some(CLIENT.to_string()),
            namespace: Some(E2E_NAMESPACE.to_string()),
            ..Default::default()
        },
        spec: Some(ServiceSpec {
            // Headless: the DNS name resolves straight to the ready pod, so Sonarr does not
            // depend on kube-proxy programming a new ClusterIP
            cluster_ip: Some("None".to_string()),
            selector: Some(labels),
            ports: Some(vec![ServicePort {
                port: CLIENT_PORT,
                ..Default::default()
            }]),
            ..Default::default()
        }),
        ..Default::default()
    };

    let params = PatchParams::apply("sonarr-e2e-test").force();
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    deployments
        .patch(CLIENT, &params, &Patch::Apply(&deployment))
        .await
        .expect("Failed to deploy NZBGet");
    let services: Api<Service> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    services
        .patch(CLIENT, &params, &Patch::Apply(&service))
        .await
        .expect("Failed to create NZBGet service");

    // Pod readiness alone is not enough: wait until the RPC endpoint answers through the
    // Service (NZBGet replies 401 to unauthenticated requests)
    let mut last = String::new();
    let reachable = tokio::time::timeout(Duration::from_secs(240), async {
        loop {
            match nzbget_rpc_status(client).await {
                Ok(401) => return,
                Ok(code) => last = format!("HTTP {code}"),
                Err(e) => last = e.to_string(),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await;
    if reachable.is_err() {
        panic!(
            "NZBGet RPC not reachable through its Service (last: {last})\n{}",
            nzbget_diagnostics(client).await
        );
    }
}

async fn nzbget_rpc_status(client: &kube::Client) -> Result<u16, kube::Error> {
    let request = http::Request::get(format!(
        "/api/v1/namespaces/{E2E_NAMESPACE}/services/{CLIENT}:{CLIENT_PORT}/proxy/jsonrpc/version"
    ))
    .body(kube::client::Body::from(Vec::new()))
    .expect("valid request");
    Ok(client.send(request).await?.status().as_u16())
}

async fn nzbget_diagnostics(client: &kube::Client) -> String {
    let pods: Api<Pod> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    let mut out = String::new();
    let list = pods
        .list(&ListParams::default().labels(&format!("app={CLIENT}")))
        .await;
    for pod in list.map(|l| l.items).unwrap_or_default() {
        let name = pod.metadata.name.clone().unwrap_or_default();
        out.push_str(&format!("pod {name} status: {:?}\n", pod.status));
        let logs = pods
            .logs(
                &name,
                &LogParams {
                    tail_lines: Some(50),
                    ..Default::default()
                },
            )
            .await
            .unwrap_or_else(|e| format!("<no logs: {e}>"));
        out.push_str(&format!("pod {name} logs:\n{logs}\n"));
    }
    out
}

async fn remove_nzbget(client: &kube::Client) {
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    let _ = deployments.delete(CLIENT, &DeleteParams::default()).await;
    let services: Api<Service> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    let _ = services.delete(CLIENT, &DeleteParams::default()).await;
}

/// Unlike `wait_for_ready`, keep waiting through error conditions: Sonarr's connection
/// test can fail while NZBGet is still starting, and the operator retries.
async fn wait_until_ready(client: &kube::Client, name: &str) -> Result<(), String> {
    let api: Api<SonarrDownloadClient> = Api::namespaced(client.clone(), E2E_NAMESPACE);
    let mut last_error = None;
    let result = tokio::time::timeout(E2E_TIMEOUT, async {
        loop {
            if let Ok(dc) = api.get(name).await {
                if dc.is_ready() {
                    return;
                }
                last_error = dc.get_error_message();
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await;
    result.map_err(|_| format!("timed out, last error: {last_error:?}"))
}

#[tokio::test]
#[ignore = "requires E2E environment - run with: cargo test --test e2e -- --ignored"]
async fn test_download_client_with_password_secret() {
    let mut ctx = TestContext::new()
        .await
        .expect("Failed to create test context");
    setup_e2e_namespace(&ctx.client)
        .await
        .expect("Failed to setup namespace");
    deploy_nzbget(&ctx.client).await;

    let secret_name = unique_name("e2e-nzbget-auth");
    let secrets: Api<Secret> = Api::namespaced(ctx.client.clone(), E2E_NAMESPACE);
    let secret = Secret {
        metadata: ObjectMeta {
            name: Some(secret_name.clone()),
            namespace: Some(E2E_NAMESPACE.to_string()),
            ..Default::default()
        },
        string_data: Some(BTreeMap::from([(
            "password".to_string(),
            CLIENT_PASSWORD.to_string(),
        )])),
        ..Default::default()
    };
    secrets
        .patch(
            &secret_name,
            &PatchParams::apply("sonarr-e2e-test").force(),
            &Patch::Apply(&secret),
        )
        .await
        .expect("Failed to create password secret");

    let host = format!("{CLIENT}.{E2E_NAMESPACE}.svc.cluster.local");
    let dc_name = unique_name("e2e-nzbget");
    ctx.register_cleanup("SonarrDownloadClient", E2E_NAMESPACE, &dc_name);
    let dc = SonarrDownloadClient {
        metadata: ObjectMeta {
            name: Some(dc_name.clone()),
            namespace: Some(E2E_NAMESPACE.to_string()),
            ..Default::default()
        },
        spec: SonarrDownloadClientSpec {
            sonarr_instance_ref: SonarrInstanceRef {
                name: "sonarr".to_string(),
                namespace: Some("default".to_string()),
            },
            name: dc_name.clone(),
            enable: true,
            download_client_type: DownloadClientType::NzbGet,
            priority: 1,
            remove_completed_downloads: true,
            remove_failed_downloads: true,
            tags: vec![],
            config: DownloadClientConfig {
                host: Some(host.clone()),
                port: Some(CLIENT_PORT),
                username: Some(CLIENT_USER.to_string()),
                password_secret_ref: Some(SecretKeySelector {
                    name: secret_name.clone(),
                    key: "password".to_string(),
                }),
                tv_category: Some("Series".to_string()),
                ..Default::default()
            },
        },
        status: None,
    };
    apply_resource(&ctx.client, &dc)
        .await
        .expect("Failed to create download client");

    let ready = wait_until_ready(&ctx.client, &dc_name).await;

    let found = ctx
        .sonarr
        .find_download_client_by_name(&dc_name)
        .await
        .expect("Failed to list download clients");

    ctx.cleanup().await;
    let _ = secrets.delete(&secret_name, &DeleteParams::default()).await;
    remove_nzbget(&ctx.client).await;

    ready.expect("Download client did not become ready");
    let found = found.expect("Download client not found in Sonarr");
    assert_eq!(found.implementation, "Nzbget");
    assert_eq!(found.field("host"), Some(&serde_json::json!(host)));
    assert_eq!(found.field("port"), Some(&serde_json::json!(CLIENT_PORT)));
    assert_eq!(
        found.field("username"),
        Some(&serde_json::json!(CLIENT_USER))
    );
    assert_eq!(
        found.field("tvCategory"),
        Some(&serde_json::json!("Series"))
    );
}
