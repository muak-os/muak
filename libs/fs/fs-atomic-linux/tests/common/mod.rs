//! Shared fixtures for the atomic file and slot integration tests.

#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

pub(crate) struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("create temp dir"),
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub(crate) fn write(&self, name: &str, data: &[u8]) {
        fs::write(self.path(name), data).expect("write fixture file");
    }

    pub(crate) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).expect("read fixture file")
    }

    pub(crate) fn mode(&self, name: &str) -> u32 {
        fs::metadata(self.path(name))
            .expect("stat fixture file")
            .permissions()
            .mode()
            & 0o7777
    }

    pub(crate) fn set_mode(&self, name: &str, mode: u32) {
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(mode))
            .expect("set fixture mode");
    }

    pub(crate) fn entries(&self) -> Vec<OsString> {
        let mut names: Vec<OsString> = fs::read_dir(self.dir.path())
            .expect("read fixture dir")
            .map(|entry| entry.expect("read fixture entry").file_name())
            .collect();
        names.sort();

        names
    }
}

pub(crate) struct FailingReader;

impl std::io::Read for FailingReader {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("reader failed"))
    }
}

pub(crate) fn assert_entries(fixture: &Fixture, expected: &[&str]) {
    let mut want: Vec<OsString> = expected.iter().copied().map(OsString::from).collect();
    want.sort();
    assert_eq!(fixture.entries(), want);
}
