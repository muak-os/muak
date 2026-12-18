//! Content-type dispatch, document validation, and atomic apply execution.

use alloc::collections::BTreeSet;

use reconcile_core::failure::ValidationErrors;
use reconcile_core::meta::{ResourceDocument, ResourceKey};
use reconcile_core::name::Name;
use reconcile_core::registry::Registry;
use reconcile_toml::failure::ResourceFileError;
use serde_json::Value;

use crate::api::Api;
use crate::errors::{ApiError, field_error, invalid_name};
use crate::{parse, wire};

/// Supported apply request body formats.
pub(crate) enum Format {
    /// JSON array of resource documents.
    Json,
    /// TOML resource instance document.
    Toml,
}

/// Parses and applies one JSON or TOML apply request.
pub(crate) fn run(api: &Api, content_type: Option<&str>, body: &[u8]) -> Result<Value, ApiError> {
    api.check_body_size(body)?;
    let documents = match format_for(content_type)? {
        Format::Json => resolve_json(api.registry(), parse::apply_json(body)?)?,
        Format::Toml => parse_toml(api, body)?,
    };
    let documents = validate_documents(api.registry(), documents)?;
    let mut store = api.lock()?;
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let result = store.apply(&documents, api.now(), &mut persist)?;

    Ok(wire::apply_result(&result))
}

fn format_for(content_type: Option<&str>) -> Result<Format, ApiError> {
    let Some(raw) = content_type else {
        return Ok(Format::Json);
    };
    let media = raw
        .split_once(';')
        .map_or(raw, |(before, _parameters)| before)
        .trim();
    if media.eq_ignore_ascii_case("application/json") {
        return Ok(Format::Json);
    }
    if media.eq_ignore_ascii_case("application/toml") {
        return Ok(Format::Toml);
    }

    Err(ApiError::BadRequest {
        message: format!("unsupported content type: {raw}"),
    })
}

fn resolve_json(
    registry: &Registry,
    documents: Vec<parse::ApplyDocument>,
) -> Result<Vec<ResourceDocument>, ApiError> {
    let mut resolved = Vec::with_capacity(documents.len());
    for document in documents {
        let Some(definition) = registry.by_kind(&document.kind) else {
            return Err(ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("kind", "UnknownKind")),
            });
        };
        if definition.api_version != document.api_version {
            return Err(ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("api_version", "UnknownApiVersion")),
            });
        }
        let name = Name::new(&document.name)
            .map_err(|error| invalid_name(definition, &document.name, error))?;
        resolved.push(ResourceDocument {
            api_version: definition.api_version.clone(),
            kind: definition.kind.clone(),
            name,
            spec: document.spec,
        });
    }

    Ok(resolved)
}

fn parse_toml(api: &Api, body: &[u8]) -> Result<Vec<ResourceDocument>, ApiError> {
    let source = core::str::from_utf8(body).map_err(|_error| ApiError::BadRequest {
        message: String::from("TOML body is not valid UTF-8"),
    })?;

    reconcile_toml::parse_resource_file(source, api.registry()).map_err(|error| match error {
        ResourceFileError::BadRequest(error) => ApiError::BadRequest {
            message: error.to_string(),
        },
        ResourceFileError::Invalid { document, errors } => ApiError::Invalid { document, errors },
    })
}

fn validate_documents(
    registry: &Registry,
    mut documents: Vec<ResourceDocument>,
) -> Result<Vec<ResourceDocument>, ApiError> {
    let mut seen = BTreeSet::new();
    for document in &mut documents {
        let key = ResourceKey::new(
            document.api_version.as_str(),
            document.kind.as_str(),
            document.name.clone(),
        );
        if !seen.insert(key) {
            return Err(ApiError::Invalid {
                document: Some(format!("{} {}", document.kind, document.name)),
                errors: ValidationErrors::from(field_error("name", "Duplicate")),
            });
        }
        let Some(definition) = registry.by_kind(&document.kind) else {
            return Err(ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("kind", "UnknownKind")),
            });
        };
        if definition.api_version != document.api_version {
            return Err(ApiError::Invalid {
                document: None,
                errors: ValidationErrors::from(field_error("api_version", "UnknownApiVersion")),
            });
        }
        let identity = format!("{} {}", definition.kind, document.name);
        definition
            .validate_name(document.name.as_str())
            .map_err(|errors| ApiError::Invalid {
                document: Some(identity.clone()),
                errors,
            })?;
        let spec =
            definition
                .validate_spec(&document.spec)
                .map_err(|errors| ApiError::Invalid {
                    document: Some(identity),
                    errors,
                })?;
        document.api_version = definition.api_version.clone();
        document.kind = definition.kind.clone();
        document.spec = spec;
    }

    Ok(documents)
}
