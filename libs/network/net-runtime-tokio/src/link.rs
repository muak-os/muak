//! Link control port over rtnetlink.

use net_sys_linux::error::NetSysError;
use netmodel::Name;
use rustix::io::Errno;

use crate::error::TokioError;

impl net_runtime::Link for super::Tokio {
    async fn delete(&self, name: &Name) -> net_runtime::error::Result<()> {
        let index = match net_sys_linux::index::resolve(name) {
            Ok(index) => index,
            Err(NetSysError::NotFound(_)) => {
                self.indices.forget(name).await;
                return Ok(());
            }
            Err(error) => return Err(TokioError::from(error).into()),
        };

        let result = crate::control::tolerate(
            crate::control::execute(&self.link, netlink_linux::request::delete_link(index)).await,
            crate::control::ALREADY_ABSENT,
        );
        self.indices.forget(name).await;

        Ok(result?)
    }

    async fn detach(&self, port: &Name) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(port).await.map_err(TokioError::from)?;
        let result =
            crate::control::execute(&self.link, netlink_linux::request::detach(index)).await;

        Ok(crate::control::forget_absent(&self.indices, port, result).await?)
    }

    async fn ensure_link(
        &self,
        name: &Name,
        spec: netmodel::LinkSpec,
    ) -> net_runtime::error::Result<()> {
        match net_sys_linux::index::resolve(name) {
            Ok(_) => return Ok(()),
            Err(NetSysError::NotFound(_)) => {}
            Err(error) => return Err(TokioError::from(error).into()),
        }

        let message = match spec {
            netmodel::LinkSpec::Dummy => netlink_linux::request::create_dummy(name),
            netmodel::LinkSpec::Bridge { stp } => netlink_linux::request::create_bridge(name, stp),
            netmodel::LinkSpec::Vlan { parent, id } => {
                let parent = self
                    .indices
                    .resolve(&parent)
                    .await
                    .map_err(TokioError::from)?;
                netlink_linux::request::create_vlan(name, parent, id)
            }
            netmodel::LinkSpec::Bond { options } => {
                let primary = resolve_primary(&self.indices, options.primary).await?;
                netlink_linux::request::create_bond(name, options, primary)
            }
        };

        Ok(crate::control::execute(&self.link, message).await?)
    }

    async fn link(&self, name: &Name) -> net_runtime::error::Result<Option<netmodel::Link>> {
        let index = match self.indices.resolve(name).await {
            Ok(index) => index,
            Err(NetSysError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(TokioError::from(error).into()),
        };
        let replies = match crate::control::collect(
            &self.link,
            netlink_linux::request::get_link(index),
        )
        .await
        {
            Ok(replies) => replies,
            Err(TokioError::Io(error))
                if error.raw_os_error() == Some(Errno::NODEV.raw_os_error()) =>
            {
                self.indices.forget(name).await;
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };

        Ok(replies.iter().find_map(netlink_linux::parse::link))
    }

    async fn links(&self) -> net_runtime::error::Result<Vec<netmodel::Link>> {
        Ok(crate::control::links(&self.link).await?)
    }

    async fn set_down(&self, name: &Name) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(name).await.map_err(TokioError::from)?;
        let result =
            crate::control::execute(&self.link, netlink_linux::request::set_link_down(index)).await;

        Ok(crate::control::forget_absent(&self.indices, name, result).await?)
    }

    async fn set_master(&self, port: &Name, master: &Name) -> net_runtime::error::Result<()> {
        let port_index = self.indices.resolve(port).await.map_err(TokioError::from)?;
        let master_index = self
            .indices
            .resolve(master)
            .await
            .map_err(TokioError::from)?;
        let result = crate::control::execute(
            &self.link,
            netlink_linux::request::set_master(port_index, master_index),
        )
        .await;

        match result {
            Err(TokioError::Io(error)) if crate::control::is_missing(&error) => {
                self.indices.forget(port).await;
                self.indices.forget(master).await;
                Err(TokioError::from(NetSysError::NotFound(*port)).into())
            }
            other => Ok(other?),
        }
    }

    async fn set_mtu(&self, name: &Name, mtu: u32) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(name).await.map_err(TokioError::from)?;
        let result =
            crate::control::execute(&self.link, netlink_linux::request::set_mtu(index, mtu)).await;

        Ok(crate::control::forget_absent(&self.indices, name, result).await?)
    }

    async fn set_up(&self, name: &Name) -> net_runtime::error::Result<()> {
        let index = self.indices.resolve(name).await.map_err(TokioError::from)?;
        let result =
            crate::control::execute(&self.link, netlink_linux::request::set_link_up(index)).await;

        Ok(crate::control::forget_absent(&self.indices, name, result).await?)
    }
}

async fn resolve_primary(
    indices: &crate::cache::Index,
    primary: Option<Name>,
) -> net_runtime::error::Result<Option<u32>> {
    let Some(primary) = primary else {
        return Ok(None);
    };
    match indices.resolve(&primary).await {
        Ok(index) => Ok(Some(index)),
        Err(NetSysError::NotFound(_)) => Ok(None),
        Err(error) => Err(TokioError::from(error).into()),
    }
}
