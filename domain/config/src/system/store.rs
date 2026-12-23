//! Process-wide system config store: initialisation, queries, and (de)serialisation.

use std::path::Path;
use std::sync::OnceLock;

use super::{CONFIG_PATH, Config, DEFAULT_CONFIG, decode};
use crate::codec::{Codec as _, Toml};
use crate::error::{ConfigError, Result};

pub(crate) static CONFIG: OnceLock<Config> = OnceLock::new();

pub(super) fn config() -> Result<&'static Config> {
    try_config().ok_or(ConfigError::NotInitialized)
}

pub(super) fn host() -> Result<&'static super::host::Config> {
    config().map(|system| &system.host)
}

pub(super) fn release() -> Result<&'static super::release::Config> {
    config().map(|system| &system.release)
}

pub(super) fn network() -> Result<&'static super::network::Config> {
    config().map(|system| &system.network)
}

pub(super) fn vm() -> Result<&'static super::vm::Config> {
    config().map(|system| &system.vm)
}

pub(super) fn try_config() -> Option<&'static Config> {
    CONFIG.get()
}

pub(super) fn init() -> Result<()> {
    let config = load_from_path(Path::new(CONFIG_PATH))?;
    config.validate()?;
    CONFIG
        .set(config)
        .map_err(|_existing| ConfigError::AlreadyInitialized)?;

    Ok(())
}

pub(super) fn serialize(config: &Config) -> Result<String> {
    Toml::encode(config)
}

pub(super) fn serialize_default() -> String {
    DEFAULT_CONFIG.to_owned()
}

pub(super) fn parse_from_str(contents: &str) -> Result<Config> {
    let config = decode(contents)?;
    config.validate()?;
    Ok(config)
}

pub(super) fn load_from_path(path: &Path) -> Result<Config> {
    if path.exists() {
        let contents = std::fs::read_to_string(path)?;
        decode(&contents)
    } else {
        decode(DEFAULT_CONFIG)
    }
}
