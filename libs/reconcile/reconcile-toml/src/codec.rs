//! Codec turning TOML source into resource documents.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use reconcile_core::definition::{
    Definition, ValidationContext, ValidationError, ValidationErrors,
};
use reconcile_core::key::{DEFAULT_NAMESPACE, Kind, Name};
use reconcile_core::registry::Registry;
use reconcile_core::text::{FieldPath, Reason};
use reconcile_store::document::Document;
use toml::Value;

use crate::errors::CodecError;
use crate::specs::SpecDecoder;

/// TOML codec bound to a registry and a set of spec decoders.
#[derive(Clone, Copy)]
pub struct Codec {
    registry: Registry,
    decoders: &'static [&'static dyn SpecDecoder],
}

impl Codec {
    /// Builds a codec over a registry and a static decoder set.
    #[must_use = "the codec must be stored or used"]
    pub const fn new(registry: Registry, decoders: &'static [&'static dyn SpecDecoder]) -> Self {
        Self { registry, decoders }
    }

    /// Parses resource documents from TOML source.
    ///
    /// # Errors
    ///
    /// Returns [`CodecError`] when the source cannot be parsed, resolves to an unknown table or version, repeats a document, or fails decoding or validation.
    pub fn parse(&self, source: &str) -> Result<Vec<Document>, CodecError> {
        let root = toml::from_str::<Value>(source).map_err(|error| CodecError::Parse {
            message: error.to_string(),
        })?;
        let Value::Table(tables) = root else {
            return Err(CodecError::Parse {
                message: String::from("root is not a table"),
            });
        };
        let api_version = tables
            .get("api_version")
            .ok_or(CodecError::MissingApiVersion)?
            .as_str()
            .ok_or_else(|| invalid("<root>", "api_version", "expected a string"))?;

        let mut documents = Vec::new();
        let mut seen = BTreeSet::new();

        for (table, value) in tables
            .iter()
            .filter(|entry| entry.0.as_str() != "api_version")
        {
            self.parse_table(table, value, api_version, &mut seen, &mut documents)?;
        }

        Ok(documents)
    }

    fn parse_table(
        &self,
        table: &str,
        value: &Value,
        api_version: &str,
        seen: &mut BTreeSet<(Kind, Name)>,
        documents: &mut Vec<Document>,
    ) -> Result<(), CodecError> {
        let definition = self.definition(table, api_version)?;
        let decoder = self.decoder(definition)?;
        let entries = value
            .as_array()
            .ok_or_else(|| invalid(table, "table", "expected an array of tables"))?;

        for entry in entries {
            documents.push(decode_entry(definition, decoder, table, entry, seen)?);
        }

        Ok(())
    }

    fn definition(
        &self,
        table: &str,
        api_version: &str,
    ) -> Result<&'static Definition, CodecError> {
        let definition = self
            .registry
            .by_name(table)
            .ok_or_else(|| CodecError::UnknownTable {
                table: table.to_owned(),
            })?;

        if definition.api_version().as_str() != api_version {
            return Err(CodecError::UnknownVersion {
                table: table.to_owned(),
                api_version: api_version.to_owned(),
            });
        }

        Ok(definition)
    }

    fn decoder(&self, definition: &Definition) -> Result<&'static dyn SpecDecoder, CodecError> {
        self.decoders
            .iter()
            .copied()
            .find(|decoder| decoder.type_id() == definition.spec_type())
            .ok_or(CodecError::NoDecoder {
                kind: definition.kind(),
            })
    }
}

fn decode_entry(
    definition: &Definition,
    decoder: &dyn SpecDecoder,
    table: &str,
    entry: &Value,
    seen: &mut BTreeSet<(Kind, Name)>,
) -> Result<Document, CodecError> {
    let spec_table = entry
        .as_table()
        .ok_or_else(|| invalid(table, "table", "expected a table"))?;
    let name = decode_name(table, spec_table)?;

    if !seen.insert((definition.kind(), name)) {
        return Err(CodecError::Duplicate {
            kind: definition.kind(),
            name,
        });
    }

    let mut spec_table = spec_table.clone();
    spec_table.remove("name");
    let spec = decoder.decode(&spec_table).map_err(|error| {
        invalid(
            &format!("{} {}", definition.kind(), name),
            error.field,
            error.reason,
        )
    })?;
    definition
        .validate(
            spec.as_ref(),
            &ValidationContext::new(DEFAULT_NAMESPACE, name),
        )
        .map_err(|errors| CodecError::Invalid {
            document: format!("{} {}", definition.kind(), name),
            errors,
        })?;

    Ok(Document {
        api_version: definition.api_version(),
        kind: definition.kind(),
        name,
        spec,
    })
}

fn decode_name(table: &str, spec_table: &toml::Table) -> Result<Name, CodecError> {
    let value = spec_table
        .get("name")
        .ok_or_else(|| CodecError::MissingField {
            document: table.to_owned(),
            field: "name",
        })?
        .as_str()
        .ok_or_else(|| invalid(table, "name", "expected a string"))?;

    Name::new(value).map_err(|error| invalid(table, String::from("name"), error.to_string()))
}

fn invalid(document: &str, field: impl Into<String>, reason: impl Into<String>) -> CodecError {
    let error = ValidationError::new(FieldPath::owned(field), Reason::owned(reason));

    CodecError::Invalid {
        document: document.to_owned(),
        errors: ValidationErrors::from(error),
    }
}
