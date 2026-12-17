//! Composition root for the resource kinds registered from the network domain.

use network::{LINK, LINK_DECODER, LINK_JSON};
use reconcile_api::codec::KindJson;
use reconcile_core::definition::Definition;
use reconcile_core::registry::Registry;
use reconcile_toml::specs::SpecDecoder;

/// Resource definitions registered by the daemon.
pub static DEFINITIONS: [Definition; 1] = [LINK];

/// JSON codecs matching [`DEFINITIONS`].
pub static JSON_CODECS: [&'static dyn KindJson; 1] = [&LINK_JSON];

/// TOML spec decoders matching [`DEFINITIONS`].
pub static TOML_DECODERS: [&'static dyn SpecDecoder; 1] = [&LINK_DECODER];

/// Builds the registry over [`DEFINITIONS`].
#[must_use = "the registry must be stored or used"]
pub const fn registry() -> Registry {
    Registry::new(&DEFINITIONS)
}
