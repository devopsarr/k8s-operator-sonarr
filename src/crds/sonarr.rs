use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::SecretKeySelector;

/// Sonarr is the main CRD that deploys and manages a Sonarr instance
///
/// This CRD creates:
/// - A Deployment with the Sonarr container
/// - An init container that writes config.xml with the operator-managed settings
/// - A Service to expose Sonarr
/// - A PersistentVolumeClaim for configuration storage
/// - Optional Ingress for external access
#[derive(CustomResource, Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[kube(
    group = "devopsarr.io",
    version = "v1alpha1",
    kind = "Sonarr",
    plural = "sonarrs",
    shortname = "snr",
    namespaced,
    status = "SonarrStatus",
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"URL","type":"string","jsonPath":".status.url"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct SonarrSpec {
    /// Sonarr image to use (default: lscr.io/linuxserver/sonarr:latest)
    #[serde(default = "default_image")]
    pub image: String,

    /// Image pull policy (default: IfNotPresent)
    #[serde(default = "default_image_pull_policy")]
    pub image_pull_policy: String,

    /// Number of replicas (should be 1 for Sonarr)
    #[serde(default = "default_replicas")]
    pub replicas: i32,

    /// Storage configuration
    #[serde(default)]
    pub storage: StorageConfig,

    /// Service configuration
    #[serde(default)]
    pub service: ServiceConfig,

    /// Ingress configuration (optional)
    #[serde(default)]
    pub ingress: Option<IngressConfig>,

    /// HTTPRoute configuration for Gateway API (optional)
    #[serde(default)]
    pub http_route: Option<HTTPRouteConfig>,

    /// Environment variables
    #[serde(default)]
    pub env: Vec<EnvVar>,

    /// Resource requirements
    #[serde(default)]
    pub resources: Option<ResourceRequirements>,

    /// Volume mounts for media directories
    #[serde(default)]
    pub volume_mounts: Vec<VolumeMount>,

    /// Additional volumes
    #[serde(default)]
    pub volumes: Vec<Volume>,

    /// Node selector
    #[serde(default)]
    pub node_selector: std::collections::BTreeMap<String, String>,

    /// Tolerations
    #[serde(default)]
    pub tolerations: Vec<Toleration>,

    /// Pod security context
    #[serde(default)]
    pub security_context: Option<PodSecurityContext>,

    /// Init container configuration (for custom init logic)
    #[serde(default)]
    pub init_container: Option<InitContainerConfig>,

    /// API key secret reference (optional - will be auto-generated if not provided)
    #[serde(default)]
    pub api_key_secret_ref: Option<SecretKeySelector>,

    /// Sonarr application configuration (config.xml settings)
    #[serde(default)]
    pub config: SonarrConfig,

    /// Database configuration (optional; defaults to the built-in SQLite database)
    #[serde(default)]
    pub database: DatabaseConfig,

    /// Serve HTTPS from the Sonarr pod itself (optional)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<TlsConfig>,
}

/// Database backend for the Sonarr instance.
///
/// Sonarr stores its data in SQLite by default. Setting `type` to `postgres`
/// (with a `postgres` block) makes the init container write the `Postgres*`
/// connection settings to `config.xml` at pod start, so Sonarr uses an
/// external PostgreSQL server instead.
///
/// Sonarr needs two databases (`mainDb` and `logDb`) and does not create them;
/// they must exist before the instance starts.
#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(extend("x-kubernetes-validations" = [
    {
        "rule": "self.type != 'postgres' || has(self.postgres)",
        "message": "type 'postgres' requires a postgres block"
    }
]))]
pub struct DatabaseConfig {
    /// Database type: `sqlite` (default) or `postgres`
    #[serde(default = "default_database_type")]
    pub r#type: String,

    /// PostgreSQL connection settings (required when `type` is `postgres`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postgres: Option<PostgresConfig>,
}

fn default_database_type() -> String {
    "sqlite".to_string()
}

