//! TOML content-type dispatch and atomic apply execution.

use reconcile_core::meta::ResourceDocument;
use reconcile_toml::failure::ResourceFileError;
use serde_json::Value;

use crate::api::Api;
use crate::errors::ApiError;
use crate::wire;

const TOML_MEDIA_TYPE: &str = "application/toml";

/// Parses and applies one TOML apply request.
pub(crate) fn run(api: &Api, content_type: Option<&str>, body: &[u8]) -> Result<Value, ApiError> {
    api.check_body_size(body)?;
    require_toml(content_type)?;
    let documents = parse_toml(api, body)?;
    let mut store = api.lock()?;
    let validated = store.validate_documents(&documents)?;
    let mut persist = |snapshot: &Value| api.save(snapshot);
    let result = store.apply_validated(validated, api.now(), &mut persist)?;

    Ok(wire::apply_result(&result))
}

fn require_toml(content_type: Option<&str>) -> Result<(), ApiError> {
    let Some(raw) = content_type else {
        return Err(ApiError::BadRequest {
            message: format!("missing content type: expected {TOML_MEDIA_TYPE}"),
        });
    };
    let media = raw
        .split_once(';')
        .map_or(raw, |(before, _parameters)| before)
        .trim();
    if media.eq_ignore_ascii_case(TOML_MEDIA_TYPE) {
        return Ok(());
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
