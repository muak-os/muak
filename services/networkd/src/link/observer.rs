//! Observes the kernel state of a link resource.

use anyhow::anyhow;
use net_resource::model::LinkStatus;
use net_runtime::{Link as _, Runtime};
use reconcile_core::key::Name;

/// Reads the observed status of the link called `name`.
///
/// # Errors
///
/// Returns an error when the link name is invalid or the runtime query fails.
pub async fn observe<R: Runtime>(runtime: &R, name: &Name) -> anyhow::Result<LinkStatus> {
    let name = netmodel::Name::new(name.as_str())
        .map_err(|error| anyhow!("invalid link name: {error}"))?;

    match runtime.link().link(&name).await {
        Ok(Some(link)) => Ok(LinkStatus {
            ready: true,
            admin: link.admin.is_up(),
            mtu: Some(link.mtu),
            conditions: reconcile_core::condition::Set::default(),
        }),
        Ok(None) => Ok(LinkStatus::default()),
        Err(error) => {
            kmsg::warn!("link observation failed for {}: {error}", name.as_str());
            Err(error.into())
        }
    }
}
