//! Reconcile resource kind for network links.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod codec;
pub mod rules;
mod toml_decode;

use core::any::{Any, TypeId};

use reconcile_api::codec::KindJson;
use reconcile_core::definition::{ColumnValue, Definition, PrintColumn, ValidationErrors};
use reconcile_core::key::{ApiVersion, Kind};
use reconcile_core::meta::Meta;
use reconcile_core::resource::Resource;
use reconcile_core::spec::Conditioned;
use reconcile_core::{condition, impl_any_resource};
use reconcile_toml::specs::SpecDecoder;
use serde_json::Value;

/// Definition of the `Link` kind.
pub const LINK: Definition = Definition::for_conditioned::<Link>(
    ApiVersion::new("muak.dev/v1"),
    Kind::new("Link"),
    "links",
    "link",
    rules::link,
)
.with_short_names(&["ln"])
.with_columns(&COLUMNS)
.with_status();

static COLUMNS: [PrintColumn; 2] = [
    PrintColumn::new("Ready", ready_column),
    PrintColumn::new("Admin", admin_column),
];

/// Static TOML decoder for the `Link` kind.
pub static LINK_DECODER: LinkDecoder = LinkDecoder;

/// TOML decoders registered for the `Link` kind.
pub static DECODERS: [&'static dyn SpecDecoder; 1] = [&LINK_DECODER];

/// Static JSON codec for the `Link` kind.
pub static LINK_JSON: LinkJson = LinkJson;

/// JSON codecs registered for the `Link` kind.
pub static CODECS: [&'static dyn KindJson; 1] = [&LINK_JSON];

/// Desired state of a link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkSpec {
    /// Kind of link to create.
    pub type_: LinkType,
    /// Whether the link is administratively up.
    pub up: bool,
    /// Requested maximum transmission unit.
    pub mtu: Option<u32>,
}

/// Kind of link a [`LinkSpec`] describes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkType {
    /// Dummy interface.
    #[default]
    Dummy,
}

/// Observed state of a link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStatus {
    /// Whether the link is ready.
    pub ready: bool,
    /// Whether the link is administratively up.
    pub admin: bool,
    /// Current maximum transmission unit.
    pub mtu: Option<u32>,
    /// Conditions attached to the status.
    pub conditions: condition::Set,
}

impl Conditioned for LinkStatus {
    fn conditions(&self) -> &condition::Set {
        &self.conditions
    }

    fn conditions_mut(&mut self) -> &mut condition::Set {
        &mut self.conditions
    }
}

/// A network link resource.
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

impl_any_resource!(Link);

/// TOML decoder for [`LinkSpec`].
pub struct LinkDecoder;

impl SpecDecoder for LinkDecoder {
    fn decode(&self, table: &toml::Table) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        toml_decode::decode(table)
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<LinkSpec>()
    }
}

/// JSON codec for [`LinkSpec`] and [`LinkStatus`].
pub struct LinkJson;

impl KindJson for LinkJson {
    fn decode_spec(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        codec::decode_spec(value)
    }

    fn decode_status(&self, value: &Value) -> Result<Box<dyn Any + Send + Sync>, ValidationErrors> {
        codec::decode_status(value)
    }

    fn encode_spec(&self, spec: &(dyn Any + Send + Sync)) -> Option<Value> {
        codec::encode_spec(spec)
    }

    fn encode_status(&self, status: &(dyn Any + Send + Sync)) -> Option<Value> {
        codec::encode_status(status)
    }

    fn spec_type(&self) -> TypeId {
        TypeId::of::<LinkSpec>()
    }

    fn status_type(&self) -> TypeId {
        TypeId::of::<LinkStatus>()
    }
}

fn ready_column(_spec: &(dyn Any + Send + Sync), status: &(dyn Any + Send + Sync)) -> ColumnValue {
    let ready = status
        .downcast_ref::<LinkStatus>()
        .is_some_and(|status| status.ready);

    ColumnValue::Bool(ready)
}

fn admin_column(_spec: &(dyn Any + Send + Sync), status: &(dyn Any + Send + Sync)) -> ColumnValue {
    let admin = status
        .downcast_ref::<LinkStatus>()
        .is_some_and(|status| status.admin);

    ColumnValue::Bool(admin)
}