/// PostgreSQL connection settings written to `config.xml` by the init container.
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PostgresConfig {
    /// Hostname of the PostgreSQL server
    pub host: String,

    /// Port of the PostgreSQL server (default: 5432)
    #[serde(default = "default_postgres_port")]
    pub port: i32,

    /// PostgreSQL user
    pub user: String,

    /// Secret key holding the PostgreSQL password
    pub password_secret_ref: SecretKeySelector,

    /// Name of the main database (default: sonarr-main)
    #[serde(default = "default_postgres_main_db")]
    pub main_db: String,

    /// Name of the log database (default: sonarr-log)
    #[serde(default = "default_postgres_log_db")]
    pub log_db: String,
}

fn default_postgres_port() -> i32 {
    5432
}

fn default_postgres_main_db() -> String {
    "sonarr-main".to_string()
}

fn default_postgres_log_db() -> String {
    "sonarr-log".to_string()
}

/// In-pod TLS: Sonarr serves HTTPS on `port` next to plain HTTP on the container port.
///
/// The certificate comes from exactly one of `secretRef` (an existing Secret holding a
/// PKCS#12 keystore) or `certManager` (a cert-manager Certificate the operator manages).
/// Sonarr only reads the certificate at startup, so the pod is rolled when it changes.
/// Probes, Ingress and HTTPRoute backends keep using plain HTTP.
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(extend("x-kubernetes-validations" = [
    {
        "rule": "!has(self.secretRef) || !has(self.certManager)",
        "message": "secretRef and certManager are mutually exclusive"
    },
    {
        "rule": "!self.enabled || has(self.secretRef) || has(self.certManager)",
        "message": "enabled TLS requires secretRef or certManager"
    }
]))]
pub struct TlsConfig {
    /// Enable HTTPS (default: false)
    #[serde(default)]
    pub enabled: bool,

    /// HTTPS port Sonarr listens on; must differ from the container and service ports
    /// (default: 9898)
    #[serde(default = "default_tls_port")]
    #[schemars(range(min = 1, max = 65535))]
    pub port: i32,

    /// Use an existing Secret holding a PKCS#12 keystore (e.g. a cert-manager Secret
    /// with `keystores.pkcs12` enabled)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<TlsSecretRef>,

    /// Let the operator create a cert-manager Certificate (requires cert-manager >= 1.14)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_manager: Option<CertManagerConfig>,
}

fn default_tls_port() -> i32 {
    9898
}

/// Existing Secret holding a PKCS#12 keystore
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TlsSecretRef {
    /// Name of the Secret
    pub name: String,

    /// Key of the PKCS#12 keystore in the Secret (default: keystore.p12)
    #[serde(default = "default_keystore_key")]
    pub key: String,

    /// Secret key holding the keystore password
    pub password_secret_ref: SecretKeySelector,
}

fn default_keystore_key() -> String {
    "keystore.p12".to_string()
}

/// cert-manager Certificate managed by the operator.
///
/// The Certificate writes its keypair and a PKCS#12 keystore to the Secret
/// `<name>-sonarr-tls`, protected by a generated password stored in
/// `<name>-sonarr-tls-password`.
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CertManagerConfig {
    /// Issuer or ClusterIssuer that signs the certificate
    pub issuer_ref: IssuerRef,

    /// DNS names of the certificate (default: the in-cluster Service DNS names)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dns_names: Vec<String>,

    /// Requested certificate lifetime, e.g. `2160h` (cert-manager default: 90 days)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,

    /// How long before expiry the certificate is renewed, e.g. `360h`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renew_before: Option<String>,
}

/// Reference to a cert-manager issuer
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssuerRef {
    /// Name of the issuer
    pub name: String,

    /// Kind of the issuer (default: Issuer)
    #[serde(default)]
    pub kind: IssuerKind,

    /// API group of the issuer (default: cert-manager.io)
    #[serde(default = "default_issuer_group")]
    pub group: String,
}

fn default_issuer_group() -> String {
    "cert-manager.io".to_string()
}

/// Kind of a cert-manager issuer
#[derive(Deserialize, Serialize, Clone, Copy, Debug, Default, PartialEq, Eq, JsonSchema)]
pub enum IssuerKind {
    #[default]
    Issuer,
    ClusterIssuer,
}

