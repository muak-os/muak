use reconcile_client_unix::error::ClientError;

/// Converts a client error into a user-facing CLI error.
pub(crate) fn convert(error: ClientError) -> anyhow::Error {
    match error {
        ClientError::Api(api) => anyhow::anyhow!("{}", api.format_message()),
        ClientError::Io(error) => anyhow::Error::new(error),
        ClientError::Json(error) => anyhow::anyhow!("invalid JSON response: {error}"),
        ClientError::Resolve(error) => anyhow::anyhow!("{error}"),
        ClientError::Decode(message) => anyhow::anyhow!("decode error: {message}"),
        ClientError::Other(message) => anyhow::anyhow!("{message}"),
    }
}

#[cfg(test)]
mod tests {
    use reconcile_client::error::ResolveError;
    use reconcile_client_unix::error::{ApiCallError, ClientError};

    use super::convert;

    #[test]
    fn maps_decode_resolve_and_other_errors() {
        // ARRANGE
        let decode = ClientError::Decode(String::from("bad response"));
        let resolve = ClientError::Resolve(ResolveError::UnknownApiVersion(String::from("v1")));
        let other = ClientError::Other(String::from("custom failure"));

        // ACT
        let decode_text = convert(decode).to_string();
        let resolve_text = convert(resolve).to_string();
        let other_text = convert(other).to_string();

        // ASSERT
        assert_eq!(decode_text, "decode error: bad response");
        assert_eq!(resolve_text, "unknown api_version `v1`");
        assert_eq!(other_text, "custom failure");
    }

    #[test]
    fn maps_io_and_json_errors() {
        // ARRANGE
        let io = ClientError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing socket",
        ));
        let json_error = serde_json::from_str::<serde_json::Value>("not-json").unwrap_err();
        let json = ClientError::Json(json_error);

        // ACT
        let io_text = convert(io).to_string();
        let json_text = convert(json).to_string();

        // ASSERT
        assert_eq!(io_text, "missing socket");
        assert!(json_text.starts_with("invalid JSON response: "));
    }

    #[test]
    fn maps_api_envelopes_with_details_and_reason_only() {
        // ARRANGE
        let detailed = ClientError::Api(ApiCallError {
            status: 422,
            reason: Some(String::from("Invalid")),
            message: Some(String::from("Link muak-dummy0: mtu: OutOfRange")),
            details: Some(serde_json::json!({
                "document": "Link muak-dummy0",
                "errors": [{ "field": "mtu", "reason": "OutOfRange" }],
            })),
        });
        let reason_only = ClientError::Api(ApiCallError {
            status: 404,
            reason: Some(String::from("NotFound")),
            message: None,
            details: None,
        });

        // ACT
        let detailed_text = convert(detailed).to_string();
        let reason_only_text = convert(reason_only).to_string();

        // ASSERT
        assert!(detailed_text.contains("Invalid: Link muak-dummy0: mtu: OutOfRange"));
        assert!(detailed_text.contains("document: Link muak-dummy0"));
        assert!(detailed_text.contains("mtu: OutOfRange"));
        assert_eq!(reason_only_text, "HTTP 404: NotFound");
    }
}
