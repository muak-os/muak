//! Atomic replacement of a single file.

use core::convert::Infallible;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::{AtomicError, AtomicFile, Overwrite, stream, sys};

impl<'a> AtomicFile<'a> {
    /// Creates a handle for `path` with the given overwrite policy.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use fs_atomic_linux::{AtomicFile, DisallowOverwrite};
    ///
    /// let _config = AtomicFile::new("config.toml", DisallowOverwrite);
    /// ```
    #[must_use = "the handle has no effect until a write is started"]
    pub fn new<P: AsRef<Path> + ?Sized, O: Into<Overwrite>>(path: &'a P, overwrite: O) -> Self {
        Self {
            path: path.as_ref(),
            overwrite: overwrite.into(),
            mode: None,
        }
    }

    /// Overrides the mode of the committed file.
    ///
    /// Without an override the mode of an existing destination is preserved,
    /// and new files use `0o666` filtered by the process umask.
    #[must_use = "the builder returns the configured handle"]
    pub const fn mode(mut self, mode: u32) -> Self {
        self.mode = Some(mode);
        self
    }

    /// Writes the destination through the callback and commits it atomically.
    ///
    /// A callback error leaves the destination untouched. The destination is
    /// replaced as soon as the rename succeeds, so a failure while syncing the
    /// parent directory afterwards reports [`AtomicError::Io`] even though the
    /// new content is already visible.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::User`] when the callback fails,
    /// [`AtomicError::Unsupported`] when the filesystem cannot perform the
    /// required atomic rename, and [`AtomicError::Io`] for any other filesystem
    /// failure. With [`Overwrite::Disallow`] an existing destination is
    /// reported as [`AtomicError::Io`] whose `source.kind()` is
    /// [`std::io::ErrorKind::AlreadyExists`].
    pub fn write<T, E, Callback>(&self, callback: Callback) -> Result<T, AtomicError<E>>
    where
        Callback: FnOnce(&mut File) -> Result<T, E>,
    {
        let (mut guard, mut file) = sys::create_unique(self.path, self.mode)
            .map_err(|source| sys::io_error(self.path, source))?;
        let value = match callback(&mut file) {
            Ok(value) => value,
            Err(error) => return Err(AtomicError::User(error)),
        };
        sys::finish(&mut file, &guard)?;
        match self.overwrite {
            Overwrite::Allow => sys::rename(guard.path(), self.path)?,
            Overwrite::Disallow => sys::rename_noreplace(guard.path(), self.path)?,
        }
        guard.disarm();
        sys::sync_parent(self.path)?;
        Ok(value)
    }

    /// Streams exactly `size` bytes from `reader` into the destination.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::ShortRead`] when the reader ends early, leaving
    /// the destination untouched, plus the errors documented on
    /// [`AtomicFile::write`].
    pub fn write_stream(
        &self,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), AtomicError<Infallible>> {
        let path = self.path;
        self.write(|file| stream::copy(file, size, reader))
            .map_err(|error| error.map_user(|fault| fault.into_error(path, size)))
    }
}
