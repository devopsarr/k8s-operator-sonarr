# Sonarr Kubernetes Operator

A Kubernetes operator for [Sonarr](https://sonarr.tv/) written in Rust using [kube-rs](https://kube.rs/).

This operator allows you to manage Sonarr resources declaratively through Kubernetes Custom Resources, enabling GitOps workflows for TV series management.

## Features

- **Declarative Configuration**: Define Sonarr resources as Kubernetes manifests
- **GitOps Ready**: Manage Sonarr configuration through version control
- **Multi-Instance Support**: Manage multiple Sonarr instances from a single operator
- **Automatic Synchronization**: Resources are continuously reconciled with Sonarr
- **Finalizers**: Clean up resources in Sonarr when Kubernetes resources are deleted
- **19 CRDs**: Comprehensive coverage of Sonarr configuration options

## Supported Resources

The operator manages **19 CRDs** in the `devopsarr.io/v1alpha1` API group:

### Main Instance
- **[Sonarr](docs/api/crd-reference.md#sonarr)** - The Sonarr server instance configuration

### Content
- **[SonarrSeries](docs/api/crd-reference.md#sonarrseries)** - TV series management

### Profiles
- **[SonarrQualityProfile](docs/api/crd-reference.md#sonarrqualityprofile)** - Quality profiles for downloads
- **[SonarrLanguageProfile](docs/api/crd-reference.md#sonarrlanguageprofile)** - Language preferences (Sonarr v3 only; deprecated upstream, use custom formats on v4)
- **[SonarrDelayProfile](docs/api/crd-reference.md#sonarrdelayprofile)** - Delay settings for releases

### Integrations
- **[SonarrDownloadClient](docs/api/crd-reference.md#sonarrdownloadclient)** - Download clients (qBittorrent, SABnzbd, etc.)
- **[SonarrIndexer](docs/api/crd-reference.md#sonarrindexer)** - Indexers for searching torrents/usenet
- **[SonarrNotification](docs/api/crd-reference.md#sonarrnotification)** - Notifications (Discord, Telegram, etc.)
- **[SonarrImportList](docs/api/crd-reference.md#sonarrimportlist)** - Import lists for automatic series discovery

### Organization
- **[SonarrTag](docs/api/crd-reference.md#sonarrtag)** - Tags for organizing series
- **[SonarrAutoTag](docs/api/crd-reference.md#sonarrautotag)** - Automatic tagging rules
- **[SonarrRootFolder](docs/api/crd-reference.md#sonarrrootfolder)** - Root folders for media storage

### Quality
- **[SonarrQualityDefinition](docs/api/crd-reference.md#sonarrqualitydefinition)** - Quality definitions
- **[SonarrCustomFormat](docs/api/crd-reference.md#sonarrcustomformat)** - Custom format specifications

### Metadata
- **[SonarrMetadata](docs/api/crd-reference.md#sonarrmetadata)** - Metadata providers

### Config (Singletons per instance)
- **[SonarrMediaManagementConfig](docs/api/crd-reference.md#sonarrmediamanagementconfig)** - File management settings
- **[SonarrNamingConfig](docs/api/crd-reference.md#sonarrnamingconfig)** - Episode/series naming patterns
- **[SonarrIndexerConfig](docs/api/crd-reference.md#sonarrindexerconfig)** - Global indexer settings
- **[SonarrDownloadClientConfig](docs/api/crd-reference.md#sonarrdownloadclientconfig)** - Global download client settings

For detailed API specifications, see the [CRD Reference](docs/api/crd-reference.md).

## Quick Start

### Prerequisites

- Kubernetes cluster (1.28+)
- [Helm](https://helm.sh/) 3.8+ (for OCI registry support)
- [k3d](https://k3d.io/) for local development (optional)

### Installation (Helm — recommended)

Install the operator and its CRDs from the OCI chart on GHCR:

```bash
helm install sonarr-operator \
  oci://ghcr.io/devopsarr/charts/sonarr-operator \
  --namespace sonarr-operator-system \
  --create-namespace
```

The chart installs the operator Deployment, RBAC, and all 19 CRDs. CRDs are annotated `helm.sh/resource-policy: keep`, so they (and any `Sonarr` resources) survive a `helm uninstall`.

To install a specific version, pass `--version <X.Y.Z>`. To skip CRD installation (when managing them out-of-band), pass `--set crds.install=false`. To allow `helm uninstall` to remove CRDs as well, pass `--set crds.keep=false`. See the [chart README](charts/sonarr-operator/README.md) for the full values reference.

### Installation (raw manifests — alternative)

Render the chart locally or use the per-release CRD asset:

```bash
# Option A: render from chart source
helm template sonarr-operator charts/sonarr-operator \
  --namespace sonarr-operator-system | kubectl apply -f -

# Option B: download CRDs from a release and apply the static deploy/ manifests
kubectl apply -f https://github.com/devopsarr/k8s-operator-sonarr/releases/latest/download/crds.yaml
kubectl apply -f deploy/namespace.yaml
kubectl apply -f deploy/rbac.yaml
kubectl apply -f deploy/deployment.yaml
```

### Create a Sonarr instance

A minimal example lives at [deploy/examples/sonarr-minimal.yaml](deploy/examples/sonarr-minimal.yaml).

```bash
# Optional: pre-create an API key Secret (omit to have the operator generate one)
kubectl create secret generic sonarr-api-key \
  --from-literal=api-key="$(openssl rand -hex 16)"

kubectl apply -f deploy/examples/sonarr-minimal.yaml
kubectl wait sonarr/sonarr --for=condition=Ready --timeout=5m
```

### Host settings (Settings > General)

Host settings live in the `Sonarr` resource under `spec.config`. `urlBase` and
`bindAddress` are written to `config.xml` at pod start, so changing them restarts the
pod. Everything else is applied through the Sonarr API without a restart, and the
result is reported in the `HostConfigSynced` condition. Settings you leave out are not
managed and keep whatever value is set in Sonarr. The API key and port always come
from `apiKeySecretRef` and `service.containerPort`.

```yaml
spec:
  config:
    authenticationMethod: Forms
    authenticationRequired: false        # "Disabled for Local Addresses"
    username: admin
    passwordSecretRef: { name: sonarr-auth, key: password }  # re-applied when the Secret changes
    allowedHosts: ["sonarr.example.com"] # required by Sonarr when authenticationRequired is false
    trustedNetworks: ["10.0.0.0/8"]
    trustCgnatIpAddresses: true
    applicationUrl: https://sonarr.example.com
    certificateValidation: disabledForLocalAddresses
    logSizeLimit: 5
    proxy:
      type: socks5
      hostname: proxy.internal
      port: 1080
      bypassFilter: ["*.internal"]
    backup: { interval: 3, retention: 14 }
```

### HTTPS (TLS)

Sonarr can serve HTTPS itself on `spec.tls.port` (default `9898`), alongside plain HTTP.
The Service gets an extra `https` port; probes, Ingress and HTTPRoute keep using HTTP.
Sonarr only loads the certificate at startup, so the operator restarts the pod when the
keystore changes (picked up within 5 minutes). Progress is reported in the `TLSReady`
condition.

With cert-manager (>= 1.14), the operator creates a `Certificate` with a PKCS#12
keystore in `<name>-sonarr-tls`, protected by a generated password in
`<name>-sonarr-tls-password`. By default it covers the in-cluster Service DNS names:

```yaml
spec:
  tls:
    enabled: true
    certManager:
      issuerRef: { name: my-ca, kind: ClusterIssuer }
      dnsNames: ["sonarr.example.com"]   # optional
      renewBefore: 360h                  # optional
```

Or bring your own Secret holding a PKCS#12 keystore, e.g. one written by a
cert-manager `Certificate` with `keystores.pkcs12` enabled:

```yaml
spec:
  tls:
    enabled: true
    secretRef:
      name: sonarr-keystore
      key: keystore.p12                  # default
      passwordSecretRef: { name: sonarr-keystore-password, key: password }
```

Setting `enabled: false` turns HTTPS off and removes the operator-created `Certificate`.

### PostgreSQL database

By default Sonarr stores its data in a SQLite database on the config PVC. To use an
external PostgreSQL server instead, set `spec.database`:

```yaml
spec:
  database:
    type: postgres
    postgres:
      host: sonarr-pg.example.com
      port: 5432
      user: sonarr
      passwordSecretRef: { name: sonarr-pg, key: password }
      mainDb: sonarr-main   # default
      logDb: sonarr-log     # default
```

The operator writes the `Postgres*` connection settings to `config.xml` in the
`init-config` init container on every pod start, so the database backend is always
owned by the operator. The password is read from the referenced Secret and never
stored in the manifest.

Notes:

- Sonarr needs **two** databases (`mainDb` and `logDb`) and does **not** create them.
  Create them ahead of time (e.g. `CREATE DATABASE "sonarr-main"; CREATE DATABASE "sonarr-log";`).
- This is intended for **fresh** instances. Migrating an existing SQLite database to
  Postgres is not supported by Sonarr and is not handled by the operator.
- Setting `type: sqlite` (or omitting `database`) removes the `Postgres*` settings,
  so switching back to SQLite takes effect on the next pod start.

### Create child resources

```yaml
apiVersion: devopsarr.io/v1alpha1
kind: SonarrTag
metadata:
  name: anime
spec:
  sonarrInstanceRef:
    name: sonarr
  label: "anime"
---
apiVersion: devopsarr.io/v1alpha1
kind: SonarrRootFolder
metadata:
  name: tv-shows
spec:
  sonarrInstanceRef:
    name: my-sonarr
  path: "/media/tv"
```

## Development

### Building

```bash
make build        # Release binary
make build-debug  # Debug binary
make crds         # Generate CRD manifests
make docs         # Generate CRD documentation
```

### Linting & Testing

```bash
make lint              # Format check + clippy
make test              # Unit tests
make integration-test  # Integration tests (requires cluster with CRDs)
```

### Local E2E Testing

The local E2E workflow uses [k3d](https://k3d.io/) to create a cluster with Sonarr:

```bash
# Terminal 1: Create cluster + deploy Sonarr
make e2e-up

# Terminal 2: Run the operator locally
make run-debug

# Terminal 3: Run E2E tests
make e2e

# Cleanup
make e2e-down
```

See [docs/TESTING.md](docs/TESTING.md) for more details.

### Deploy to a Local Cluster

```bash
make deploy    # Build image, import into k3d, deploy operator
make undeploy  # Remove operator from cluster
```

## Architecture

The operator implements the [Kubernetes Operator pattern](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) to declaratively manage Sonarr configuration. It runs as a Deployment in the cluster and watches 19 CRDs in the `devopsarr.io/v1alpha1` API group.

### How It Works

```
                        Kubernetes Cluster
┌─────────────────────────────────────────────────────────────┐
│                                                             │
│  ┌──────────────┐  watches   ┌───────────────────────────┐  │
│  │ Sonarr       │◄───────────│ Sonarr Operator           │  │
│  │ CRDs (19)    │            │ (Rust / kube-rs)          │  │
│  │              │            │                           │  │
│  │ devopsarr.io │ status     │ ┌───────────────────────┐ │  │
│  │ /v1alpha1    │◄───────────│ │ 19 Controllers        │ │  │
│  └──────────────┘  updates   │ │ (one per CRD type)    │ │  │
│                              │ └───────────┬───────────┘ │  │
│  ┌──────────────┐            └─────────────┼─────────────┘  │
│  │ K8s Secrets  │                          │                │
│  │ (API keys)   │──────────────────────────┤                │
│  └──────────────┘   credentials            │                │
│                                            │ HTTP REST API  │
│                                            │ (v3/v4)        │
│                                            ▼                │
│                              ┌───────────────────────────┐  │
│                              │ Sonarr Instance(s)        │  │
│                              │ (Pods / Services)         │  │
│                              └───────────────────────────┘  │
│                                                             │
└─────────────────────────────────────────────────────────────┘
```

### Resource Hierarchy

All sub-resource CRDs reference a parent **Sonarr** instance via `sonarrInstanceRef`:

```
Sonarr (instance connection: URL + API key)
├── Content:      SonarrSeries
├── Profiles:     SonarrQualityProfile, SonarrLanguageProfile, SonarrDelayProfile
├── Integrations: SonarrDownloadClient, SonarrIndexer, SonarrNotification, SonarrImportList
├── Organization: SonarrTag, SonarrAutoTag, SonarrRootFolder
├── Quality:      SonarrQualityDefinition, SonarrCustomFormat
├── Metadata:     SonarrMetadata
└── Config:       SonarrMediaManagementConfig, SonarrNamingConfig,
                  SonarrIndexerConfig, SonarrDownloadClientConfig
```

### Reconciliation Loop

Each controller runs an independent reconciliation loop:

1. **Watch** — Detect create/update/delete events on the CRD
2. **Resolve** — Look up the `SonarrInstanceRef` to get URL and API key from the Sonarr CR and its Secret
3. **Apply** — Call the Sonarr REST API to create or update the resource
4. **Status** — Write the Sonarr resource ID and a `Ready` condition back to the CRD status
5. **Finalize** — On deletion, remove the resource from Sonarr before allowing the CR to be garbage-collected
6. **Requeue** — Re-reconcile every 5 minutes to catch out-of-band changes (errors requeue after 60 seconds)

## Configuration

### Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `RUST_LOG` | Log level (trace, debug, info, warn, error) | `info` |

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

1. Fork the repository
2. Create your feature branch (`git checkout -b feature/amazing-feature`)
3. Commit your changes using [Conventional Commits](https://www.conventionalcommits.org/) (`git commit -m 'feat: add amazing feature'`)
4. Push to the branch (`git push origin feature/amazing-feature`)
5. Open a Pull Request

## License

This project is licensed under the GPL-3.0 License - see the [LICENSE](LICENSE) file for details.

## Acknowledgments

- [Sonarr](https://sonarr.tv/) - The PVR for Usenet and BitTorrent users
- [kube-rs](https://kube.rs/) - Rust client for Kubernetes
- [sonarr-rs](https://github.com/devopsarr/sonarr-rs) - Sonarr API client for Rust
