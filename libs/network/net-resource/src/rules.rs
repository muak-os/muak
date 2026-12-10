//! Validation rules for the link spec.

use core::any::Any;

use reconcile_core::definition::{ValidationContext, ValidationError};
use reconcile_core::text::{FieldPath, Reason};

use crate::model::LinkSpec;

const MTU_MIN: u32 = 576;
const MTU_MAX: u32 = 0xFFFF;

/// Validates a link spec against its name context.
///
/// # Errors
///
/// Returns [`ValidationError`] when the spec is the wrong type, the name is not
/// a valid interface name, or the `mtu` is outside `576..=65535`.
pub fn link(spec: &dyn Any, context: &ValidationContext) -> Result<(), ValidationError> {
    let spec = spec
        .downcast_ref::<LinkSpec>()
        .ok_or_else(|| ValidationError::new(FieldPath::new("spec"), Reason::new("TypeMismatch")))?;

    netmodel::Name::new(context.name.as_str()).map_err(|_error| {
        ValidationError::new(FieldPath::new("name"), Reason::new("InvalidInterfaceName"))
    })?;

    if let Some(mtu) = spec.mtu
        && !(MTU_MIN..=MTU_MAX).contains(&mtu)
    {
        return Err(ValidationError::new(
            FieldPath::new("mtu"),
            Reason::new("OutOfRange"),
        ));
    }

    Ok(())
}