/// Sonarr host configuration (Settings > General).
///
/// `urlBase` and `bindAddress` are written to config.xml by the init container on
/// startup (changing them rolls the pod). Every other setting is applied through the
/// Sonarr host config API once the instance is ready, without a restart; settings that
/// are left unset are not managed and keep the value configured in Sonarr.
/// `apiKey` and `port` are always owned by the operator (see `apiKeySecretRef` and
/// `service.containerPort`).
#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SonarrConfig {
    /// Init container image used to configure config.xml (default: busybox:latest)
    #[serde(default)]
    pub init_container_image: Option<String>,

    /// URL base for reverse proxy setups (e.g., "/sonarr")
    #[serde(default)]
    pub url_base: Option<String>,

    /// Bind address (default: "*")
    #[serde(default)]
    pub bind_address: Option<String>,

    /// Log level: trace, debug, info, warn, error (default: info)
    #[serde(default)]
    pub log_level: Option<String>,

    /// Instance name displayed in the UI
    #[serde(default)]
    pub instance_name: Option<String>,

    /// Authentication method: None, Basic, Forms, External (default: None)
    #[serde(default)]
    pub authentication_method: Option<String>,

    /// Require authentication for local addresses too. `false` maps to Sonarr's
    /// "Disabled for Local Addresses", which also requires `allowedHosts` to be set.
    #[serde(default)]
    pub authentication_required: Option<bool>,

    /// Analytics enabled (default: true)
    #[serde(default)]
    pub analytics_enabled: Option<bool>,

    /// Username for Basic/Forms authentication (requires `passwordSecretRef`)
    #[serde(default)]
    pub username: Option<String>,

    /// Secret key holding the password for Basic/Forms authentication.
    /// The password is (re)applied whenever the Secret changes.
    #[serde(default)]
    pub password_secret_ref: Option<SecretKeySelector>,

    /// Host names allowed to reach Sonarr (wildcards like `*.example.com` are allowed).
    /// Required by Sonarr when `authenticationRequired` is false.
    #[serde(default)]
    pub allowed_hosts: Option<Vec<String>>,

    /// IP addresses or CIDR ranges treated as local (e.g. `10.0.0.0/8`)
    #[serde(default)]
    pub trusted_networks: Option<Vec<String>>,

    /// Treat CGNAT addresses (100.64.0.0/10, e.g. Tailscale) as local
    #[serde(default)]
    pub trust_cgnat_ip_addresses: Option<bool>,

    /// Log level written to the console: trace, debug, info, warn, error
    #[serde(default)]
    pub console_log_level: Option<String>,

    /// Maximum log file size in MB (1-10)
    #[serde(default)]
    #[schemars(range(min = 1, max = 10))]
    pub log_size_limit: Option<i32>,

    /// Public URL of this instance, used in notifications and links
    #[serde(default)]
    pub application_url: Option<String>,

    /// Certificate validation for HTTPS requests made by Sonarr
    // Enum fields are omitted when unset: the API server rejects `null` for enums
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_validation: Option<CertificateValidation>,

    /// Outgoing proxy settings
    #[serde(default)]
    pub proxy: Option<ProxyConfig>,

    /// Automatic backup settings
    #[serde(default)]
    pub backup: Option<BackupConfig>,

    /// Update settings. Container images normally manage updates themselves
    /// (linuxserver images use the `docker` mechanism), so change these with care.
    #[serde(default)]
    pub updates: Option<UpdateConfig>,
}

/// Certificate validation mode for outgoing HTTPS requests
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CertificateValidation {
    Enabled,
    DisabledForLocalAddresses,
    Disabled,
}

/// Outgoing proxy settings
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    /// Enable the proxy (default: true when this section is present)
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Proxy type
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub proxy_type: Option<ProxyType>,

    /// Proxy hostname
    #[serde(default)]
    pub hostname: Option<String>,

    /// Proxy port
    #[serde(default)]
    #[schemars(range(min = 1, max = 65535))]
    pub port: Option<i32>,

    /// Proxy username
    #[serde(default)]
    pub username: Option<String>,

    /// Secret key holding the proxy password
    #[serde(default)]
    pub password_secret_ref: Option<SecretKeySelector>,

    /// Hosts that bypass the proxy (wildcards like `*.local` are allowed)
    #[serde(default)]
    pub bypass_filter: Option<Vec<String>>,

    /// Bypass the proxy for local addresses
    #[serde(default)]
    pub bypass_local_addresses: Option<bool>,
}

