//! Link port implementation for the deterministic mock runtime.

use super::{Mock, State};
use crate::Link;
use crate::error::Result;

impl Link for Mock {
    fn delete(&self, name: &netmodel::Name) -> impl Future<Output = Result<()>> + Send {
        self.write(|state| delete(state, name));

        core::future::ready(Ok(()))
    }

    fn detach(&self, port: &netmodel::Name) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| detach(state, port)))
    }

    fn ensure_link(
        &self,
        name: &netmodel::Name,
        spec: netmodel::LinkSpec,
    ) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| ensure(state, name, spec)))
    }

    fn link(
        &self,
        name: &netmodel::Name,
    ) -> impl Future<Output = Result<Option<netmodel::Link>>> + Send {
        core::future::ready(Ok(
            self.read(|state| state.links.iter().find(|link| &link.name == name).cloned())
        ))
    }

    fn links(&self) -> impl Future<Output = Result<Vec<netmodel::Link>>> + Send {
        core::future::ready(Ok(self.read(|state| state.links.clone())))
    }

    fn set_down(&self, name: &netmodel::Name) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| set_state(state, name, netmodel::LinkState::Down)))
    }

    fn set_master(
        &self,
        port: &netmodel::Name,
        master: &netmodel::Name,
    ) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| set_master(state, port, master)))
    }

    fn set_mtu(&self, name: &netmodel::Name, mtu: u32) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| set_mtu(state, name, mtu)))
    }

    fn set_up(&self, name: &netmodel::Name) -> impl Future<Output = Result<()>> + Send {
        core::future::ready(self.write(|state| set_admin_up(state, name)))
    }
}

fn delete(state: &mut State, name: &netmodel::Name) {
    state.links.retain(|link| &link.name != name);
    state.bridges.retain(|entry| &entry.0 != name);
    state.vlans.retain(|entry| &entry.0 != name);
    state.bonds.retain(|entry| &entry.0 != name);
    state.addresses.retain(|entry| &entry.0 != name);
    state.default_routes.retain(|entry| &entry.0 != name);
}

fn detach(state: &mut State, port: &netmodel::Name) -> Result<()> {
    let link = state
        .links
        .iter_mut()
        .find(|link| &link.name == port)
        .ok_or_else(super::not_found)?;
    link.master = None;

    Ok(())
}

fn ensure(state: &mut State, name: &netmodel::Name, spec: netmodel::LinkSpec) -> Result<()> {
    if state.links.iter().any(|link| &link.name == name) {
        return Ok(());
    }

    let (bond, kind) = match spec {
        netmodel::LinkSpec::Dummy => (None, netmodel::LinkKind::Dummy),
        netmodel::LinkSpec::Bridge { stp } => {
            state.bridges.push((*name, stp));
            (None, netmodel::LinkKind::Bridge)
        }
        netmodel::LinkSpec::Vlan { parent, id } => {
            if !state.links.iter().any(|link| link.name == parent) {
                return Err(super::not_found());
            }
            state.vlans.push((*name, parent, id));
            (None, netmodel::LinkKind::Vlan)
        }
        netmodel::LinkSpec::Bond { options } => {
            state.bonds.push((*name, options));
            (
                Some(netmodel::bond::State { active: None }),
                netmodel::LinkKind::Bond,
            )
        }
    };
    create_virtual(state, name, bond, kind);

    Ok(())
}

fn create_virtual(
    state: &mut State,
    name: &netmodel::Name,
    bond: Option<netmodel::bond::State>,
    kind: netmodel::LinkKind,
) {
    let id = netmodel::LinkId::new(state.next_link_id);
    state.next_link_id = state.next_link_id.wrapping_add(1);
    let link_state = netmodel::LinkState::Down;
    state.links.push(netmodel::Link {
        name: *name,
        id,
        mac: mac::Mac::default(),
        mtu: 1500,
        admin: link_state.admin(),
        carrier: link_state.carrier(),
        kind,
        master: None,
        bond,
    });
}

fn set_admin_up(state: &mut State, name: &netmodel::Name) -> Result<()> {
    let link = state
        .links
        .iter_mut()
        .find(|link| &link.name == name)
        .ok_or_else(super::not_found)?;
    link.admin = netmodel::AdminState::Up;

    Ok(())
}

fn set_state(
    state: &mut State,
    name: &netmodel::Name,
    new_state: netmodel::LinkState,
) -> Result<()> {
    let link = state
        .links
        .iter_mut()
        .find(|link| &link.name == name)
        .ok_or_else(super::not_found)?;
    link.admin = new_state.admin();
    link.carrier = new_state.carrier();

    Ok(())
}

fn set_master(state: &mut State, port: &netmodel::Name, master: &netmodel::Name) -> Result<()> {
    let master_id = state
        .links
        .iter()
        .find(|link| &link.name == master)
        .map(|link| link.id)
        .ok_or_else(super::not_found)?;
    let link = state
        .links
        .iter_mut()
        .find(|link| &link.name == port)
        .ok_or_else(super::not_found)?;
    link.master = Some(master_id);

    Ok(())
}

fn set_mtu(state: &mut State, name: &netmodel::Name, mtu: u32) -> Result<()> {
    let link = state
        .links
        .iter_mut()
        .find(|link| &link.name == name)
        .ok_or_else(super::not_found)?;
    link.mtu = mtu;

    Ok(())
}
