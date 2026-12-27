//! Journal of configuration changes.

use core::fmt::{Display, Formatter, Result as FmtResult};
use core::result::Result as CoreResult;
use std::io::{Error as IoError, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Error as AnyhowError, Result};
use config::system::CONFIG_PATH;
use fs_atomic_linux::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};

/// Directory holding the journal entries.
pub(crate) const DIR: &str = "/run/state/journal";

// Maximum number of journal entries to retain.
const MAX_ENTRIES: usize = 1000;

/// Schema version of the journal entry document.
pub(crate) const API_VERSION: &str = "muak.dev/journal/v1-beta";

/// Typed failure when reading a journal config snapshot.
#[derive(Debug)]
pub(crate) enum SnapshotError {
    MissingEntry,
    Read(AnyhowError),
}

/// The kind of operation that produced a journal entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ChangeKind {
    Install,
    Update,
    Rollback,
    #[serde(rename = "prepare-failed")]
    PrepareFailed,
}

impl Display for ChangeKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match *self {
            ChangeKind::Install => write!(f, "install"),
            ChangeKind::Update => write!(f, "update"),
            ChangeKind::Rollback => write!(f, "rollback"),
            ChangeKind::PrepareFailed => write!(f, "prepare-failed"),
        }
    }
}

/// One journal entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// Schema version of this document.
    api_version: String,
    /// Unix timestamp of the change.
    timestamp: i64,
    /// Update ID this entry belongs to.
    update_id: String,
    /// Client fingerprint or `system`.
    author: String,
    /// The kind of operation.
    kind: ChangeKind,
    /// The catalog release that failed to boot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed_version: Option<String>,
    /// Why the update was rolled back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl Entry {
    /// Creates a journal entry for the given change.
    #[must_use = "dropping it discards the journal entry"]
    pub(crate) fn new(update_id: &str, author: &str, kind: ChangeKind) -> Self {
        Self {
            api_version: API_VERSION.to_owned(),
            timestamp: 0,
            update_id: update_id.to_owned(),
            author: author.to_owned(),
            kind,
            failed_version: None,
            reason: None,
        }
    }

    /// Attaches failure outcome fields to the entry.
    #[must_use = "dropping it discards the recorded failure"]
    pub(crate) fn failed(mut self, failed_version: &str, reason: &str) -> Self {
        self.failed_version = Some(failed_version.to_owned());
        self.reason = Some(reason.to_owned());

        self
    }

    /// Deserializes and validates a journal entry from TOML.
    ///
    /// # Errors
    ///
    /// Returns an error when parsing fails or the entry uses an unknown schema version.
    pub(crate) fn from_toml(bytes: &str) -> Result<Self> {
        let entry: Self = toml::from_str(bytes).context("Failed to parse journal entry")?;

        if entry.api_version != API_VERSION {
            anyhow::bail!("unsupported api_version: {}", entry.api_version);
        }

        Ok(entry)
    }

    /// Returns the Unix timestamp of the change.
    #[must_use = "callers need the time to order journal entries"]
    pub(crate) const fn timestamp(&self) -> i64 {
        self.timestamp
    }

    /// Returns the update ID this entry belongs to.
    #[must_use = "callers need the id to identify the update"]
    pub(crate) fn update_id(&self) -> &str {
        &self.update_id
    }

    /// Returns the author of the change.
    #[must_use = "callers need the author to attribute the change"]
    pub(crate) fn author(&self) -> &str {
        &self.author
    }

    /// Returns the kind of operation.
    #[must_use = "callers need the kind to render the entry"]
    pub(crate) const fn kind(&self) -> &ChangeKind {
        &self.kind
    }

    /// Returns the catalog release that failed to boot, for rollback entries.
    #[must_use = "callers must handle an entry with no failure"]
    pub(crate) fn failed_version(&self) -> Option<&str> {
        self.failed_version.as_deref()
    }

    /// Returns the rollback reason, for rollback entries.
    #[must_use = "callers must handle an entry with no failure reason"]
    pub(crate) fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// Serializes the journal entry to TOML.
    ///
    /// # Errors
    ///
    /// Returns an error when serialization fails.
    pub(crate) fn to_toml(&self) -> Result<String> {
        toml::to_string(self).context("Failed to serialize journal entry")
    }
}