fn default_true() -> bool {
    true
}

/// Proxy protocol
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ProxyType {
    Http,
    Socks4,
    Socks5,
}

/// Automatic backup settings
#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupConfig {
    /// Backup folder (relative paths are inside the Sonarr config directory)
    #[serde(default)]
    pub folder: Option<String>,

    /// Days between automatic backups (1-7)
    #[serde(default)]
    #[schemars(range(min = 1, max = 7))]
    pub interval: Option<i32>,

    /// Days to keep automatic backups (1-90)
    #[serde(default)]
    #[schemars(range(min = 1, max = 90))]
    pub retention: Option<i32>,
}

/// Update settings
#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateConfig {
    /// Update branch (Sonarr default: main)
    #[serde(default)]
    pub branch: Option<String>,

    /// Install updates automatically
    #[serde(default)]
    pub automatic: Option<bool>,

    /// Update mechanism
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanism: Option<UpdateMechanism>,

    /// Script path, used when `mechanism` is `script`
    #[serde(default)]
    pub script_path: Option<String>,
}

/// Update mechanism
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMechanism {
    BuiltIn,
    Script,
    External,
    Apt,
    Docker,
}

impl Default for SonarrSpec {
    fn default() -> Self {
        Self {
            image: default_image(),
            image_pull_policy: default_image_pull_policy(),
            replicas: default_replicas(),
            storage: StorageConfig::default(),
            service: ServiceConfig::default(),
            ingress: None,
            http_route: None,
            env: Vec::new(),
            resources: None,
            volume_mounts: Vec::new(),
            volumes: Vec::new(),
            node_selector: std::collections::BTreeMap::new(),
            tolerations: Vec::new(),
            security_context: None,
            init_container: None,
            api_key_secret_ref: None,
            config: SonarrConfig::default(),
            database: DatabaseConfig::default(),
            tls: None,
        }
    }
}

fn default_image() -> String {
    "lscr.io/linuxserver/sonarr:latest".to_string()
}

fn default_image_pull_policy() -> String {
    "IfNotPresent".to_string()
}

