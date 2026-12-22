//! Mutable authentication and authorization state.

use core::sync::atomic::{AtomicU64, Ordering};
use std::path::Path;
use std::sync::{OnceLock, RwLock, RwLockReadGuard};

use serde::{Deserialize, Serialize};

use crate::codec::{Codec as _, Toml};
use crate::error::{ConfigError, Result};
use crate::permission::Permission;

/// Path to the auth state file on disk.
pub const STATE_PATH: &str = "/run/state/auth.toml";
/// File extension for auth state files.
pub const STATE_EXTENSION: &str = "toml";

static CACHE: OnceLock<Cache> = OnceLock::new();

// Upper bound on stat/read/stat retries when the auth state file is rewritten mid-read.
const READ_ATTEMPTS: usize = 4;

// Cached auth state with mtime-based invalidation.
struct Cache {
    data: RwLock<State>,
    mtime: AtomicU64,
}

/// Authentication and authorization configuration.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct State {
    /// Registered users with their permissions.
    pub users: Vec<User>,
    /// Revoked certificate fingerprints.
    pub revoked: Vec<String>,
}

/// An authorized user identified by certificate fingerprint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    /// Certificate fingerprint identifying this user.
    pub fingerprint: String,
    /// Permissions granted to this user.
    pub permissions: Vec<Permission>,
}

/// Initializes the auth cache. Called once at startup by [`crate::init()`].
///
/// # Errors
///
/// Returns an error when the auth state file exists but cannot be parsed.
pub fn init() -> Result<()> {
    let path = Path::new(STATE_PATH);
    let (config, mtime) = if path.exists() {
        let config = load_from_path(path)?;
        let mtime = file_mtime(path);
        (config, mtime)
    } else {
        (State::default(), 0)
    };

    let cache = Cache {
        data: RwLock::new(config),
        mtime: AtomicU64::new(mtime),
    };
    drop(CACHE.set(cache));

    Ok(())
}

/// Returns a read guard over the current auth state.
///
/// # Errors
///
/// Returns [`ConfigError::NotInitialized`] when [`crate::init()`] has not been called,
/// and the reload error when the auth state file changed but cannot be parsed.
pub fn current() -> Result<RwLockReadGuard<'static, State>> {
    try_current()?.ok_or(ConfigError::NotInitialized)
}

/// Returns a read guard over the current auth state, or `None` if [`crate::init()`] hasn't been called.
///
/// # Errors
///
/// Returns an error when the auth state file changed on disk but cannot be reloaded.
pub fn try_current() -> Result<Option<RwLockReadGuard<'static, State>>> {
    let Some(cache) = CACHE.get() else {
        return Ok(None);
    };

    reload_if_stale(cache, Path::new(STATE_PATH))?;

    Ok(cache.data.read().ok())
}

/// Serializes an [`State`] to a string.
///
/// # Errors
///
/// Returns an error when the config cannot be encoded to TOML.
pub fn serialize(config: &State) -> Result<String> {
    Toml::encode(config)
}

/// Parses an [`State`] from a string.
///
/// # Errors
///
/// Returns an error when the contents are not valid TOML for [`State`].
pub fn parse(contents: &str) -> Result<State> {
    Toml::decode(contents)
}

/// Loads auth config from disk, returning defaults if the file doesn't exist.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read or parsed.
pub fn load_from_path(path: &Path) -> Result<State> {
    if path.exists() {
        let contents = std::fs::read_to_string(path)?;
        Toml::decode(&contents)
    } else {
        Ok(State::default())
    }
}

// Reloads `cache` from `path` when the file mtime no longer matches the cached one.
fn reload_if_stale(cache: &Cache, path: &Path) -> Result<()> {
    let current_mtime = file_mtime(path);
    let cached_mtime = cache.mtime.load(Ordering::Relaxed);

    if current_mtime == cached_mtime {
        return Ok(());
    }

    let (config, mtime) = load_with_mtime(path)?;
    if let Ok(mut data) = cache.data.write() {
        *data = config;
        cache.mtime.store(mtime, Ordering::Relaxed);
    }

    Ok(())
}

// Loads the auth config and its mtime from `path`.
//
// The file is stat-read-stat checked so the returned contents and mtime belong to
// the same revision. Should the file keep changing, the content read before the
// last stat is returned together with the older mtime, so the next check reloads.
fn load_with_mtime(path: &Path) -> Result<(State, u64)> {
    if !path.exists() {
        return Ok((State::default(), 0));
    }

    let mut mtime = file_mtime(path);
    for _ in 0..READ_ATTEMPTS {
        let contents = std::fs::read_to_string(path)?;
        let after = file_mtime(path);
        if after == mtime {
            return Ok((Toml::decode(&contents)?, after));
        }
        mtime = after;
    }

    let contents = std::fs::read_to_string(path)?;

    Ok((Toml::decode(&contents)?, mtime))
}

