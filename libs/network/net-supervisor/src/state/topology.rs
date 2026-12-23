//! Link inventory and the topology maps derived from link events.

use std::collections::{HashMap, HashSet};

use netmodel::{Link, LinkId, Name};

/// Link inventory plus the maps the supervisor derives from link events.
#[derive(Debug, Default)]
pub(crate) struct Topology {
    pub(crate) links: Vec<Link>,
    pub(crate) known: HashSet<Name>,
    pub(crate) physical: HashSet<Name>,
    pub(crate) snapshots: HashMap<Name, iface::Snapshot>,
    pub(crate) owners: HashMap<Name, Name>,
    pub(crate) enslaved: HashMap<Name, Name>,
    pub(crate) bond_active: HashMap<Name, Option<LinkId>>,
}

impl Topology {
    /// Forgets every link, map, and snapshot.
    pub(crate) fn reset(&mut self) {
        self.links.clear();
        self.known.clear();
        self.physical.clear();
        self.snapshots.clear();
        self.owners.clear();
        self.enslaved.clear();
        self.bond_active.clear();
    }
}