fn default_replicas() -> i32 {
    1
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageConfig {
    /// Storage class for the PVC
    #[serde(default)]
    pub storage_class: Option<String>,

    /// Size of the config PVC (default: 1Gi)
    #[serde(default = "default_storage_size")]
    pub size: String,

    /// Access modes (default: ReadWriteOnce)
    #[serde(default = "default_access_modes")]
    pub access_modes: Vec<String>,

    /// Existing PVC to use (optional)
    #[serde(default)]
    pub existing_claim: Option<String>,
}

fn default_storage_size() -> String {
    "1Gi".to_string()
}

fn default_access_modes() -> Vec<String> {
    vec!["ReadWriteOnce".to_string()]
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceConfig {
    /// Service type (default: ClusterIP)
    #[serde(default = "default_service_type")]
    pub service_type: String,

    /// Service port (default: 8989)
    #[serde(default = "default_service_port")]
    pub port: i32,

    /// Container port - the port Sonarr listens on inside the container (default: 8989)
    #[serde(default = "default_container_port")]
    pub container_port: i32,

    /// Node port (only for NodePort type)
    #[serde(default)]
    pub node_port: Option<i32>,

    /// Service annotations
    #[serde(default)]
    pub annotations: std::collections::BTreeMap<String, String>,
}

fn default_service_type() -> String {
    "ClusterIP".to_string()
}

fn default_service_port() -> i32 {
    8989
}

fn default_container_port() -> i32 {
    8989
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IngressConfig {
    /// Enable ingress (default: false)
    #[serde(default)]
    pub enabled: bool,

    /// Ingress class name
    #[serde(default)]
    pub ingress_class_name: Option<String>,

    /// Hostname for the ingress
    pub host: String,

    /// Path for the ingress (default: /)
    #[serde(default = "default_ingress_path")]
    pub path: String,

    /// Path type (default: Prefix)
    #[serde(default = "default_path_type")]
    pub path_type: String,

    /// TLS configuration
    #[serde(default)]
    pub tls: Option<IngressTLS>,

    /// Ingress annotations
    #[serde(default)]
    pub annotations: std::collections::BTreeMap<String, String>,
}

fn default_ingress_path() -> String {
    "/".to_string()
}

fn default_path_type() -> String {
    "Prefix".to_string()
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IngressTLS {
    /// Secret name containing TLS certificate
    pub secret_name: String,

    /// Hosts covered by the TLS certificate
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// HTTPRoute configuration for Gateway API
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HTTPRouteConfig {
    /// Enable HTTPRoute creation (default: false)
    #[serde(default)]
    pub enabled: bool,

    /// Gateway reference - the Gateway to attach to
    pub gateway_ref: GatewayRef,

    /// Hostnames for the HTTPRoute
    #[serde(default)]
    pub hostnames: Vec<String>,

    /// Path match for the route (default: /)
    #[serde(default = "default_http_route_path")]
    pub path: String,

    /// Path match type: Exact, PathPrefix, or RegularExpression (default: PathPrefix)
    #[serde(default = "default_http_route_path_type")]
    pub path_type: String,

    /// Additional labels for the HTTPRoute
    #[serde(default)]
    pub labels: std::collections::BTreeMap<String, String>,

    /// Additional annotations for the HTTPRoute
    #[serde(default)]
    pub annotations: std::collections::BTreeMap<String, String>,
}

/// Gateway reference for HTTPRoute
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GatewayRef {
    /// Name of the Gateway
    pub name: String,

    /// Namespace of the Gateway (optional, defaults to same namespace as HTTPRoute)
    #[serde(default)]
    pub namespace: Option<String>,

    /// Section name within the Gateway (optional)
    #[serde(default)]
    pub section_name: Option<String>,
}

fn default_http_route_path() -> String {
    "/".to_string()
}

fn default_http_route_path_type() -> String {
    "PathPrefix".to_string()
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    /// Name of the environment variable
    pub name: String,

    /// Value of the environment variable
    #[serde(default)]
    pub value: Option<String>,

    /// Reference to a secret or configmap
    #[serde(default)]
    pub value_from: Option<EnvVarSource>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarSource {
    /// Secret key reference
    #[serde(default)]
    pub secret_key_ref: Option<SecretKeySelector>,

    /// ConfigMap key reference
    #[serde(default)]
    pub config_map_key_ref: Option<ConfigMapKeySelector>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMapKeySelector {
    /// Name of the configmap
    pub name: String,

    /// Key in the configmap
    pub key: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResourceRequirements {
    /// Resource limits
    #[serde(default)]
    pub limits: std::collections::BTreeMap<String, String>,

    /// Resource requests
    #[serde(default)]
    pub requests: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VolumeMount {
    /// Name of the volume
    pub name: String,

    /// Mount path inside the container
    pub mount_path: String,

    /// Sub path (optional)
    #[serde(default)]
    pub sub_path: Option<String>,

    /// Read only flag
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    /// Name of the volume
    pub name: String,

    /// PVC claim
    #[serde(default)]
    pub persistent_volume_claim: Option<PersistentVolumeClaimVolumeSource>,

    /// HostPath volume
    #[serde(default)]
    pub host_path: Option<HostPathVolumeSource>,

    /// NFS volume
    #[serde(default)]
    pub nfs: Option<NFSVolumeSource>,

    /// ConfigMap volume
    #[serde(default)]
    pub config_map: Option<ConfigMapVolumeSource>,

    /// Empty dir volume
    #[serde(default)]
    pub empty_dir: Option<EmptyDirVolumeSource>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersistentVolumeClaimVolumeSource {
    pub claim_name: String,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostPathVolumeSource {
    pub path: String,
    #[serde(rename = "type", default)]
    pub host_path_type: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NFSVolumeSource {
    pub server: String,
    pub path: String,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMapVolumeSource {
    pub name: String,
    #[serde(default)]
    pub items: Vec<KeyToPath>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyToPath {
    pub key: String,
    pub path: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmptyDirVolumeSource {
    #[serde(default)]
    pub medium: Option<String>,
    #[serde(default)]
    pub size_limit: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Toleration {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub operator: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub toleration_seconds: Option<i64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PodSecurityContext {
    #[serde(default)]
    pub run_as_user: Option<i64>,
    #[serde(default)]
    pub run_as_group: Option<i64>,
    #[serde(default)]
    pub fs_group: Option<i64>,
    #[serde(default)]
    pub run_as_non_root: Option<bool>,
}

/// An extra init container that runs after the operator's config.xml setup, with the
/// same config and media volume mounts as the Sonarr container
#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(extend("x-kubernetes-validations" = [{
    "rule": "self.name != 'init-config' && self.name != 'sonarr'",
    "message": "name must not be init-config or sonarr (used by the operator)"
}]))]
pub struct InitContainerConfig {
    /// Container name (default: init-user)
    #[serde(default = "default_user_init_name")]
    #[schemars(
        length(min = 1, max = 63),
        regex(pattern = r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")
    )]
    pub name: String,

    /// Image for init container (default: busybox:latest)
    #[serde(default = "default_init_image")]
    pub image: String,

    /// Command to run in init container
    #[serde(default)]
    pub command: Vec<String>,

    /// Arguments for the command
    #[serde(default)]
    pub args: Vec<String>,

    /// Environment variables for init container
    #[serde(default)]
    pub env: Vec<EnvVar>,
}

fn default_user_init_name() -> String {
    "init-user".to_string()
}

fn default_init_image() -> String {
    "busybox:latest".to_string()
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SonarrStatus {
    /// Current conditions
    #[serde(default)]
    pub conditions: Vec<Condition>,

    /// URL to access Sonarr
    #[serde(default)]
    pub url: Option<String>,

    /// API key (stored in secret)
    #[serde(default)]
    pub api_key_secret: Option<String>,

    /// Observed generation
    #[serde(default)]
    pub observed_generation: i64,

    /// Number of ready replicas
    #[serde(default)]
    pub ready_replicas: i32,

    /// Sonarr version
    #[serde(default)]
    pub version: Option<String>,

    /// State of the host configuration applied through the Sonarr API
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_config: Option<HostConfigStatus>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostConfigStatus {
    /// resourceVersion of the auth password Secret last applied to Sonarr
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_secret_version: Option<String>,

    /// Last applied `trustCgnatIpAddresses` (Sonarr does not return it from the API)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_cgnat_ip_addresses: Option<bool>,
}

impl Sonarr {
    /// Get the service port (default: 8989)
    pub fn service_port(&self) -> i32 {
        if self.spec.service.port == 0 {
            8989
        } else {
            self.spec.service.port
        }
    }

    /// Get the container port (default: 8989)
    pub fn container_port(&self) -> i32 {
        if self.spec.service.container_port == 0 {
            8989
        } else {
            self.spec.service.container_port
        }
    }

    /// Get the service type (default: ClusterIP)
    pub fn service_type(&self) -> String {
        if self.spec.service.service_type.is_empty() {
            "ClusterIP".to_string()
        } else {
            self.spec.service.service_type.clone()
        }
    }

    /// Get the service name for this instance
    pub fn service_name(&self) -> String {
        format!(
            "{}-sonarr",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the deployment name for this instance
    pub fn deployment_name(&self) -> String {
        format!(
            "{}-sonarr",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the PVC name for this instance
    pub fn pvc_name(&self) -> String {
        format!(
            "{}-sonarr-config",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the secret name for API key
    pub fn api_key_secret_name(&self) -> String {
        format!(
            "{}-sonarr-apikey",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the Secret holding the TLS keystore when the operator manages the Certificate
    pub fn tls_secret_name(&self) -> String {
        format!(
            "{}-sonarr-tls",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the Secret holding the generated TLS keystore password
    pub fn tls_password_secret_name(&self) -> String {
        format!(
            "{}-sonarr-tls-password",
            self.metadata.name.as_deref().unwrap_or("unknown")
        )
    }

    /// Get the internal URL for Sonarr
    pub fn internal_url(&self, namespace: &str) -> String {
        format!(
            "http://{}.{}.svc.cluster.local:{}",
            self.service_name(),
            namespace,
            self.service_port()
        )
    }
}
