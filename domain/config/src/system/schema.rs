//! Schema version gate for system config documents.

use serde::{Deserialize, Serialize};

use super::API_VERSION;
use crate::error::ConfigError;

/// Schema version of a system config document supported by this reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ApiVersion(String);

impl ApiVersion {
    /// Returns the schema version string.
    #[must_use = "callers need the schema version string"]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl Default for ApiVersion {
    fn default() -> Self {
        Self(API_VERSION.to_owned())
    }
}

impl TryFrom<String> for ApiVersion {
    type Error = ConfigError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value == API_VERSION {
            Ok(Self(value))
        } else {
            Err(ConfigError::UnsupportedVersion {
                found: value,
                supported: API_VERSION.to_owned(),
            })
        }
    }
}
