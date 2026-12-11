//! TOML decoder for the link spec.

use core::any::{Any, TypeId};

use reconcile_toml::specs::{SpecDecoder, SpecError};

use crate::model::LinkSpec;

/// Decoders exposed by the net-resource crate.
pub static DECODERS: [&dyn SpecDecoder; 1] = [&LINK_DECODER];

/// TOML decoder instance for [`LinkSpec`].
pub static LINK_DECODER: LinkDecoder = LinkDecoder;

/// TOML decoder for [`LinkSpec`].
pub struct LinkDecoder;

impl SpecDecoder for LinkDecoder {
    fn decode(&self, table: &toml::Table) -> Result<Box<dyn Any>, SpecError> {
        toml::Value::Table(table.clone())
            .try_into::<LinkSpec>()
            .map(|spec| -> Box<dyn Any> { Box::new(spec) })
            .map_err(|error| SpecError::new("spec", error.to_string()))
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<LinkSpec>()
    }
}
