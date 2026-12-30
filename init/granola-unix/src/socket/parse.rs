//! Parsing of socket declarations from service files.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

const DEFAULT_SOCKET_MODE: u32 = 0o666;
pub(crate) const DEFAULT_DIRECTORY_MODE: u32 = 0o755;

/// A socket a service asks granola to bind and pass at startup.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Declaration {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) mode: Option<String>,
    #[serde(default)]
    pub(crate) directory_mode: Option<String>,
}

impl Declaration {
    /// Returns the socket mode and parent directory mode as numeric permission bits.
    ///
    /// # Errors
    ///
    /// Returns an error when either configured value is not a valid octal mode.
    pub(crate) fn modes(&self) -> Result<(u32, u32)> {
        let socket = mode(self.mode.as_deref(), DEFAULT_SOCKET_MODE)
            .with_context(|| format!("invalid mode for socket `{}`", self.name))?;
        let directory = mode(self.directory_mode.as_deref(), DEFAULT_DIRECTORY_MODE)
            .with_context(|| format!("invalid directory_mode for socket `{}`", self.name))?;

        Ok((socket, directory))
    }
}

fn mode(raw: Option<&str>, default: u32) -> Result<u32> {
    let Some(text) = raw else {
        return Ok(default);
    };
    if text.is_empty() || !text.bytes().all(|byte| matches!(byte, b'0'..=b'7')) {
        bail!("`{text}` is not an octal permission mode");
    }
    let mode = u32::from_str_radix(text, 8)
        .with_context(|| format!("`{text}` is not an octal permission mode"))?;
    if mode > 0o7777 {
        bail!("`{text}` exceeds permission mode 07777");
    }

    Ok(mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct ServiceDocument {
        #[serde(default)]
        socket: Vec<Declaration>,
    }

    fn declaration(name: &str, path: &str) -> Declaration {
        Declaration {
            name: name.to_owned(),
            path: PathBuf::from(path),
            mode: None,
            directory_mode: None,
        }
    }

    #[test]
    fn parses_multiple_socket_declarations() {
        // ARRANGE
        let document = r#"
name = "api"
path = "/run/services/api.sock"

[[socket]]
name = "http"
path = "/run/services/http.sock"
mode = "0600"
directory_mode = "0700"

[[socket]]
name = "admin"
path = "/run/services/admin.sock"
"#;

        // ACT
        let parsed = toml::from_str::<ServiceDocument>(document).unwrap();

        // ASSERT
        assert_eq!(parsed.socket.len(), 2);
        assert_eq!(parsed.socket[0].name, "http");
        assert_eq!(parsed.socket[0].modes().unwrap(), (0o600, 0o700));
        assert_eq!(parsed.socket[1].name, "admin");
        assert_eq!(parsed.socket[1].modes().unwrap(), (0o666, 0o755));
    }

    #[test]
    fn accepts_defaults_and_explicit_modes() {
        // ARRANGE
        let declaration = declaration("api", "/run/services/api.sock");

        // ACT
        let modes = declaration.modes().unwrap();

        // ASSERT
        assert_eq!(modes, (0o666, 0o755));
    }

    #[test]
    fn rejects_invalid_octal_modes() {
        // ARRANGE
        let raw_modes = ["08", "0x10", "abc", "", "10000"];

        // ACT
        let outcomes: Vec<_> = raw_modes
            .iter()
            .map(|raw| {
                let mut declaration = declaration("api", "/run/services/api.sock");
                declaration.mode = Some((*raw).to_owned());
                declaration.modes()
            })
            .collect();

        // ASSERT
        for (raw, outcome) in raw_modes.iter().zip(outcomes) {
            assert!(outcome.is_err(), "invalid octal mode `{raw}` was accepted");
        }
    }

    #[test]
    fn rejects_invalid_octal_directory_modes() {
        // ARRANGE
        let mut declaration = declaration("api", "/run/services/api.sock");
        declaration.directory_mode = Some("0788".to_owned());

        // ACT
        let error = declaration.modes().unwrap_err();

        // ASSERT
        let message = format!("{error:#}");
        assert!(message.contains("octal"), "unexpected error: {message}");
    }

    #[test]
    fn rejects_unknown_socket_fields() {
        // ARRANGE
        let documents = [
            r#"
[[socket]]
name = "api"
path = "/run/services/api.sock"
directory-mode = "0700"
"#,
            r#"
[[socket]]
name = "api"
path = "/run/services/api.sock"
mod = "0600"
"#,
        ];

        // ACT
        let outcomes: Vec<_> = documents
            .iter()
            .map(|document| toml::from_str::<ServiceDocument>(document))
            .collect();

        // ASSERT
        for (document, outcome) in documents.iter().zip(outcomes) {
            let error = outcome.expect_err("unknown field must be rejected");
            assert!(
                error.to_string().contains("unknown field"),
                "unexpected error for {document}: {error}"
            );
        }
    }
}
