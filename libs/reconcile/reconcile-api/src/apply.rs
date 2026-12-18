//! Content-type dispatch and atomic apply execution.

use reconcile_core::meta::ResourceDocument;
use reconcile_store::types::ApplyInput;
use reconcile_toml::failure::ResourceFileError;
use serde_json::Value;

use crate::api::Api;
use crate::errors::ApiError;
use crate::{parse, wire};

/// Supported apply request body formats.
pub(crate) enum Format {
    /// JSON array of resource documents.
    Json,
    /// TOML resource instance document.
    Toml,
}

enum Parsed {
    Json(Vec<parse::ApplyDocument>),
    Toml(Vec<ResourceDocument>),
}

/// Parses and applies one JSON or TOML apply request.
pub(crate) fn run(api: &Api, content_type: Option<&str>, body: &[u8]) -> Result<Value, ApiError> {
    api.check_body_size(body)?;
    let parsed = match format_for(content_type)? {
        Format::Json => Parsed::Json(parse::apply_json(body)?),
        Format::Toml => Parsed::Toml(parse_toml(api, body)?),
    };
    let mut store = api.lock()?;
    let validated = match parsed {
        Parsed::Json(documents) => {
            let inputs = documents
                .iter()
                .map(|document| ApplyInput {
                    api_version: document.api_version.as_str(),
                    kind: document.kind.as_str(),
                    name: document.name.as_str(),
                    spec: &document.spec,
                })
                .collect::<Vec<_>>();
            store.validate_apply(&inputs)?
        }
        Parsed::Toml(documents) => store.validate_documents(&documents)?,
    };
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let result = store.apply_validated(validated, api.now(), &mut persist)?;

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
