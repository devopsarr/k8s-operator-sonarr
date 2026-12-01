//! In-pod TLS for Sonarr instances.
//!
//! Sonarr reads a PKCS#12 keystore (path + password from config.xml) at startup. The
//! keystore comes from an existing Secret or from a cert-manager Certificate managed
//! here. A hash of the keystore Secret goes into the pod template, so a renewed
//! certificate rolls the pod.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;

use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use kube::api::{Api, DeleteParams, DynamicObject, Patch, PatchParams, PostParams};
use kube::core::{ApiResource, GroupVersionKind};
use kube::{Client, ResourceExt};
use serde_json::json;
use tracing::{debug, info};

use crate::crds::sonarr::{CertManagerConfig, IssuerKind, TlsConfig};
use crate::crds::{SecretKeySelector, Sonarr};
use crate::error::{Error, Result};

/// Where config.xml points Sonarr for the keystore
pub const TLS_MOUNT_PATH: &str = "/tls";
const PASSWORD_KEY: &str = "password";

/// TLS settings resolved from the spec
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTls {
    pub port: i32,
    pub secret_name: String,
    pub keystore_key: String,
    pub password: SecretKeySelector,
}

impl ResolvedTls {
    pub fn cert_path(&self) -> String {
        format!("{TLS_MOUNT_PATH}/{}", self.keystore_key)
    }
}

/// TLS state after reconciling the certificate
#[derive(Debug, Clone)]
pub struct TlsState {
    pub tls: ResolvedTls,
    /// Hash of the keystore Secret contents; `None` while the Secret does not exist yet
    pub keystore_hash: Option<String>,
}

/// Resolve `spec.tls`; `None` when TLS is disabled
pub fn resolve(instance: &Sonarr) -> Result<Option<ResolvedTls>> {
    let Some(tls) = instance.spec.tls.as_ref().filter(|t| t.enabled) else {
        return Ok(None);
    };
    validate(tls, instance.container_port())?;

    let resolved = match (&tls.secret_ref, &tls.cert_manager) {
        (Some(secret), None) => ResolvedTls {
            port: tls.port,
            secret_name: secret.name.clone(),
            keystore_key: secret.key.clone(),
            password: secret.password_secret_ref.clone(),
        },
        (None, Some(_)) => ResolvedTls {
            port: tls.port,
            secret_name: instance.tls_secret_name(),
            keystore_key: "keystore.p12".to_string(),
            password: SecretKeySelector {
                name: instance.tls_password_secret_name(),
                key: PASSWORD_KEY.to_string(),
            },
        },
        _ => unreachable!("validated above"),
    };
    Ok(Some(resolved))
}

fn validate(tls: &TlsConfig, container_port: i32) -> Result<()> {
    match (&tls.secret_ref, &tls.cert_manager) {
        (Some(_), Some(_)) => {
            return Err(Error::InvalidConfiguration(
                "spec.tls: secretRef and certManager are mutually exclusive".to_string(),
            ));
        }
        (None, None) => {
            return Err(Error::InvalidConfiguration(
                "spec.tls: enabled TLS requires secretRef or certManager".to_string(),
            ));
        }
        _ => {}
    }
    if tls.port == container_port {
        return Err(Error::InvalidConfiguration(format!(
            "spec.tls.port {} must differ from the HTTP container port",
            tls.port
        )));
    }
    Ok(())
}

fn certificate_api_resource() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("cert-manager.io", "v1", "Certificate"),
        "certificates",
    )
}

/// Certificate name for an instance (same as its Deployment)
pub fn certificate_name(instance: &Sonarr) -> String {
    instance.deployment_name()
}

/// In-cluster DNS names of the instance's Service
pub fn default_dns_names(instance: &Sonarr, namespace: &str) -> Vec<String> {
    let svc = instance.service_name();
    vec![
        svc.clone(),
        format!("{svc}.{namespace}"),
        format!("{svc}.{namespace}.svc"),
        format!("{svc}.{namespace}.svc.cluster.local"),
    ]
}

/// Build the cert-manager Certificate for an instance
pub fn build_certificate(
    instance: &Sonarr,
    namespace: &str,
    config: &CertManagerConfig,
    owner_ref: &OwnerReference,
    labels: &BTreeMap<String, String>,
) -> serde_json::Value {
    let dns_names = if config.dns_names.is_empty() {
        default_dns_names(instance, namespace)
    } else {
        config.dns_names.clone()
    };
    let kind = match config.issuer_ref.kind {
        IssuerKind::Issuer => "Issuer",
        IssuerKind::ClusterIssuer => "ClusterIssuer",
    };

    let mut spec = json!({
        "secretName": instance.tls_secret_name(),
        "dnsNames": dns_names,
        "issuerRef": {
            "name": config.issuer_ref.name,
            "kind": kind,
            "group": config.issuer_ref.group,
        },
        "keystores": {
            "pkcs12": {
                "create": true,
                "passwordSecretRef": {
                    "name": instance.tls_password_secret_name(),
                    "key": PASSWORD_KEY,
                },
                // AES-based PKCS#12 (cert-manager >= 1.14) instead of the legacy RC2 default
                "profile": "Modern2023",
            }
        },
    });
    if let Some(ref duration) = config.duration {
        spec["duration"] = json!(duration);
    }
    if let Some(ref renew_before) = config.renew_before {
        spec["renewBefore"] = json!(renew_before);
    }

    json!({
        "apiVersion": "cert-manager.io/v1",
        "kind": "Certificate",
        "metadata": {
            "name": certificate_name(instance),
            "namespace": namespace,
            "labels": labels,
            "ownerReferences": [owner_ref],
        },
        "spec": spec,
    })
}

