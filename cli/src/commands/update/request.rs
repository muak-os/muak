//! Update request payload construction and target validation.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use api::provision::update::PrepareRequest;
use config::system::Config;

#[derive(Debug)]
pub(super) struct Payload {
    pub(super) version: String,
    pub(super) config: Vec<u8>,
    pub(super) warning: Option<String>,
}

pub(super) fn prepare_request(
    payload: &Payload,
    force: bool,
    offline: bool,
) -> Result<PrepareRequest> {
    let config = if payload.config.is_empty() {
        None
    } else {
        Some(String::from_utf8(payload.config.clone()).context("Config is not valid UTF-8")?)
    };

    Ok(PrepareRequest {
        version: payload.version.clone(),
        config,
        force,
        offline,
    })
}

pub(super) fn request_payload(
    version: Option<String>,
    config_path: Option<&Path>,
    installed: &Config,
) -> Result<Payload> {
    let Some(path) = config_path else {
        let target = version
            .ok_or_else(|| anyhow::anyhow!("--version is required when --config is absent"))?;
        config::version::check_no_downgrade(&target, &installed.release.version)
            .with_context(|| format!("version check failed for '{target}'"))?;

        return Ok(Payload {
            version: target,
            config: Vec::new(),
            warning: None,
        });
    };

    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read '{}'", path.display()))?;
    let doc_version = desired_version(&raw)
        .with_context(|| format!("no update target in '{}'", path.display()))?;

    let target = match doc_version {
        Some(doc_version) => {
            if let Some(explicit) = version
                && explicit != doc_version
            {
                bail!(
                    "--version '{explicit}' does not match release.version '{doc_version}' in '{}'",
                    path.display()
                );
            }

            doc_version
        }
        None => version.ok_or_else(|| {
            anyhow::anyhow!(
                "no update target in '{}': set release.version in the config or pass --version",
                path.display()
            )
        })?,
    };

    config::version::check_no_downgrade(&target, &installed.release.version)
        .with_context(|| format!("version check failed for '{}'", path.display()))?;

    let warning = match config::system::parse_from_str(&raw) {
        Ok(cfg) => {
            cfg.validate_for_update(installed)
                .with_context(|| format!("config rejected: '{}'", path.display()))?;

            None
        }
        Err(error) => Some(format!(
            "config '{}' will be validated on the node after boot: {error}",
            path.display()
        )),
    };

    Ok(Payload {
        version: target,
        config: raw.into_bytes(),
        warning,
    })
}

fn desired_version(raw: &str) -> Result<Option<String>> {
    config::document::version(raw).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use config::system::Config;

    use super::{desired_version, request_payload};

    fn document(version: &str) -> String {
        format!(
            "api_version = \"{}\"\n\n[host]\nname = \"muak\"\n\
             port = 50051\nntp = \"pool.ntp.org\"\n\n[release]\nversion = \"{version}\"\n",
            config::system::API_VERSION
        )
    }

    fn installed(version: &str) -> Config {
        let mut config = Config::default();
        config.release.version = version.to_owned();

        config
    }

    #[test]
    fn desired_version_tolerates_unknown_keys() {
        // ARRANGE
        let raw = "[release]\nversion = \"v1.2.0\"\n\nfuture = { nested = true }\n";

        // ACT
        let version = desired_version(raw).expect("unknown keys must not matter");

        // ASSERT
        assert_eq!(version.as_deref(), Some("v1.2.0"));
    }

    #[test]
    fn desired_version_tolerates_future_api_version() {
        // ARRANGE
        let raw = "api_version = \"muak.dev/config/v9-experimental\"\n\
                   [release]\nversion = \"v2.0.0\"\n";

        // ACT
        let version = desired_version(raw).expect("the api_version must not matter");

        // ASSERT
        assert_eq!(version.as_deref(), Some("v2.0.0"));
    }

    #[test]
    fn desired_version_ignores_a_missing_or_empty_version() {
        // ARRANGE
        let missing = "[host]\nname = \"muak\"\n";
        let empty = "[release]\nversion = \"\"\n";

        // ACT
        let versions = [
            desired_version(missing).expect("a missing version is tolerated"),
            desired_version(empty).expect("an empty version is tolerated"),
        ];

        // ASSERT
        assert_eq!(versions, [None, None]);
    }

    #[test]
    fn desired_version_rejects_a_mistyped_version() {
        // ARRANGE
        let raw = "[release]\nversion = 3\n";

        // ACT
        let error = desired_version(raw).expect_err("a mistyped version must fail");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("release.version"), "{message}");
        assert!(message.contains("integer"), "{message}");
    }

    #[test]
    fn desired_version_rejects_an_invalid_document() {
        // ARRANGE
        let raw = "this is not a toml document";

        // ACT
        let error = desired_version(raw).expect_err("invalid TOML must fail");

        // ASSERT
        assert!(error.to_string().contains("parse"), "{error}");
    }

    #[test]
    fn request_payload_falls_back_to_the_explicit_version() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let raw = "api_version = \"muak.dev/config/v9-experimental\"\n\n\
                   [host]\nname = \"muak\"\n\n\
                   [release]\nregistry = \"ghcr.io/muak-os\"\n";
        std::fs::write(&path, raw).unwrap();

        // ACT
        let payload = request_payload(Some("v1.2.0".to_owned()), Some(&path), &installed("v1.0.0"))
            .expect("the explicit version must be used");

        // ASSERT
        assert_eq!(payload.version, "v1.2.0");
        assert_eq!(payload.config, raw.as_bytes());
    }

    #[test]
    fn request_payload_without_any_version_is_rejected() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, document("")).unwrap();

        // ACT
        let error = request_payload(None, Some(&path), &installed("v1.0.0"))
            .expect_err("neither source provides a version");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("release.version"), "{message}");
        assert!(message.contains("--version"), "{message}");
    }

    #[test]
    fn request_payload_rejects_version_outside_the_document() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, document("v1.2.0")).unwrap();

        // ACT
        let error = request_payload(Some("v1.3.0".to_owned()), Some(&path), &installed("v1.0.0"))
            .expect_err("a disagreeing version must be rejected");

        // ASSERT
        let message = error.to_string();
        assert!(message.contains("v1.3.0"), "{message}");
        assert!(message.contains("v1.2.0"), "{message}");
    }

    #[test]
    fn request_payload_uses_the_document_version() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let raw = document("v1.2.0");
        std::fs::write(&path, &raw).unwrap();

        // ACT
        let payload = request_payload(None, Some(&path), &installed("v1.0.0")).unwrap();

        // ASSERT
        assert_eq!(payload.version, "v1.2.0");
        assert_eq!(payload.config, raw.into_bytes());
        assert!(
            payload.warning.is_none(),
            "a known document needs no warning"
        );
    }

    #[test]
    fn request_payload_warns_on_an_unknown_document() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let raw = document("v2.0.0").replace(
            config::system::API_VERSION,
            "muak.dev/config/v9-experimental",
        );
        std::fs::write(&path, &raw).unwrap();

        // ACT
        let payload = request_payload(None, Some(&path), &installed("v1.0.0")).unwrap();

        // ASSERT
        assert_eq!(payload.version, "v2.0.0");
        let warning = payload.warning.expect("an unknown document must warn");
        assert!(warning.contains("validated on the node"), "{warning}");
    }
}
