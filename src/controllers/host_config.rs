//! Applies `Sonarr.spec.config` host settings through the Sonarr host config API.
//!
//! Sonarr's PUT replaces the whole resource and rewrites config.xml, so the desired
//! resource starts from the current one, only overrides fields set in the spec, and is
//! only sent when it differs.

use k8s_openapi::api::core::v1::Secret;
use kube::{Api, Client};
use sonarr::apis::configuration::Configuration;
use sonarr::apis::host_config_api;
use sonarr::models::{
    AuthenticationRequiredType, AuthenticationType, CertificateValidationType, HostConfigResource,
    ProxyType as ApiProxyType, UpdateMechanism as ApiUpdateMechanism,
};

use crate::crds::SecretKeySelector;
use crate::crds::sonarr::{
    CertificateValidation, HostConfigStatus, ProxyType, SonarrConfig, UpdateMechanism,
};
use crate::error::{Error, Result};

/// A secret value together with the resourceVersion it was read at
pub struct SecretValue {
    pub value: String,
    pub resource_version: Option<String>,
}

#[derive(Default)]
pub struct ResolvedSecrets {
    pub password: Option<SecretValue>,
    pub proxy_password: Option<String>,
}

/// True when `config` sets anything that is applied through the host config API
pub fn has_api_settings(config: &SonarrConfig) -> bool {
    config.log_level.is_some()
        || config.instance_name.is_some()
        || config.authentication_method.is_some()
        || config.authentication_required.is_some()
        || config.analytics_enabled.is_some()
        || config.username.is_some()
        || config.password_secret_ref.is_some()
        || config.allowed_hosts.is_some()
        || config.trusted_networks.is_some()
        || config.trust_cgnat_ip_addresses.is_some()
        || config.console_log_level.is_some()
        || config.log_size_limit.is_some()
        || config.application_url.is_some()
        || config.certificate_validation.is_some()
        || config.proxy.is_some()
        || config.backup.is_some()
        || config.updates.is_some()
}

fn parse_auth_method(value: &str) -> Result<AuthenticationType> {
    match value.to_ascii_lowercase().as_str() {
        "none" => Ok(AuthenticationType::None),
        "basic" => Ok(AuthenticationType::Basic),
        "forms" => Ok(AuthenticationType::Forms),
        "external" => Ok(AuthenticationType::External),
        _ => Err(Error::InvalidConfiguration(format!(
            "unknown authenticationMethod '{value}' (expected None, Basic, Forms or External)"
        ))),
    }
}

fn auth_required(required: bool) -> AuthenticationRequiredType {
    if required {
        AuthenticationRequiredType::Enabled
    } else {
        AuthenticationRequiredType::DisabledForLocalAddresses
    }
}

fn certificate_validation(value: CertificateValidation) -> CertificateValidationType {
    match value {
        CertificateValidation::Enabled => CertificateValidationType::Enabled,
        CertificateValidation::DisabledForLocalAddresses => {
            CertificateValidationType::DisabledForLocalAddresses
        }
        CertificateValidation::Disabled => CertificateValidationType::Disabled,
    }
}

fn proxy_type(value: ProxyType) -> ApiProxyType {
    match value {
        ProxyType::Http => ApiProxyType::Http,
        ProxyType::Socks4 => ApiProxyType::Socks4,
        ProxyType::Socks5 => ApiProxyType::Socks5,
    }
}

fn update_mechanism(value: UpdateMechanism) -> ApiUpdateMechanism {
    match value {
        UpdateMechanism::BuiltIn => ApiUpdateMechanism::BuiltIn,
        UpdateMechanism::Script => ApiUpdateMechanism::Script,
        UpdateMechanism::External => ApiUpdateMechanism::External,
        UpdateMechanism::Apt => ApiUpdateMechanism::Apt,
        UpdateMechanism::Docker => ApiUpdateMechanism::Docker,
    }
}

fn set_str(target: &mut Option<Option<String>>, value: &Option<String>) {
    if let Some(v) = value {
        *target = Some(Some(v.clone()));
    }
}

/// Join list values with the separator Sonarr stores them with
fn set_list(target: &mut Option<Option<String>>, value: &Option<Vec<String>>, sep: &str) {
    if let Some(items) = value {
        let joined = items
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(sep);
        *target = Some(Some(joined));
    }
}

