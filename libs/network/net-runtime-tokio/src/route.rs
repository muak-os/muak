//! Default route management port over rtnetlink.

use core::net::IpAddr;

use netmodel::Name;

use crate::control;
use crate::error::TokioError;

impl net_runtime::Route for super::Tokio {
    async fn ensure_default(&self, link: &Name, gateway: IpAddr) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(link).await.map_err(TokioError::from)?;

        let result = control::execute(
            &self.route,
            netlink_linux::request::add_route(index, gateway),
        )
        .await;
        let result = control::tolerate(result, control::ALREADY_PRESENT);

        Ok(control::forget_absent(&self.indices, link, result).await?)
    }

    async fn remove_default(&self, link: &Name, gateway: IpAddr) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(link).await.map_err(TokioError::from)?;

        let result = control::execute(
            &self.route,
            netlink_linux::request::remove_route(index, gateway),
        )
        .await;
        let result = control::forget_absent(&self.indices, link, result).await;

        Ok(control::tolerate(result, control::ALREADY_ABSENT)?)
    }
}
