//! Code generator for Rust wire types from reconcile definition schemas.
//!
//! The generator emits deterministic Rust modules containing serde wire structs,
//! string enums, standard status conditions, and identity constants for every
//! selected kind in a `definition.toml` document. Schema `integer` maps to
//! `i64`, `number` maps to `f64`, and `boolean` maps to `bool`.
//!
//! # Generated output
//!
//! Output is a standalone generated Rust module file using inner `//!` module
//! documentation. Include it at module scope with `mod generated;`,
//! `#[path = "..."] mod generated;`, or `include!` at module scope; do not paste
//! it below existing items because inner doc comments must stay at the top of
//! their module. Consumer crates require `serde` with derive support and
//! `serde_json`. Generated types enforce structure only: validation constraints
//! such as ranges, lengths, `not`, and `const` stay server-side.
//!
//! # Library usage
//!
//! Call [`generate`] with definition TOML source or [`generate_file`] with a
//! path, optionally passing a selector matching the kind, plural, singular, or
//! short alias.
//!
//! ```text
//! let source = reconcile_codegen::generate_file("definition.toml", Some("Link"))?;
//! ```
//!
//! # Command line usage
//!
//! ```text
//! reconcile-codegen --file definition.toml [--kind Link]
//! ```
//!
//! The CLI writes the standalone module to stdout; invalid or non-UTF-8 flags
//! fail with a clear error and non-zero exit code. `--file` accepts non-UTF-8
//! paths via its separate argument form.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

mod context;
mod default_array;
mod default_json;
mod default_object;
mod default_scalar;
mod default_value;
mod enumeration;
mod error;
mod field;
mod ident;
mod input;
mod literal;
mod object;
mod render;
mod schema_util;
mod select;
mod standard;
mod types;

use std::path::Path;

/// Failure parsing a definition or generating Rust code from its schemas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenError {
    /// Source definition file path when known.
    pub file: Option<String>,
    /// Resource kind when known.
    pub kind: Option<String>,
    /// Definition field, document context, or selector.
    pub field: String,
    /// Nested schema path or definition context.
    pub path: String,
    /// Human readable failure description.
    pub message: String,
}

#[cfg(doctest)]
#[doc = include_str!("../tests/roundtrip.md")]
pub struct RoundtripDoctests;

/// Generates Rust wire types from a definition TOML source.
///
/// # Errors
///
/// Returns [`CodegenError`] for malformed TOML, invalid definitions, unknown or
/// ambiguous selectors, unsupported schema constructs, or generated type,
/// field, default function, or module name collisions.
pub fn generate(source: &str, selector: Option<&str>) -> Result<String, CodegenError> {
    let docs = input::parse(source)?;
    let selected = select::resolve(&docs, selector)?;

    render::document(&selected)
}

/// Generates Rust wire types from a definition TOML file.
///
/// # Errors
///
/// Returns [`CodegenError`] when the file cannot be read, parsed, or generated.
pub fn generate_file<P: AsRef<Path>>(
    path: P,
    selector: Option<&str>,
) -> Result<String, CodegenError> {
    let path = path.as_ref();
    let source = std::fs::read_to_string(path).map_err(|error| CodegenError::io(path, &error))?;

    generate(&source, selector).map_err(|error| error.with_file(path))
}
