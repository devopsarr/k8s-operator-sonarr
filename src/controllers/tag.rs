use std::sync::Arc;

use kube::runtime::controller::Action;
use kube::{Client, ResourceExt};
use tracing::info;

use sonarr::apis::tag_api;
use sonarr::models::TagResource;

use crate::Context;
use crate::crds::{SonarrTag, SonarrTagStatus};
use crate::error::{Error, Result};

use super::traits::{
    REQUEUE_DURATION, get_sonarr_config, patch_status, reconcile_with_finalizer, run_controller,
};
use super::{ready_condition, update_conditions};

/// Start the SonarrTag controller
pub async fn run(client: Client, context: Arc<Context>) {
    run_controller::<SonarrTag, _, _>(client, context, "SonarrTag", reconcile).await;
}

async fn reconcile(obj: Arc<SonarrTag>, ctx: Arc<Context>) -> Result<Action> {
    reconcile_with_finalizer(obj, ctx, reconcile_apply, reconcile_cleanup).await
}

async fn reconcile_apply(tag: Arc<SonarrTag>, ctx: Arc<Context>) -> Result<Action> {
    let client = &ctx.client;
    let namespace = tag
        .namespace()
        .ok_or(Error::MissingObjectKey(".metadata.namespace"))?;
    let name = tag.name_any();

    info!("Reconciling SonarrTag: {}/{}", namespace, name);

    // Get the Sonarr configuration
    let config = get_sonarr_config(&ctx, client, &namespace, &tag.spec.sonarr_instance_ref).await?;

    // Get or create the tag in Sonarr
    let sonarr_tag = if let Some(id) = tag.status.as_ref().and_then(|s| s.id) {
        // Update existing tag
        let mut tag_resource = TagResource::new();
        tag_resource.id = Some(id);
        tag_resource.label = Some(Some(tag.spec.label.clone()));

        match tag_api::update_tag(&config, &id.to_string(), Some(tag_resource.clone())).await {
            Ok(t) => t,
            Err(_) => {
                // Tag might have been deleted, create a new one
                let mut new_tag = TagResource::new();
                new_tag.label = Some(Some(tag.spec.label.clone()));
                tag_api::create_tag(&config, Some(new_tag)).await?
            }
        }
    } else {
        // Check if tag already exists
        let existing_tags = tag_api::list_tag(&config).await?;
        if let Some(existing) = existing_tags
            .iter()
            .find(|t| t.label.as_ref().and_then(|l| l.as_ref()) == Some(&tag.spec.label))
        {
            existing.clone()
        } else {
            let mut new_tag = TagResource::new();
            new_tag.label = Some(Some(tag.spec.label.clone()));
            tag_api::create_tag(&config, Some(new_tag)).await?
        }
    };

    // Update status
    let mut conditions = tag
        .status
        .as_ref()
        .map(|s| s.conditions.clone())
        .unwrap_or_default();
    update_conditions(
        &mut conditions,
        ready_condition(true, "Synced", "Tag synchronized with Sonarr"),
    );

    let status = SonarrTagStatus {
        conditions,
        id: sonarr_tag.id,
        observed_generation: tag.metadata.generation.unwrap_or(0),
    };

    patch_status::<SonarrTag, _>(client, &namespace, &name, &status).await?;

    Ok(Action::requeue(REQUEUE_DURATION))
}

async fn reconcile_cleanup(tag: Arc<SonarrTag>, ctx: Arc<Context>) -> Result<Action> {
    let client = &ctx.client;
    let namespace = tag
        .namespace()
        .ok_or(Error::MissingObjectKey(".metadata.namespace"))?;

    info!("Cleaning up SonarrTag: {}/{}", namespace, tag.name_any());

    if let Some(id) = tag.status.as_ref().and_then(|s| s.id)
        && let Ok(config) =
            get_sonarr_config(&ctx, client, &namespace, &tag.spec.sonarr_instance_ref).await
    {
        let _ = tag_api::delete_tag(&config, id).await;
    }

    Ok(Action::await_change())
}
