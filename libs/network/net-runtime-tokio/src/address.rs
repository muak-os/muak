//! Address management port over rtnetlink.

use netlink_packet_route::RouteNetlinkMessage;
use netmodel::{Address, Name};

use crate::control;
use crate::error::TokioError;

impl net_runtime::Address for super::Tokio {
    async fn add(&self, link: &Name, address: Address) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(link).await.map_err(TokioError::from)?;

        let result = control::execute(
            &self.address,
            netlink_linux::add_address(index, address.address, address.prefix_len),
        )
        .await;
        let result = control::tolerate(result, control::ALREADY_PRESENT);

        Ok(control::forget_absent(&self.indices, link, result).await?)
    }

    async fn list(&self, link: &Name) -> net_runtime::error::Result<Vec<Address>> {
        let index = self.indices.resolve(link).await.map_err(TokioError::from)?;
        let replies = control::collect(&self.address, netlink_linux::get_addresses()).await?;

        Ok(replies
            .iter()
            .filter_map(|message| owned_by(message, index))
            .collect())
    }

    async fn remove(&self, link: &Name, address: Address) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(link).await.map_err(TokioError::from)?;

        let result = control::execute(
            &self.address,
            netlink_linux::remove_address(index, address.address, address.prefix_len),
        )
        .await;
        let result = control::forget_absent(&self.indices, link, result).await;

        Ok(control::tolerate(result, control::ALREADY_ABSENT)?)
    }
}

fn owned_by(message: &RouteNetlinkMessage, index: u32) -> Option<Address> {
    let (owner, address) = netlink_linux::parse_address_index(message)?;

    (owner == index).then_some(address)
}