#[cfg(test)]
mod tests {
    use reconcile_core::condition::{Condition, Set, State, Type};
    use reconcile_core::definition::{ColumnValue, Definition, ValidationContext};
    use reconcile_core::key::{ApiVersion, Kind, Name};
    use reconcile_core::meta::{Generation, Timestamp};
    use reconcile_core::registry::Registry;
    use reconcile_core::spec::Conditioned as _;
    use reconcile_core::text::{Message, Reason};

    use super::{LINK, LinkSpec, LinkStatus, LinkType};

    static DEFINITIONS: [Definition; 1] = [LINK];

    fn condition() -> Condition {
        Condition {
            type_: Type::READY,
            status: State::True,
            reason: Reason::new("Ready"),
            message: Message::new("link is ready"),
            observed_generation: Generation::new(1),
            last_transition_time: Timestamp::new(5),
        }
    }

    #[test]
    fn definition_lookup_finds_link_by_every_name() {
        // ARRANGE
        let registry = Registry::new(&DEFINITIONS);
        let api_version = ApiVersion::new("muak.dev/v1");
        let kind = Kind::new("Link");

        // ACT
        let by_kind = registry.by_kind(api_version, kind);
        let by_plural = registry.by_name("links");
        let by_singular = registry.by_name("link");
        let by_short = registry.by_name("ln");

        // ASSERT
        assert_eq!(by_kind.map(Definition::kind), Some(kind));
        assert_eq!(by_plural.map(Definition::plural), Some("links"));
        assert_eq!(by_singular.map(Definition::singular), Some("link"));
        assert_eq!(by_short.map(Definition::plural), Some("links"));
        assert!(by_kind.is_some_and(Definition::status));
        let names: Vec<_> = LINK
            .print_columns()
            .iter()
            .map(|column| column.name)
            .collect();
        assert_eq!(names, vec!["Ready", "Admin"]);
    }

    #[test]
    fn print_columns_read_status_booleans() {
        // ARRANGE
        let spec = LinkSpec::default();
        let status = LinkStatus {
            ready: true,
            admin: false,
            mtu: Some(1500),
            conditions: Set::default(),
        };
        let mut columns = LINK.print_columns().iter();
        let ready_column = columns.next().unwrap();
        let admin_column = columns.next().unwrap();

        // ACT
        let ready = (ready_column.value)(&spec, &status);
        let admin = (admin_column.value)(&spec, &status);

        // ASSERT
        assert_eq!(ready, ColumnValue::Bool(true));
        assert_eq!(admin, ColumnValue::Bool(false));
    }

    #[test]
    fn print_columns_fall_back_on_status_type_mismatch() {
        // ARRANGE
        let spec = LinkSpec::default();
        let wrong: u32 = 0;
        let mut columns = LINK.print_columns().iter();
        let ready_column = columns.next().unwrap();
        let admin_column = columns.next().unwrap();

        // ACT
        let ready = (ready_column.value)(&spec, &wrong);
        let admin = (admin_column.value)(&spec, &wrong);

        // ASSERT
        assert_eq!(ready, ColumnValue::Bool(false));
        assert_eq!(admin, ColumnValue::Bool(false));
    }

    #[test]
    fn status_implements_conditioned() {
        // ARRANGE
        let mut status = LinkStatus::default();

        // ACT
        status
            .conditions_mut()
            .set(condition(), Timestamp::new(5))
            .unwrap();
        let conditions: &Set = status.conditions();
        let hooked = LINK.conditions(&status);

        // ASSERT
        assert_eq!(conditions.len(), 1);
        assert_eq!(
            hooked
                .and_then(|set| set.get(Type::READY))
                .map(|found| found.status),
            Some(State::True)
        );
    }

    #[test]
    fn definition_validation_uses_link_rules() {
        // ARRANGE
        let context = ValidationContext::new(Name::new("eth0").unwrap());
        let valid = LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu: Some(1500),
        };
        let invalid = LinkSpec {
            type_: LinkType::Dummy,
            up: true,
            mtu: Some(100),
        };

        // ACT
        let accepted = LINK.validate(&valid, &context);
        let rejected = LINK.validate(&invalid, &context);

        // ASSERT
        assert_eq!(accepted, Ok(()));
        let errors = rejected.expect_err("invalid mtu");
        assert_eq!(errors.len(), 1);
        let error = errors.iter().next().unwrap();
        assert_eq!(error.field.as_str(), "mtu");
        assert_eq!(error.reason.as_str(), "OutOfRange");
    }
}
