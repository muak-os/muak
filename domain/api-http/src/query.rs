//! Strict query string and path token decoding.

use api::error::ApiError;

/// Decoded query parameters parsed with an allow-list of keys.
#[derive(Debug)]
pub struct Query {
    pairs: Vec<(String, String)>,
}

impl Query {
    /// Parses a raw query string and rejects unknown or duplicate keys.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` for malformed percent escapes, invalid UTF-8,
    /// unknown keys, or duplicate keys.
    pub fn parse(raw: Option<&str>, allowed: &[&str]) -> Result<Self, ApiError> {
        let pairs = parse_pairs(raw, allowed)?;

        Ok(Self { pairs })
    }

    /// Returns the decoded value for a query key, if present.
    #[must_use = "callers must handle whether the query parameter exists"]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find_map(|pair| (pair.0.as_str() == key).then_some(pair.1.as_str()))
    }
}

/// Percent-decodes and validates one path segment token.
///
/// # Errors
///
/// Returns `InvalidRequest` for malformed percent escapes, invalid UTF-8,
/// empty values, or characters outside `[A-Za-z0-9._:-]`.
pub fn parse_path_param(raw: &str) -> Result<String, ApiError> {
    let decoded = decode(raw)?;
    if decoded.is_empty() {
        return Err(ApiError::invalid_request(
            "path parameter must not be empty",
        ));
    }
    let valid = decoded.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | ':' | '-')
    });
    if !valid {
        return Err(ApiError::invalid_request(
            "path parameter contains invalid characters",
        ));
    }

    Ok(decoded)
}

fn parse_pairs(raw: Option<&str>, allowed: &[&str]) -> Result<Vec<(String, String)>, ApiError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut pairs = Vec::new();
    for segment in raw.split('&') {
        pairs.push(parse_pair(segment, allowed, &pairs)?);
    }

    Ok(pairs)
}

fn parse_pair(
    segment: &str,
    allowed: &[&str],
    pairs: &[(String, String)],
) -> Result<(String, String), ApiError> {
    let (raw_key, raw_value) = segment.split_once('=').unwrap_or((segment, ""));
    let key = decode(raw_key)?;
    let value = decode(raw_value)?;
    if !allowed.contains(&key.as_str()) {
        return Err(ApiError::invalid_request(format!(
            "unknown query parameter: {key}"
        )));
    }
    if pairs.iter().any(|pair| pair.0.as_str() == key) {
        return Err(ApiError::invalid_request(format!(
            "duplicate query parameter: {key}"
        )));
    }

    Ok((key, value))
}

fn decode(value: &str) -> Result<String, ApiError> {
    validate_percent(value)?;
    let decoded = percent_encoding::percent_decode_str(value)
        .decode_utf8()
        .map_err(|error| {
            ApiError::invalid_request(format!("invalid UTF-8 after percent decoding: {error}"))
        })?;

    Ok(decoded.into_owned())
}

fn validate_percent(value: &str) -> Result<(), ApiError> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while let Some(byte) = bytes.get(index) {
        if *byte != b'%' {
            index = index.saturating_add(1);
            continue;
        }
        let valid =
            is_hex_at(bytes, index.saturating_add(1)) && is_hex_at(bytes, index.saturating_add(2));
        if !valid {
            return Err(ApiError::invalid_request("invalid percent escape"));
        }
        index = index.saturating_add(3);
    }

    Ok(())
}

fn is_hex_at(bytes: &[u8], index: usize) -> bool {
    bytes.get(index).is_some_and(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use api::error::Code;

    use super::*;

    #[test]
    fn parse_accepts_missing_and_empty_query() {
        // ARRANGE
        let allowed = ["service"];

        // ACT
        let missing = Query::parse(None, &allowed).unwrap();
        let empty = Query::parse(Some(""), &allowed).unwrap();

        // ASSERT
        assert!(missing.get("service").is_none());
        assert!(empty.get("service").is_none());
    }

    #[test]
    fn parse_decodes_keys_values_and_keeps_plus_literal() {
        // ARRANGE
        let allowed = ["service", "message"];

        // ACT
        let query = Query::parse(Some("%73ervice=api%20gateway&message=a+b=c"), &allowed).unwrap();

        // ASSERT
        assert_eq!(query.get("service"), Some("api gateway"));
        assert_eq!(query.get("message"), Some("a+b=c"));
    }

    #[test]
    fn parse_treats_missing_equals_as_empty_value() {
        // ARRANGE
        let allowed = ["service"];

        // ACT
        let query = Query::parse(Some("service"), &allowed).unwrap();

        // ASSERT
        assert_eq!(query.get("service"), Some(""));
    }

    #[test]
    fn parse_rejects_unknown_and_duplicate_keys() {
        // ARRANGE
        let allowed = ["service"];

        // ACT
        let unknown = Query::parse(Some("other=1"), &allowed).unwrap_err();
        let duplicate = Query::parse(Some("service=a&service=b"), &allowed).unwrap_err();

        // ASSERT
        assert_eq!(unknown.code(), Code::InvalidRequest);
        assert_eq!(duplicate.code(), Code::InvalidRequest);
        assert!(unknown.message().contains("unknown"));
        assert!(duplicate.message().contains("duplicate"));
    }

    #[test]
    fn parse_rejects_malformed_escapes_and_invalid_utf8() {
        // ARRANGE
        let allowed = ["service"];
        let cases = ["service=%ZZ", "service=%", "service=%2", "service=%FF"];

        // ACT
        let errors = cases.map(|raw| Query::parse(Some(raw), &allowed).unwrap_err());

        // ASSERT
        assert!(
            errors
                .into_iter()
                .all(|error| error.code() == Code::InvalidRequest)
        );
    }

    #[test]
    fn path_param_decodes_valid_tokens() {
        // ARRANGE
        let cases = ["abc.DEF_1:2-3", "%41bc", "vm-01"];

        // ACT
        let decoded = cases.map(|raw| parse_path_param(raw).unwrap());

        // ASSERT
        assert_eq!(decoded, ["abc.DEF_1:2-3", "Abc", "vm-01"]);
    }

    #[test]
    fn path_param_rejects_invalid_tokens() {
        // ARRANGE
        let cases = [
            "", "a/b", "a%2Fb", "a%2fb", "a+b", "a%20b", "%ZZ", "%", "%2", "%FF",
        ];

        // ACT
        let errors = cases.map(|raw| parse_path_param(raw).unwrap_err());

        // ASSERT
        assert!(
            errors
                .into_iter()
                .all(|error| error.code() == Code::InvalidRequest)
        );
    }
}
