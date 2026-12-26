//! Server version response type.

use serde::{Deserialize, Serialize};

/// Server version information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Version string reported by the server.
    pub version: String,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::Info;

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn version_info_roundtrips_and_ignores_unknown_fields() {
        // ARRANGE
        let info = Info {
            version: "1.2.3".to_owned(),
        };

        // ACT
        let json_value = serde_json::to_value(&info).expect("serializes version info");
        let with_unknown: Info = serde_json::from_value(json!({
            "version": "1.2.3",
            "build": "abc"
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(json_value, json!({"version": "1.2.3"}));
        assert_eq!(with_unknown, info);
        roundtrip(&info);
    }
}
