//! Link resource model: typed kind, spec, and status.

use reconcile_core::condition::Set;
use reconcile_core::key::Kind;
use reconcile_core::meta::Meta;
use reconcile_core::resource::Resource;
use reconcile_core::spec::Conditioned;
use serde::{Deserialize, Serialize};

/// Kind of a link the resource can describe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// A dummy link.
    #[default]
    Dummy,
}

/// Desired state of a link.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkSpec {
    /// Kind of the link to create.
    pub kind: LinkKind,
    /// Whether the link is administratively up.
    #[serde(default)]
    pub up: bool,
    /// Maximum transmission unit in bytes.
    pub mtu: Option<u32>,
}

/// Observed state of a link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStatus {
    /// Whether the link exists in the kernel.
    pub ready: bool,
    /// Whether the link is administratively up.
    pub admin: bool,
    /// Maximum transmission unit reported by the kernel.
    pub mtu: Option<u32>,
    /// Conditions reported for the link.
    pub conditions: Set,
}

impl Conditioned for LinkStatus {
    fn conditions(&self) -> &Set {
        &self.conditions
    }

    fn conditions_mut(&mut self) -> &mut Set {
        &mut self.conditions
    }
}

/// A link resource with metadata, desired state, and observed state.
#[derive(Clone, Debug)]
pub struct Link {
    meta: Meta,
    spec: LinkSpec,
    status: LinkStatus,
}

impl Resource for Link {
    const KIND: Kind = Kind::new("Link");

    type Spec = LinkSpec;
    type Status = LinkStatus;

    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn meta_mut(&mut self) -> &mut Meta {
        &mut self.meta
    }

    fn new(meta: Meta, spec: Self::Spec, status: Self::Status) -> Self {
        Self { meta, spec, status }
    }

    fn spec(&self) -> &Self::Spec {
        &self.spec
    }

    fn spec_mut(&mut self) -> &mut Self::Spec {
        &mut self.spec
    }

    fn status(&self) -> &Self::Status {
        &self.status
    }

    fn status_mut(&mut self) -> &mut Self::Status {
        &mut self.status
    }
}

reconcile_core::impl_any_resource!(Link);
