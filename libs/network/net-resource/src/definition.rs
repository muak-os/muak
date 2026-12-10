//! Static definition and print columns for the link kind.

use core::any::{Any, TypeId};

use reconcile_core::any::Factory;
use reconcile_core::definition::{ColumnValue, Definition, PrintColumn};
use reconcile_core::key::{ApiVersion, Kind};

use crate::model::{Link, LinkSpec, LinkStatus};
use crate::rules;

/// Static definition of the link kind.
pub const LINK: Definition = Definition {
    api_version: ApiVersion::new("muak.dev/v1"),
    kind: Kind::new("Link"),
    plural: "links",
    singular: "link",
    short_names: &["ln"],
    spec_type: TypeId::of::<LinkSpec>(),
    status_type: TypeId::of::<LinkStatus>(),
    make: <Link as Factory>::make,
    set_spec: <Link as Factory>::set_spec,
    set_status: <Link as Factory>::set_status,
    validate: rules::link,
    print_columns: &[
        PrintColumn::new("Ready", ready_column),
        PrintColumn::new("Admin", admin_column),
    ],
    status: true,
    deprecated: false,
};

/// Definitions exposed by the net-resource crate.
pub static DEFINITIONS: &[Definition] = &[LINK];

fn ready_column(value: &dyn Any) -> ColumnValue {
    value
        .downcast_ref::<LinkStatus>()
        .map_or(ColumnValue::Text("?"), |status| {
            ColumnValue::Bool(status.ready)
        })
}

fn admin_column(value: &dyn Any) -> ColumnValue {
    value
        .downcast_ref::<LinkStatus>()
        .map_or(ColumnValue::Text("?"), |status| {
            ColumnValue::Bool(status.admin)
        })
}
