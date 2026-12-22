use firmware::error::FirmwareError;
use firmware::variable::{Id, Store};

use super::{SigningAuthority, write_signed_variable};
use crate::error::Result;
use crate::keys::hierarchy;

pub(super) fn delete_signed_variable<S: Store<Error = FirmwareError>>(
    store: &S,
    id: Id,
    hierarchy: &hierarchy::Bundle,
    authority: SigningAuthority,
    context: &'static str,
) -> Result<()> {
    if !store.exists(&id) {
        return Ok(());
    }

    write_signed_variable(store, id, &[], hierarchy, authority, context)
}
