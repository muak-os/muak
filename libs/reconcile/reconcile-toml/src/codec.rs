//! Codec turning TOML source into resource documents.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use reconcile_core::definition::{
    Cardinality, Definition, ValidationContext, ValidationError, ValidationErrors,
};
use reconcile_core::key::{Kind, Name};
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
    /// Returns [`CodecError`] when the source cannot be parsed, resolves to an unknown table or version, repeats a document or singleton kind, or fails decoding or validation.
    pub fn parse(&self, source: &str) -> Result<Vec<Document>, CodecError> {
        let root = toml::from_str::<Value>(source).map_err(|error| CodecError::Parse {
            message: error.to_string(),
        })?;
        let Value::Table(mut tables) = root else {
            return Err(CodecError::Parse {
                message: String::from("root is not a table"),
            });
        };
        let api_version = match tables.remove("api_version") {
            Some(Value::String(version)) => version,
            Some(_) => return Err(invalid("<root>", "api_version", "expected a string")),
            None => return Err(CodecError::MissingApiVersion),
        };
        let mut entries: Vec<(String, Value)> = tables.into_iter().collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0));

        let mut documents = Vec::new();
        let mut seen = BTreeSet::new();
        let mut singletons = BTreeSet::new();
        for (table, value) in entries {
            self.parse_table(
                &table,
                value,
                &api_version,
                &mut seen,
                &mut singletons,
                &mut documents,
            )?;
        }

        Ok(documents)
    }

    fn parse_table(
        &self,
        table: &str,
        value: Value,
        api_version: &str,
        seen: &mut BTreeSet<(Kind, Name)>,
        singletons: &mut BTreeSet<Kind>,
        documents: &mut Vec<Document>,
    ) -> Result<(), CodecError> {
        let definition = self.definition(table, api_version)?;
        let decoder = self.decoder(definition)?;

        match definition.cardinality() {
            Cardinality::Many => parse_many(definition, decoder, table, value, seen, documents),
            Cardinality::Single => parse_single(
                definition, decoder, table, value, seen, singletons, documents,
            ),
        }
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

fn parse_single(
    definition: &Definition,
    decoder: &dyn SpecDecoder,
    table: &str,
    value: Value,
    seen: &mut BTreeSet<(Kind, Name)>,
    singletons: &mut BTreeSet<Kind>,
    documents: &mut Vec<Document>,
) -> Result<(), CodecError> {
    if !singletons.insert(definition.kind()) {
        return Err(CodecError::DuplicateSingleton {
            kind: definition.kind(),
        });
    }
    documents.push(decode_entry(definition, decoder, table, value, seen)?);

    Ok(())
}

fn parse_many(
    definition: &Definition,
    decoder: &dyn SpecDecoder,
    table: &str,
    value: Value,
    seen: &mut BTreeSet<(Kind, Name)>,
    documents: &mut Vec<Document>,
) -> Result<(), CodecError> {
    let Value::Array(entries) = value else {
        return Err(invalid(table, "table", "expected an array of tables"));
    };

    for entry in entries {
        documents.push(decode_entry(definition, decoder, table, entry, seen)?);
    }

    Ok(())
}

fn decode_entry(
    definition: &Definition,
    decoder: &dyn SpecDecoder,
    table: &str,
    entry: Value,
    seen: &mut BTreeSet<(Kind, Name)>,
) -> Result<Document, CodecError> {
    let Value::Table(mut spec_table) = entry else {
        return Err(invalid(table, "table", "expected a table"));
    };
    let name_entry = spec_table
        .remove("name")
        .ok_or_else(|| CodecError::MissingField {
            document: table.to_owned(),
            field: "name",
        })?;
    let name = decode_name(table, &name_entry)?;

    if !seen.insert((definition.kind(), name)) {
        return Err(CodecError::Duplicate {
            kind: definition.kind(),
            name,
        });
    }

    let spec = decoder
        .decode(&spec_table)
        .map_err(|errors| CodecError::Invalid {
            document: identity(definition, name),
            errors,
        })?;
    definition
        .validate(spec.as_ref(), &ValidationContext::new(name))
        .map_err(|errors| CodecError::Invalid {
            document: identity(definition, name),
            errors,
        })?;

    Ok(Document {
        api_version: definition.api_version(),
        kind: definition.kind(),
        name,
        spec,
    })
}

fn decode_name(table: &str, value: &Value) -> Result<Name, CodecError> {
    let value = value
        .as_str()
        .ok_or_else(|| invalid(table, "name", "expected a string"))?;

    Name::new(value).map_err(|error| invalid(table, "name", error.to_string()))
}

fn identity(definition: &Definition, name: Name) -> String {
    format!("{} {}", definition.kind(), name)
}

fn invalid(document: &str, field: impl Into<String>, reason: impl Into<String>) -> CodecError {
    let error = ValidationError::new(FieldPath::owned(field), Reason::owned(reason));

    CodecError::Invalid {
        document: document.to_owned(),
        errors: ValidationErrors::from(error),
    }
}