/// Build the host config to send to Sonarr. Returns the desired resource and the
/// password Secret version it was built with.
pub fn build_desired(
    existing: &HostConfigResource,
    config: &SonarrConfig,
    secrets: &ResolvedSecrets,
    applied: &HostConfigStatus,
) -> Result<(HostConfigResource, Option<String>)> {
    let mut desired = existing.clone();

    set_str(&mut desired.instance_name, &config.instance_name);
    set_str(&mut desired.log_level, &config.log_level);
    set_str(&mut desired.console_log_level, &config.console_log_level);
    set_str(&mut desired.application_url, &config.application_url);
    if let Some(ref method) = config.authentication_method {
        desired.authentication_method = Some(parse_auth_method(method)?);
    }
    if let Some(required) = config.authentication_required {
        desired.authentication_required = Some(auth_required(required));
    }
    if let Some(analytics) = config.analytics_enabled {
        desired.analytics_enabled = Some(analytics);
    }
    // Sonarr normalizes trusted networks to "a, b" and stores allowed hosts as sent
    set_list(&mut desired.allowed_hosts, &config.allowed_hosts, ",");
    set_list(
        &mut desired.trusted_networks,
        &config.trusted_networks,
        ", ",
    );
    if let Some(limit) = config.log_size_limit {
        desired.log_size_limit = Some(limit);
    }
    if let Some(validation) = config.certificate_validation {
        desired.certificate_validation = Some(certificate_validation(validation));
    }
    // Not returned by GET, so fall back to the last value the operator applied
    desired.trust_cgnat_ip_addresses = config
        .trust_cgnat_ip_addresses
        .or(applied.trust_cgnat_ip_addresses);

    if let Some(ref proxy) = config.proxy {
        desired.proxy_enabled = Some(proxy.enabled);
        if let Some(t) = proxy.proxy_type {
            desired.proxy_type = Some(proxy_type(t));
        }
        set_str(&mut desired.proxy_hostname, &proxy.hostname);
        if let Some(port) = proxy.port {
            desired.proxy_port = Some(port);
        }
        set_str(&mut desired.proxy_username, &proxy.username);
        set_str(&mut desired.proxy_password, &secrets.proxy_password);
        set_list(&mut desired.proxy_bypass_filter, &proxy.bypass_filter, ",");
        if let Some(bypass) = proxy.bypass_local_addresses {
            desired.proxy_bypass_local_addresses = Some(bypass);
        }
    }

    if let Some(ref backup) = config.backup {
        set_str(&mut desired.backup_folder, &backup.folder);
        if let Some(interval) = backup.interval {
            desired.backup_interval = Some(interval);
        }
        if let Some(retention) = backup.retention {
            desired.backup_retention = Some(retention);
        }
    }

    if let Some(ref updates) = config.updates {
        set_str(&mut desired.branch, &updates.branch);
        if let Some(automatic) = updates.automatic {
            desired.update_automatically = Some(automatic);
        }
        if let Some(mechanism) = updates.mechanism {
            desired.update_mechanism = Some(update_mechanism(mechanism));
        }
        set_str(&mut desired.update_script_path, &updates.script_path);
    }

    set_str(&mut desired.username, &config.username);
    let mut password_version = applied.password_secret_version.clone();
    if let Some(ref password) = secrets.password {
        let has_user = existing
            .username
            .as_ref()
            .and_then(|u| u.as_deref())
            .is_some_and(|u| !u.is_empty());
        // GET returns the stored hash, and sending it back leaves the password untouched.
        // Sending the plain value makes Sonarr re-hash it, so only do that when the Secret
        // changed or no user exists yet.
        if !has_user || password.resource_version != applied.password_secret_version {
            desired.password = Some(Some(password.value.clone()));
            desired.password_confirmation = Some(Some(password.value.clone()));
            password_version = password.resource_version.clone();
        }
    }

    Ok((desired, password_version))
}

