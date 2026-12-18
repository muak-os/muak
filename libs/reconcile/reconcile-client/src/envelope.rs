//! API error envelope detail formatting helpers.

use serde_json::Value;

/// Appends document, validation error, and conflict details to an error message.
pub(crate) fn append_details(text: &mut String, details: Option<&Value>) {
    append_document(text, details);
    append_errors(text, details);
    append_conflict(text, details);
}

fn append_document(text: &mut String, details: Option<&Value>) {
    if let Some(document) = details
        .and_then(|details| details.get("document"))
        .and_then(Value::as_str)
    {
        text.push_str(" (document: ");
        text.push_str(document);
        text.push(')');
    }
}

fn append_errors(text: &mut String, details: Option<&Value>) {
    let Some(errors) = details
        .and_then(|details| details.get("errors"))
        .and_then(Value::as_array)
    else {
        return;
    };
    let rendered = errors
        .iter()
        .filter_map(|error| {
            let field = error.get("field")?.as_str()?;
            let reason = error.get("reason")?.as_str()?;

            Some(format!("{field}: {reason}"))
        })
        .collect::<Vec<_>>()
        .join(", ");

    if !rendered.is_empty() {
        text.push_str(" [");
        text.push_str(&rendered);
        text.push(']');
    }
}

fn append_conflict(text: &mut String, details: Option<&Value>) {
    let (Some(uid), Some(version)) = (
        details
            .and_then(|details| details.get("uid"))
            .map(Value::to_string),
        details
            .and_then(|details| details.get("resource_version"))
            .map(Value::to_string),
    ) else {
        return;
    };

    text.push_str(" [uid: ");
    text.push_str(&uid);
    text.push_str(", resource_version: ");
    text.push_str(&version);
    text.push(']');
}
