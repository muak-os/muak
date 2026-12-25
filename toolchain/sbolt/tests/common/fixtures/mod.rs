//! Committed Secure Boot key hierarchy fixtures shared by the sbolt integration tests.
//!
//! These are minimal static identities for load, enroll, and clear tests; production
//! profile and chain behaviour is covered by the sbolt certificate and key unit tests.

mod pem;

use std::path::Path;

use sbolt::error::Result;
use sbolt::keys::hierarchy::Bundle;
use sbolt::keys::storage::load_hierarchy;

const OWNER_GUID: &str = "f4a19e8f-0123-4567-89ab-8d7a5f4e3c2b";

/// Writes the fixture hierarchy files into `dir` and loads them back.
///
/// # Errors
///
/// Returns an error if the fixture files cannot be written or loaded.
pub(crate) fn seed_fixture_hierarchy(dir: &Path) -> Result<Bundle> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("pk.key"), pem::PK_KEY)?;
    std::fs::write(dir.join("pk.crt"), pem::PK_CERT)?;
    std::fs::write(dir.join("kek.key"), pem::KEK_KEY)?;
    std::fs::write(dir.join("kek.crt"), pem::KEK_CERT)?;
    std::fs::write(dir.join("db.key"), pem::DB_KEY)?;
    std::fs::write(dir.join("db.crt"), pem::DB_CERT)?;
    std::fs::write(dir.join("owner.guid"), OWNER_GUID)?;

    load_hierarchy(dir)
}