/// Whether `desired` must be sent to Sonarr
pub fn needs_update(
    existing: &HostConfigResource,
    desired: &HostConfigResource,
    applied: &HostConfigStatus,
) -> bool {
    let mut comparable = desired.clone();
    comparable.trust_cgnat_ip_addresses = existing.trust_cgnat_ip_addresses;
    comparable != *existing || desired.trust_cgnat_ip_addresses != applied.trust_cgnat_ip_addresses
}

async fn read_secret(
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

/// Apply the host settings from `config`. Returns the status to record and whether
/// Sonarr was updated.
pub async fn sync(
    client: &Client,
    namespace: &str,
    sonarr: &Configuration,
    config: &SonarrConfig,
    applied: &HostConfigStatus,
) -> Result<(HostConfigStatus, bool)> {
    let mut secrets = ResolvedSecrets::default();
    if let Some(ref selector) = config.password_secret_ref {
        secrets.password = Some(read_secret(client, namespace, selector).await?);
    }
    if let Some(selector) = config
        .proxy
        .as_ref()
        .and_then(|p| p.password_secret_ref.as_ref())
    {
        secrets.proxy_password = Some(read_secret(client, namespace, selector).await?.value);
    }

    let existing = host_config_api::get_host_config(sonarr).await?;
    let (desired, password_secret_version) = build_desired(&existing, config, &secrets, applied)?;

    let status = HostConfigStatus {
        password_secret_version,
        trust_cgnat_ip_addresses: desired.trust_cgnat_ip_addresses,
    };

    if !needs_update(&existing, &desired, applied) {
        return Ok((status, false));
    }

    let id = existing.id.unwrap_or(1).to_string();
    host_config_api::update_host_config(sonarr, &id, Some(desired)).await?;
    Ok((status, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crds::sonarr::{BackupConfig, ProxyConfig};

    fn existing() -> HostConfigResource {
        HostConfigResource {
            id: Some(1),
            api_key: Some(Some("operator-key".into())),
            port: Some(8989),
            bind_address: Some(Some("*".into())),
            url_base: Some(Some("".into())),
            authentication_method: Some(AuthenticationType::Forms),
            authentication_required: Some(AuthenticationRequiredType::Enabled),
            allowed_hosts: Some(Some("".into())),
            trusted_networks: Some(Some("".into())),
            username: Some(Some("admin".into())),
            password: Some(Some("stored-hash".into())),
            password_confirmation: Some(Some("".into())),
            log_size_limit: Some(1),
            backup_retention: Some(28),
            proxy_enabled: Some(false),
            ..HostConfigResource::new()
        }
    }

    fn password(rv: &str) -> ResolvedSecrets {
        ResolvedSecrets {
            password: Some(SecretValue {
                value: "s3cret".into(),
                resource_version: Some(rv.into()),
            }),
            proxy_password: None,
        }
    }

    #[test]
    fn unset_fields_keep_existing_values() {
        let config = SonarrConfig {
            log_size_limit: Some(5),
            ..Default::default()
        };
        let (desired, _) = build_desired(
            &existing(),
            &config,
            &ResolvedSecrets::default(),
            &HostConfigStatus::default(),
        )
        .unwrap();
        assert_eq!(desired.log_size_limit, Some(5));
        assert_eq!(desired.api_key, existing().api_key);
        assert_eq!(desired.port, Some(8989));
        assert_eq!(desired.backup_retention, Some(28));
        assert!(needs_update(
            &existing(),
            &desired,
            &HostConfigStatus::default()
        ));
    }

    #[test]
    fn no_update_when_already_in_sync() {
        let config = SonarrConfig {
            trusted_networks: Some(vec!["10.0.0.0/8".into(), " 192.168.0.0/16 ".into()]),
            ..Default::default()
        };
        let mut current = existing();
        current.trusted_networks = Some(Some("10.0.0.0/8, 192.168.0.0/16".into()));
        let (desired, _) = build_desired(
            &current,
            &config,
            &ResolvedSecrets::default(),
            &HostConfigStatus::default(),
        )
        .unwrap();
        assert!(!needs_update(
            &current,
            &desired,
            &HostConfigStatus::default()
        ));
    }

    #[test]
    fn password_sent_only_when_secret_changes() {
        let config = SonarrConfig {
            password_secret_ref: Some(SecretKeySelector {
                name: "auth".into(),
                key: "password".into(),
            }),
            ..Default::default()
        };
        let applied = HostConfigStatus {
            password_secret_version: Some("1".into()),
            ..Default::default()
        };

        let (unchanged, version) =
            build_desired(&existing(), &config, &password("1"), &applied).unwrap();
        assert_eq!(unchanged.password, existing().password);
        assert_eq!(version.as_deref(), Some("1"));
        assert!(!needs_update(&existing(), &unchanged, &applied));

        let (rotated, version) =
            build_desired(&existing(), &config, &password("2"), &applied).unwrap();
        assert_eq!(rotated.password, Some(Some("s3cret".into())));
        assert_eq!(rotated.password_confirmation, Some(Some("s3cret".into())));
        assert_eq!(version.as_deref(), Some("2"));
    }

    #[test]
    fn password_sent_when_no_user_exists() {
        let config = SonarrConfig {
            username: Some("admin".into()),
            ..Default::default()
        };
        let mut current = existing();
        current.username = Some(Some("".into()));
        current.password = Some(Some("".into()));
        let applied = HostConfigStatus {
            password_secret_version: Some("1".into()),
            ..Default::default()
        };
        let (desired, _) = build_desired(&current, &config, &password("1"), &applied).unwrap();
        assert_eq!(desired.username, Some(Some("admin".into())));
        assert_eq!(desired.password, Some(Some("s3cret".into())));
    }

    #[test]
    fn trust_cgnat_tracked_through_status() {
        let config = SonarrConfig {
            trust_cgnat_ip_addresses: Some(true),
            ..Default::default()
        };
        let none = HostConfigStatus::default();
        let (desired, _) =
            build_desired(&existing(), &config, &ResolvedSecrets::default(), &none).unwrap();
        assert!(needs_update(&existing(), &desired, &none));

        let applied = HostConfigStatus {
            trust_cgnat_ip_addresses: Some(true),
            ..Default::default()
        };
        assert!(!needs_update(&existing(), &desired, &applied));
    }

    #[test]
    fn maps_auth_proxy_and_backup() {
        let config = SonarrConfig {
            authentication_method: Some("forms".into()),
            authentication_required: Some(false),
            allowed_hosts: Some(vec!["sonarr.example.com".into(), "*.lan".into()]),
            proxy: Some(ProxyConfig {
                enabled: true,
                proxy_type: Some(ProxyType::Socks5),
                hostname: Some("proxy".into()),
                port: Some(1080),
                username: None,
                password_secret_ref: None,
                bypass_filter: Some(vec!["*.local".into(), "10.0.0.1".into()]),
                bypass_local_addresses: Some(true),
            }),
            backup: Some(BackupConfig {
                folder: None,
                interval: Some(3),
                retention: Some(14),
            }),
            ..Default::default()
        };
        let secrets = ResolvedSecrets {
            password: None,
            proxy_password: Some("proxy-pass".into()),
        };
        let (d, _) =
            build_desired(&existing(), &config, &secrets, &HostConfigStatus::default()).unwrap();
        assert_eq!(d.authentication_method, Some(AuthenticationType::Forms));
        assert_eq!(
            d.authentication_required,
            Some(AuthenticationRequiredType::DisabledForLocalAddresses)
        );
        assert_eq!(
            d.allowed_hosts,
            Some(Some("sonarr.example.com,*.lan".into()))
        );
        assert_eq!(d.proxy_enabled, Some(true));
        assert_eq!(d.proxy_type, Some(ApiProxyType::Socks5));
        assert_eq!(d.proxy_port, Some(1080));
        assert_eq!(d.proxy_password, Some(Some("proxy-pass".into())));
        assert_eq!(d.proxy_bypass_filter, Some(Some("*.local,10.0.0.1".into())));
        assert_eq!(d.backup_interval, Some(3));
        assert_eq!(d.backup_retention, Some(14));
    }

    #[test]
    fn rejects_unknown_auth_method() {
        let config = SonarrConfig {
            authentication_method: Some("oauth".into()),
            ..Default::default()
        };
        assert!(
            build_desired(
                &existing(),
                &config,
                &ResolvedSecrets::default(),
                &HostConfigStatus::default()
            )
            .is_err()
        );
    }
}