// Returns the mtime of a file in nanoseconds since epoch, or 0 if unavailable.
fn file_mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_or(0, |modified| {
            modified
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| {
                    u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Toml;

    fn parse(contents: &str) -> Result<State> {
        Toml::decode(contents)
    }

    #[test]
    fn auth_config_defaults() {
        // ARRANGE & ACT
        let config = State::default();

        // ASSERT
        assert!(config.users.is_empty());
        assert_eq!(config.revoked, Vec::<String>::new());
    }

    #[test]
    fn auth_round_trip() {
        // ARRANGE
        let config = State {
            users: vec![User {
                fingerprint: "abc123".to_owned(),
                permissions: vec![Permission::Admin],
            }],
            revoked: vec!["revoked_fp".to_owned()],
        };

        // ACT
        let serialized = serialize(&config).unwrap();
        let deserialized = parse(&serialized).unwrap();

        // ASSERT
        assert_eq!(deserialized.users.len(), 1);
        assert_eq!(
            deserialized
                .users
                .first()
                .map(|user| user.fingerprint.as_str()),
            Some("abc123")
        );
        assert_eq!(deserialized.revoked, vec!["revoked_fp"]);
    }

    #[test]
    fn auth_multiple_users_and_permissions() {
        // ARRANGE
        let config = State {
            users: vec![
                User {
                    fingerprint: "fp1".to_owned(),
                    permissions: vec![Permission::Admin, Permission::VmRead],
                },
                User {
                    fingerprint: "fp2".to_owned(),
                    permissions: vec![Permission::SystemRead],
                },
            ],
            revoked: vec!["dead_fp".to_owned(), "another_dead".to_owned()],
        };

        // ACT
        let serialized = serialize(&config).unwrap();
        let deserialized = parse(&serialized).unwrap();

        // ASSERT
        assert_eq!(deserialized.users.len(), 2);
        assert_eq!(
            deserialized
                .users
                .first()
                .map(|user| user.permissions.len()),
            Some(2)
        );
        assert_eq!(
            deserialized
                .users
                .get(1)
                .map(|user| user.fingerprint.as_str()),
            Some("fp2")
        );
        assert_eq!(deserialized.revoked.len(), 2);
    }

    #[test]
    fn serialize_empty_config() {
        // ARRANGE
        let config = State::default();

        // ACT
        let serialized = serialize(&config).unwrap();
        let deserialized = parse(&serialized).unwrap();

        // ASSERT
        assert!(deserialized.users.is_empty());
        assert_eq!(deserialized.revoked, Vec::<String>::new());
    }

    #[test]
    fn load_from_nonexistent_path() {
        // ARRANGE
        let path = Path::new("/nonexistent/auth.toml");

        // ACT
        let config = load_from_path(path).unwrap();

        // ASSERT
        assert!(config.users.is_empty());
        assert_eq!(config.revoked, Vec::<String>::new());
    }

    #[test]
    fn load_from_tempfile() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        std::fs::write(
            &path,
            "[[users]]\nfingerprint = \"fp1\"\npermissions = [\"admin\"]\n",
        )
        .unwrap();

        // ACT
        let config = load_from_path(&path).unwrap();

        // ASSERT
        assert_eq!(config.users.len(), 1);
        assert_eq!(
            config.users.first().map(|user| user.fingerprint.as_str()),
            Some("fp1")
        );
    }

    #[test]
    fn load_from_path_invalid_format_returns_error() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        std::fs::write(&path, "[[[ not valid toml").unwrap();

        // ACT
        let result = load_from_path(&path);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn load_with_mtime_nonexistent_returns_default() {
        // ARRANGE
        let path = Path::new("/nonexistent/auth.toml");

        // ACT
        let (config, mtime) = load_with_mtime(path).unwrap();

        // ASSERT
        assert!(config.users.is_empty());
        assert_eq!(mtime, 0);
    }

    #[test]
    fn load_with_mtime_invalid_toml_is_reported() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        std::fs::write(&path, "[[[ not valid toml").unwrap();

        // ACT
        let result = load_with_mtime(&path);

        // ASSERT
        result.unwrap_err();
    }

    #[test]
    fn file_mtime_nonexistent_returns_zero() {
        // ACT
        let mtime = file_mtime(Path::new("/nonexistent/path/to/file.toml"));

        // ASSERT
        assert_eq!(mtime, 0);
    }

    #[test]
    fn file_mtime_existing_file_returns_nonzero() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.toml");
        std::fs::write(&path, "data").unwrap();

        // ACT
        let mtime = file_mtime(&path);

        // ASSERT
        assert!(mtime > 0);
    }

    fn cache_from(path: &Path) -> Cache {
        let (config, mtime) = load_with_mtime(path).unwrap();

        Cache {
            data: RwLock::new(config),
            mtime: AtomicU64::new(mtime),
        }
    }

    #[test]
    fn file_mtime_distinguishes_rewrites_within_a_second() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        std::fs::write(&path, "revoked = []\n").unwrap();
        let first = file_mtime(&path);

        // ACT
        std::fs::write(&path, "revoked = [\"fp1\"]\n").unwrap();
        let second = file_mtime(&path);

        // ASSERT
        assert!(second > first);
    }

    #[test]
    fn reload_if_stale_picks_up_revocations_written_since_load() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        std::fs::write(&path, "revoked = []\n").unwrap();
        let cache = cache_from(&path);
        let previous = file_mtime(&path);

        // ACT
        std::fs::write(&path, "revoked = [\"fp1\"]\n").unwrap();
        let written = file_mtime(&path);
        reload_if_stale(&cache, &path).unwrap();

        // ASSERT
        assert!(written > previous);
        assert_eq!(cache.data.read().unwrap().revoked, vec!["fp1"]);
        assert_eq!(cache.mtime.load(Ordering::Relaxed), written);
    }

    #[test]
    fn reload_if_stale_loads_a_file_that_appeared_after_init() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth.toml");
        let cache = cache_from(&path);

        // ACT
        std::fs::write(&path, "revoked = [\"late_fp\"]\n").unwrap();
        reload_if_stale(&cache, &path).unwrap();

        // ASSERT
        assert_eq!(cache.data.read().unwrap().revoked, vec!["late_fp"]);
    }

    #[test]
    fn try_auth_returns_none_before_init() {
        // ARRANGE & ACT
        let current = try_current();

        // ASSERT
        assert!(current.unwrap().is_none());
    }

    #[test]
    fn parse_invalid_format_returns_error() {
        // ARRANGE
        let invalid = "not valid ][[[";

        // ACT
        let result = parse(invalid);

        // ASSERT
        result.unwrap_err();
    }
}
