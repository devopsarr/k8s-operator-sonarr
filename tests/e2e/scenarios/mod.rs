//! E2E test scenarios
//!
//! Each module tests a specific resource type or cross-resource dependency.

pub mod config_resources;
pub mod cross_resource_dependencies;
pub mod custom_format_lifecycle;
pub mod download_client_config_lifecycle;
pub mod download_client_lifecycle;
pub mod error_recovery;
pub mod host_config;
pub mod indexer_config_lifecycle;
pub mod init_container;
pub mod quality_profile_lifecycle;
pub mod root_folder_lifecycle;
pub mod sonarr_instance;
pub mod tag_lifecycle;
pub mod tls;
