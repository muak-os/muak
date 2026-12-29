//! Opt-in UNIX socket declarations, validation, and binding.

mod bind;
mod parse;
mod validate;

pub(crate) use bind::{Bound, bind};
pub(crate) use parse::Declaration;
pub(crate) use validate::{validate, validate_reserved, validate_unique_paths};
