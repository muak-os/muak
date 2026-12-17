//! Composition root for the resource kinds the daemon registers.

use reconcile_api::codec::KindJson;
use reconcile_core::definition::Definition;
use reconcile_core::registry::Registry;
use reconcile_toml::specs::SpecDecoder;

/// Resource definitions registered by the daemon; empty until `net-resource` registers `Link`.
pub static DEFINITIONS: [Definition; 0] = [];

/// JSON codecs matching [`DEFINITIONS`]; empty until `net-resource` registers `LinkJson`.
pub static JSON_CODECS: [&'static dyn KindJson; 0] = [];

/// TOML spec decoders matching [`DEFINITIONS`]; empty until `net-resource` registers `LinkDecoder`.
pub static TOML_DECODERS: [&'static dyn SpecDecoder; 0] = [];

/// Builds the registry over [`DEFINITIONS`].
#[must_use = "the registry must be stored or used"]
pub const fn registry() -> Registry {
    Registry::new(&DEFINITIONS)
}
