//! Kind spec parsing and role binding validation helpers.

use reconcile_core::definition::Definition;

use super::ExtensionMetadata;
use crate::failure::FileError;

pub(super) fn parse_spec(spec: &str) -> Result<(&str, &str), String> {
    let Some((api_version, kind)) = spec.rsplit_once('/') else {
        return Err(String::from("kind must be formatted as `api_version/kind`"));
    };
    if api_version.is_empty()
        || kind.is_empty()
        || api_version.chars().any(char::is_whitespace)
        || kind.chars().any(char::is_whitespace)
    {
        return Err(String::from(
            "kind must have non-empty api_version and kind separated by `/`",
        ));
    }

    Ok((api_version, kind))
}

pub(super) fn parse_list<'a>(
    kinds: &'a [String],
    context: &str,
    base: &str,
) -> Result<Vec<(&'a str, &'a str)>, FileError> {
    let mut parsed = Vec::with_capacity(kinds.len());
    for (index, spec) in kinds.iter().enumerate() {
        let field = format!("{base}[{index}]");
        let pair = parse_spec(spec).map_err(|message| FileError::new(context, &field, message))?;
        if parsed.contains(&pair) {
            return Err(FileError::new(
                context,
                field,
                format!("duplicate kind `{spec}`"),
            ));
        }
        parsed.push(pair);
    }

    Ok(parsed)
}

pub(super) fn validate_bindings(
    metadata: &ExtensionMetadata,
    definitions: &[Definition],
) -> Result<(), FileError> {
    check_role(&metadata.controller.kinds, "controller.kinds", definitions)?;
    check_role(&metadata.executor.kinds, "executor.kinds", definitions)?;

    Ok(())
}

fn check_role(kinds: &[String], base: &str, definitions: &[Definition]) -> Result<(), FileError> {
    let parsed = parse_list(kinds, "extension.toml", base)?;
    for (index, entry) in parsed.iter().enumerate() {
        let (api_version, kind) = *entry;
        let defined = definitions.iter().any(|definition| {
            definition.api_version.as_str() == api_version && definition.kind.as_str() == kind
        });
        if !defined {
            return Err(FileError::new(
                "extension.toml",
                format!("{base}[{index}]"),
                format!("kind `{api_version}/{kind}` is not defined by this extension"),
            ));
        }
    }
    for (index, definition) in definitions.iter().enumerate() {
        let identity = (definition.api_version.as_str(), definition.kind.as_str());
        if !parsed.contains(&identity) {
            return Err(FileError::new(
                "extension.toml",
                base,
                format!(
                    "definition[{}] `{}/{}` is not listed",
                    index, definition.api_version, definition.kind
                ),
            ));
        }
    }

    Ok(())
}
