//! Opt-in UNIX socket declarations, validation, and binding.

mod bind;
mod parse;
mod validate;

pub(crate) use bind::{Bound, bind, remove_created};
pub(crate) use parse::Declaration;
pub(crate) use validate::{Conflict, conflicts, validate, validate_reserved};
