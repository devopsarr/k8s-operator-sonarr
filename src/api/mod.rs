//! Sonarr API client factory using the sonarr crate
//!
//! This module provides a factory for creating and caching sonarr Configuration
//! objects for communicating with Sonarr instances.

use sonarr::apis::configuration::{ApiKey, Configuration};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use tokio::sync::RwLock;

struct CachedConfig {
    fingerprint: u64,
    config: Arc<Configuration>,
}

/// Factory for creating Sonarr API configurations
/// Caches configurations by instance name/namespace to reuse connections.
/// A cached entry is rebuilt whenever the instance URL or API key changes.
pub struct SonarrClientFactory {
    configs: RwLock<HashMap<String, CachedConfig>>,
}

/// Hash of the connection parameters, so the API key itself is never kept as a cache key
fn fingerprint(url: &str, api_key: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    api_key.hash(&mut hasher);
    hasher.finish()
}

impl SonarrClientFactory {
    pub fn new() -> Self {
        Self {
            configs: RwLock::new(HashMap::new()),
        }
    }

    /// Get or create a Configuration for the given Sonarr instance
    pub async fn get_config(
        &self,
        url: &str,
        api_key: &str,
        instance_key: &str,
    ) -> Arc<Configuration> {
        let base_path = url.trim_end_matches('/');
        let fingerprint = fingerprint(base_path, api_key);

        {
            let configs = self.configs.read().await;
            if let Some(cached) = configs.get(instance_key)
                && cached.fingerprint == fingerprint
            {
                return cached.config.clone();
            }
        }

        let mut config = Configuration::new();
        config.base_path = base_path.to_string();
        config.api_key = Some(ApiKey {
            prefix: None,
            key: api_key.to_string(),
        });
        let config = Arc::new(config);

        let mut configs = self.configs.write().await;
        configs.insert(
            instance_key.to_string(),
            CachedConfig {
                fingerprint,
                config: config.clone(),
            },
        );

        config
    }

    /// Remove a configuration from the cache (e.g., when the instance is deleted)
    pub async fn invalidate(&self, instance_key: &str) {
        let mut configs = self.configs.write().await;
        configs.remove(instance_key);
    }
}

impl Default for SonarrClientFactory {
    fn default() -> Self {
        Self::new()
    }
}

// Re-export sonarr types that controllers will need
pub use sonarr::apis;
pub use sonarr::models;

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "http://sonarr.media.svc:8989";

    fn factory() -> SonarrClientFactory {
        // reqwest is built with rustls-no-provider; main.rs installs aws-lc-rs in production
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        SonarrClientFactory::new()
    }

    #[tokio::test]
    async fn reuses_config_when_credentials_unchanged() {
        let factory = factory();
        let a = factory.get_config(URL, "key", "ns/sonarr").await;
        let b = factory
            .get_config(&format!("{URL}/"), "key", "ns/sonarr")
            .await;
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[tokio::test]
    async fn rebuilds_config_when_api_key_rotates() {
        let factory = factory();
        let old = factory.get_config(URL, "old-key", "ns/sonarr").await;
        let new = factory.get_config(URL, "new-key", "ns/sonarr").await;
        assert!(!Arc::ptr_eq(&old, &new));
        assert_eq!(new.api_key.as_ref().unwrap().key, "new-key");
        assert_eq!(factory.configs.read().await.len(), 1);
    }

    #[tokio::test]
    async fn rebuilds_config_when_url_changes() {
        let factory = factory();
        factory.get_config(URL, "key", "ns/sonarr").await;
        let new = factory
            .get_config("http://sonarr-new.media.svc:8989", "key", "ns/sonarr")
            .await;
        assert_eq!(new.base_path, "http://sonarr-new.media.svc:8989");
    }

    #[tokio::test]
    async fn invalidate_removes_entry() {
        let factory = factory();
        factory.get_config(URL, "key", "ns/sonarr").await;
        factory.invalidate("ns/sonarr").await;
        assert!(factory.configs.read().await.is_empty());
    }
}