/// Appends a journal entry and its config snapshot, then prunes old entries.
///
/// # Errors
///
/// Returns an error when the entry or its config snapshot cannot be written.
pub(crate) fn append(entry: &Entry, config: &str) -> Result<()> {
    let mut stamped = entry.clone();
    stamped.timestamp = now();

    let dir = Path::new(DIR).join(stem(stamped.timestamp, &stamped.update_id));
    std::fs::create_dir_all(&dir).context("Failed to create journal entry dir")?;

    let entry_toml = stamped.to_toml()?;
    AtomicFile::new(&dir.join("config.toml"), AllowOverwrite)
        .write(|file| file.write_all(config.as_bytes()))
        .context("Failed to write config snapshot")?;
    AtomicFile::new(&dir.join("entry.toml"), AllowOverwrite)
        .write(|file| file.write_all(entry_toml.as_bytes()))
        .context("Failed to write journal entry")?;

    prune();

    Ok(())
}

/// Returns the most recent journal entries, newest-first, up to `limit`.
///
/// # Errors
///
/// Returns an error when an entry cannot be read.
pub(crate) fn list(limit: usize) -> Result<Vec<Entry>> {
    if !Path::new(DIR).exists() {
        return Ok(Vec::new());
    }

    let mut dirs: Vec<PathBuf> = std::fs::read_dir(DIR)
        .context("Failed to read journal dir")?
        .filter_map(CoreResult::ok)
        .map(|entry| entry.path())
        .collect();
    dirs.sort_unstable();
    dirs.reverse();

    let mut entries: Vec<Entry> = dirs
        .into_iter()
        .filter_map(|dir| read_entry(&dir).ok())
        .collect();
    entries.truncate(limit.max(1));

    Ok(entries)
}

/// Returns the config snapshot recorded for `update_id`, or the live config when the ID is empty.
///
/// # Errors
///
/// Returns [`SnapshotError::MissingEntry`] when no journal entry matches the ID,
/// and [`SnapshotError::Read`] when the entry or snapshot cannot be read.
pub(crate) fn snapshot(update_id: &str) -> Result<String, SnapshotError> {
    snapshot_in(Path::new(DIR), update_id)
}

/// Returns the config snapshot recorded for `update_id` under `dir`.
pub(crate) fn snapshot_in(dir: &Path, update_id: &str) -> Result<String, SnapshotError> {
    if update_id.is_empty() {
        return std::fs::read_to_string(CONFIG_PATH)
            .context("Failed to read current config")
            .map_err(SnapshotError::Read);
    }

    let entry_dir = find_entry_dir_in(dir, update_id)
        .context("Failed to read journal dir")
        .map_err(SnapshotError::Read)?
        .ok_or(SnapshotError::MissingEntry)?;

    std::fs::read_to_string(entry_dir.join("config.toml"))
        .context("Failed to read journal config snapshot")
        .map_err(SnapshotError::Read)
}

/// Returns the rollback reason recorded for `update_id`, if any.
pub(crate) fn find(update_id: &str) -> Option<Entry> {
    let dir = find_entry_dir_in(Path::new(DIR), update_id).ok()??;

    read_entry(&dir).ok()
}

fn read_entry(dir: &Path) -> Result<Entry> {
    Entry::from_toml(
        &std::fs::read_to_string(dir.join("entry.toml")).context("Failed to read journal entry")?,
    )
}

fn find_entry_dir_in(dir: &Path, update_id: &str) -> Result<Option<PathBuf>, IoError> {
    let entries = match std::fs::read_dir(dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };

    Ok(entries
        .filter_map(CoreResult::ok)
        .map(|entry| entry.path())
        .find(|entry| {
            entry
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(&format!("-{update_id}")))
        }))
}

fn prune() {
    let Ok(entries) = std::fs::read_dir(DIR) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(CoreResult::ok)
        .map(|entry| entry.path())
        .collect();

    if dirs.len() <= MAX_ENTRIES {
        return;
    }

    dirs.sort_unstable();
    let to_delete = dirs.len().saturating_sub(MAX_ENTRIES);

    for dir in dirs.iter().take(to_delete) {
        if let Err(e) = std::fs::remove_dir_all(dir) {
            eprintln!("Failed to prune journal entry {}: {e}", dir.display());
        }
    }
}

fn stem(timestamp: i64, update_id: &str) -> String {
    format!("{timestamp:020}-{update_id}")
}

