//! Server version response type.

use serde::{Deserialize, Serialize};

/// Server version information.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Version string reported by the server.
    pub version: String,
}