/// Stable hash of a Secret's data, used to roll the pod when the keystore changes
pub fn hash_secret_data(secret: &Secret) -> String {
    let mut hasher = DefaultHasher::new();
    if let Some(ref data) = secret.data {
        for (key, value) in data {
            key.hash(&mut hasher);
            value.0.hash(&mut hasher);
        }
    }
    format!("{:016x}", hasher.finish())
}

fn random_password() -> Result<String> {
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| Error::InvalidConfiguration(format!("cannot generate password: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

async fn ensure_password_secret(
    client: &Client,
    namespace: &str,
    instance: &Sonarr,
    owner_ref: &OwnerReference,
    labels: &BTreeMap<String, String>,
) -> Result<()> {
    let name = instance.tls_password_secret_name();
    let secrets: Api<Secret> = Api::namespaced(client.clone(), namespace);
    if secrets.get_opt(&name).await?.is_some() {
        return Ok(());
    }

    info!("Creating TLS keystore password secret: {}", name);
    let secret = Secret {
        metadata: ObjectMeta {
            name: Some(name),
            namespace: Some(namespace.to_string()),
            labels: Some(labels.clone()),
            owner_references: Some(vec![owner_ref.clone()]),
            ..Default::default()
        },
        string_data: Some(BTreeMap::from([(
            PASSWORD_KEY.to_string(),
            random_password()?,
        )])),
        ..Default::default()
    };
    secrets.create(&PostParams::default(), &secret).await?;
    Ok(())
}

fn not_found(e: &kube::Error) -> bool {
    matches!(e, kube::Error::Api(status) if status.is_not_found())
}

/// Reconcile the TLS certificate; returns `None` when TLS is disabled
pub async fn reconcile(
    client: &Client,
    namespace: &str,
    instance: &Sonarr,
    owner_ref: &OwnerReference,
    labels: &BTreeMap<String, String>,
) -> Result<Option<TlsState>> {
    let resolved = resolve(instance)?;
    let cert_manager = instance
        .spec
        .tls
        .as_ref()
        .filter(|t| t.enabled)
        .and_then(|t| t.cert_manager.as_ref());

    let certificates: Api<DynamicObject> =
        Api::namespaced_with(client.clone(), namespace, &certificate_api_resource());

    match cert_manager {
        Some(config) => {
            ensure_password_secret(client, namespace, instance, owner_ref, labels).await?;
            let certificate: DynamicObject = serde_json::from_value(build_certificate(
                instance, namespace, config, owner_ref, labels,
            ))?;
            certificates
                .patch(
                    &certificate.name_any(),
                    &PatchParams::apply("sonarr-operator").force(),
                    &Patch::Apply(&certificate),
                )
                .await
                .map_err(|e| {
                    if not_found(&e) {
                        Error::InvalidConfiguration(
                            "spec.tls.certManager requires cert-manager (Certificate API not found)"
                                .to_string(),
                        )
                    } else {
                        Error::KubeError(e)
                    }
                })?;
        }
        None => {
            // Remove a Certificate created while certManager was configured. Absent
            // cert-manager or Certificate both show up as 404.
            match certificates
                .delete(&certificate_name(instance), &DeleteParams::default())
                .await
            {
                Ok(_) => info!("Deleted Certificate {}", certificate_name(instance)),
                Err(e) if not_found(&e) => {}
                Err(e) => debug!("Could not delete Certificate: {e}"),
            }
        }
    }

    let Some(tls) = resolved else {
        return Ok(None);
    };
    let secrets: Api<Secret> = Api::namespaced(client.clone(), namespace);
    let keystore_hash = secrets
        .get_opt(&tls.secret_name)
        .await?
        .filter(|s| {
            s.data
                .as_ref()
                .is_some_and(|d| d.contains_key(&tls.keystore_key))
        })
        .map(|s| hash_secret_data(&s));

    Ok(Some(TlsState { tls, keystore_hash }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crds::SonarrSpec;
    use crate::crds::sonarr::{IssuerRef, TlsSecretRef};

    fn instance(tls: Option<TlsConfig>) -> Sonarr {
        let mut sonarr = Sonarr::new(
            "media",
            SonarrSpec {
                tls,
                ..Default::default()
            },
        );
        sonarr.metadata.namespace = Some("apps".to_string());
        sonarr
    }

    fn issuer() -> CertManagerConfig {
        CertManagerConfig {
            issuer_ref: IssuerRef {
                name: "ca".to_string(),
                kind: IssuerKind::ClusterIssuer,
                group: "cert-manager.io".to_string(),
            },
            dns_names: vec![],
            duration: None,
            renew_before: Some("360h".to_string()),
        }
    }

    fn secret_ref() -> TlsSecretRef {
        TlsSecretRef {
            name: "my-tls".to_string(),
            key: "keystore.p12".to_string(),
            password_secret_ref: SecretKeySelector {
                name: "my-tls-pass".to_string(),
                key: "pw".to_string(),
            },
        }
    }

    fn tls(secret: Option<TlsSecretRef>, cm: Option<CertManagerConfig>) -> TlsConfig {
        TlsConfig {
            enabled: true,
            port: 9898,
            secret_ref: secret,
            cert_manager: cm,
        }
    }

    #[test]
    fn disabled_or_absent_resolves_to_none() {
        assert_eq!(resolve(&instance(None)).unwrap(), None);
        let mut off = tls(None, None);
        off.enabled = false;
        assert_eq!(resolve(&instance(Some(off))).unwrap(), None);
    }

    #[test]
    fn resolves_secret_ref() {
        let r = resolve(&instance(Some(tls(Some(secret_ref()), None))))
            .unwrap()
            .unwrap();
        assert_eq!(r.secret_name, "my-tls");
        assert_eq!(r.cert_path(), "/tls/keystore.p12");
        assert_eq!(r.password.name, "my-tls-pass");
        assert_eq!(r.password.key, "pw");
    }

    #[test]
    fn resolves_cert_manager_to_operator_secrets() {
        let r = resolve(&instance(Some(tls(None, Some(issuer())))))
            .unwrap()
            .unwrap();
        assert_eq!(r.secret_name, "media-sonarr-tls");
        assert_eq!(r.password.name, "media-sonarr-tls-password");
        assert_eq!(r.password.key, "password");
    }

    #[test]
    fn rejects_invalid_sources_and_port_clash() {
        assert!(resolve(&instance(Some(tls(None, None)))).is_err());
        assert!(resolve(&instance(Some(tls(Some(secret_ref()), Some(issuer()))))).is_err());
        let mut clash = tls(Some(secret_ref()), None);
        clash.port = 8989;
        assert!(resolve(&instance(Some(clash))).is_err());
    }

    #[test]
    fn builds_certificate_with_pkcs12_keystore() {
        let sonarr = instance(Some(tls(None, Some(issuer()))));
        let owner = OwnerReference {
            api_version: "devopsarr.io/v1alpha1".to_string(),
            kind: "Sonarr".to_string(),
            name: "media".to_string(),
            uid: "uid".to_string(),
            ..Default::default()
        };
        let cert = build_certificate(&sonarr, "apps", &issuer(), &owner, &BTreeMap::new());

        assert_eq!(cert["metadata"]["name"], "media-sonarr");
        assert_eq!(cert["metadata"]["ownerReferences"][0]["uid"], "uid");
        assert_eq!(cert["spec"]["secretName"], "media-sonarr-tls");
        assert_eq!(cert["spec"]["issuerRef"]["kind"], "ClusterIssuer");
        assert_eq!(cert["spec"]["renewBefore"], "360h");
        assert!(cert["spec"].get("duration").is_none());
        assert_eq!(
            cert["spec"]["dnsNames"][3],
            "media-sonarr.apps.svc.cluster.local"
        );
        let pkcs12 = &cert["spec"]["keystores"]["pkcs12"];
        assert_eq!(pkcs12["create"], true);
        assert_eq!(
            pkcs12["passwordSecretRef"]["name"],
            "media-sonarr-tls-password"
        );
    }

    #[test]
    fn custom_dns_names_replace_defaults() {
        let mut cm = issuer();
        cm.dns_names = vec!["sonarr.example.com".to_string()];
        let sonarr = instance(Some(tls(None, Some(cm.clone()))));
        let cert = build_certificate(
            &sonarr,
            "apps",
            &cm,
            &OwnerReference::default(),
            &BTreeMap::new(),
        );
        assert_eq!(cert["spec"]["dnsNames"], json!(["sonarr.example.com"]));
    }

    #[test]
    fn secret_hash_changes_with_data() {
        use k8s_openapi::ByteString;
        let secret = |v: &[u8]| Secret {
            data: Some(BTreeMap::from([(
                "keystore.p12".to_string(),
                ByteString(v.to_vec()),
            )])),
            ..Default::default()
        };
        assert_eq!(
            hash_secret_data(&secret(b"a")),
            hash_secret_data(&secret(b"a"))
        );
        assert_ne!(
            hash_secret_data(&secret(b"a")),
            hash_secret_data(&secret(b"b"))
        );
    }
}