pub(crate) fn now() -> i64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);

    i64::try_from(since_epoch.unwrap_or_default().as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn temp_journal() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let journal = dir.path().join("journal");

        (dir, journal)
    }

    fn write_entry(dir: &Path, entry: &Entry, config: &str) {
        std::fs::create_dir_all(dir).expect("create entry dir");
        std::fs::write(
            dir.join("entry.toml"),
            entry.to_toml().expect("serialize entry"),
        )
        .expect("write entry");
        std::fs::write(dir.join("config.toml"), config).expect("write config");
    }

    fn snapshot_from(dir: &Path, update_id: &str) -> Result<String> {
        let entry_dir = dir
            .read_dir()?
            .filter_map(CoreResult::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&format!("-{update_id}")))
            })
            .context("No journal entry found")?;

        std::fs::read_to_string(entry_dir.join("config.toml")).context("Failed to read snapshot")
    }

    fn rollback_from(dir: &Path, update_id: &str) -> Option<String> {
        let entry_dir = dir
            .read_dir()
            .ok()?
            .filter_map(CoreResult::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&format!("-{update_id}")))
            })?;

        read_entry(&entry_dir).ok()?.reason().map(str::to_owned)
    }

    fn prune_from(dir: &Path, max: usize) {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("read dir")
            .filter_map(CoreResult::ok)
            .map(|entry| entry.path())
            .collect();
        if dirs.len() <= max {
            return;
        }
        dirs.sort_unstable();
        let to_delete = dirs.len().saturating_sub(max);

        for path in dirs.iter().take(to_delete) {
            std::fs::remove_dir_all(path).expect("prune");
        }
    }

    fn list_from(dir: &Path, limit: usize) -> Result<Vec<Entry>> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(CoreResult::ok)
            .map(|entry| entry.path())
            .collect();
        dirs.sort_unstable();
        dirs.reverse();

        let entries: Vec<Entry> = dirs
            .into_iter()
            .filter_map(|dir| read_entry(&dir).ok())
            .take(limit)
            .collect();

        Ok(entries)
    }

    #[test]
    fn stem_is_sortable() {
        // ARRANGE / ACT / ASSERT
        assert!(stem(1000, "a") < stem(2000, "b"));
        assert_eq!(stem(1, "install"), "00000000000000000001-install");
    }

    #[test]
    fn entry_toml_round_trip_preserves_fields() {
        // ARRANGE
        let mut entry = Entry::new("update-1734", "a1b2", ChangeKind::Update);
        entry.timestamp = 1_700_000_000;

        // ACT
        let serialized = entry.to_toml().expect("serialize");
        let parsed = Entry::from_toml(&serialized).expect("deserialize");

        // ASSERT
        assert_eq!(parsed, entry);
        assert!(serialized.contains("api_version = \"muak.dev/journal/v1-beta\""));
    }

    #[test]
    fn rollback_entry_round_trips_outcome_fields() {
        // ARRANGE / ACT
        let mut entry = Entry::new("update-1734", "system", ChangeKind::Rollback)
            .failed("v2", "health check failed");
        entry.timestamp = 1;
        let parsed = Entry::from_toml(&entry.to_toml().expect("serialize")).expect("deserialize");

        // ASSERT
        assert_eq!(parsed.kind(), &ChangeKind::Rollback);
        assert_eq!(parsed.failed_version(), Some("v2"));
        assert_eq!(parsed.reason(), Some("health check failed"));
    }

    #[test]
    fn prepare_failed_entry_round_trips_and_displays() {
        // ARRANGE
        let mut entry = Entry::new("prepare-1700000000", "a1b2", ChangeKind::PrepareFailed)
            .failed("v2", "fetch failed: connection refused");
        entry.timestamp = 1_700_000_000;

        // ACT
        let serialized = entry.to_toml().expect("serialize");
        let parsed = Entry::from_toml(&serialized).expect("deserialize");
        let kind = parsed.kind().to_string();

        // ASSERT
        assert!(
            serialized.contains("kind = \"prepare-failed\""),
            "{serialized}"
        );
        assert_eq!(parsed, entry);
        assert_eq!(kind, "prepare-failed");
        assert_eq!(parsed.failed_version(), Some("v2"));
        assert_eq!(parsed.reason(), Some("fetch failed: connection refused"));
    }

    #[test]
    fn plain_entry_has_no_rollback_fields() {
        // ARRANGE / ACT
        let mut entry = Entry::new("install", "system", ChangeKind::Install);
        entry.timestamp = 1;
        let serialized = entry.to_toml().expect("serialize");

        // ASSERT
        assert!(!serialized.contains("failed_version"));
        assert!(!serialized.contains("reason"));
    }

    #[test]
    fn from_toml_rejects_unknown_api_version() {
        // ARRANGE
        let bytes = "api_version = \"muak.dev/journal/v999\"\ntimestamp = 1\nupdate_id = \"u\"\nauthor = \"a\"\nkind = \"update\"\n";

        // ACT / ASSERT
        let error = Entry::from_toml(bytes).unwrap_err();
        assert!(error.to_string().contains("api_version"), "{error}");
    }

    #[test]
    fn from_toml_rejects_missing_api_version() {
        // ARRANGE
        let bytes = "timestamp = 1\nupdate_id = \"u\"\nauthor = \"a\"\nkind = \"update\"\n";

        // ACT / ASSERT
        let error = Entry::from_toml(bytes).unwrap_err();
        assert!(error.to_string().contains("Failed to parse"), "{error}");
    }

    #[test]
    fn record_list_and_snapshot_round_trip() {
        // ARRANGE
        let (_guard, dir) = temp_journal();
        let first = stem(1000, "install");
        let second = stem(2000, "update-1734");
        write_entry(
            &dir.join(&first),
            &Entry::new("install", "system", ChangeKind::Install),
            "before = true",
        );
        write_entry(
            &dir.join(&second),
            &Entry::new("update-1734", "a1b2", ChangeKind::Update),
            "before = false",
        );

        // ACT
        let entries = list_from(&dir, 10).expect("list");
        let snapshot = snapshot_from(&dir, "update-1734").expect("snapshot");

        // ASSERT
        assert_eq!(entries.len(), 2, "both entries must be listed");
        assert_eq!(
            entries.first().expect("entry").update_id(),
            "update-1734",
            "newest first"
        );
        assert_eq!(snapshot, "before = false");
    }

    #[test]
    fn rollback_lookup_returns_reason() {
        // ARRANGE
        let (_guard, dir) = temp_journal();
        write_entry(
            &dir.join(stem(1000, "update-1734")),
            &Entry::new("update-1734", "system", ChangeKind::Rollback).failed("img:v2", "boom"),
            "old = true",
        );

        // ACT / ASSERT
        assert_eq!(rollback_from(&dir, "update-1734").as_deref(), Some("boom"));
        assert!(rollback_from(&dir, "update-9999").is_none());
    }

    #[test]
    fn prune_removes_oldest_entries_beyond_max() {
        // ARRANGE
        let (_guard, dir) = temp_journal();
        for ts in 0..5_i64 {
            let id = format!("update-{ts}");
            write_entry(
                &dir.join(stem(ts, &id)),
                &Entry::new(&id, "system", ChangeKind::Update),
                "config",
            );
        }

        // ACT
        prune_from(&dir, 3);

        // ASSERT
        let remaining: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(CoreResult::ok)
            .map(|entry| entry.path())
            .collect();
        assert_eq!(remaining.len(), 3, "oldest entries must be pruned");
    }

    #[test]
    fn snapshot_in_distinguishes_missing_entry_from_read_failure() {
        // ARRANGE
        let (_guard, dir) = temp_journal();
        write_entry(
            &dir.join(stem(1000, "update-broken")),
            &Entry::new("update-broken", "system", ChangeKind::Update),
            "config",
        );
        std::fs::remove_file(dir.join(stem(1000, "update-broken")).join("config.toml"))
            .expect("remove snapshot");

        // ACT
        let missing = snapshot_in(&dir, "update-absent");
        let unreadable = snapshot_in(&dir, "update-broken");

        // ASSERT
        assert!(matches!(missing, Err(SnapshotError::MissingEntry)));
        assert!(matches!(unreadable, Err(SnapshotError::Read(_))));
    }

    #[test]
    fn snapshot_in_treats_unreadable_journal_dir_as_read_failure() {
        // ARRANGE
        let dir = tempfile::tempdir().expect("tempdir");
        let not_a_dir = dir.path().join("journal-file");
        std::fs::write(&not_a_dir, "not a directory").expect("write file");

        // ACT
        let result = snapshot_in(&not_a_dir, "update-any");
        let absent = snapshot_in(&dir.path().join("missing"), "update-any");

        // ASSERT
        assert!(matches!(result, Err(SnapshotError::Read(_))));
        assert!(matches!(absent, Err(SnapshotError::MissingEntry)));
    }
}
