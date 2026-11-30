//! Atomic replacement that keeps the previous version in a sibling file.

use core::convert::Infallible;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::{AtomicError, AtomicSlot, Outcome, stream, sys};

const NEW_SUFFIX: &str = ".new";
const OLD_SUFFIX: &str = ".old";

impl<'a> AtomicSlot<'a> {
    /// Creates a handle for `path`.
    #[must_use = "the handle has no effect until a write is started"]
    pub fn new<P: AsRef<Path> + ?Sized>(path: &'a P) -> Self {
        Self {
            path: path.as_ref(),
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

    /// Returns the sibling path holding the previous version.
    #[must_use = "the path is the caller visible information"]
    pub fn previous_path(&self) -> PathBuf {
        sys::sibling(self.path, OLD_SUFFIX)
    }

    /// Writes the destination through the callback and commits it atomically.
    ///
    /// Any crash state left by a previous run is recovered first. If syncing
    /// the parent directory fails after the final rename, the file may already
    /// be replaced. If moving the new file to `.old` fails after a successful
    /// exchange, the live file is already the new content and `.new` holds the
    /// previous version as an orphan that the next recovery discards.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::User`] when the callback fails,
    /// [`AtomicError::Unsupported`] when the filesystem cannot exchange two
    /// files atomically, and [`AtomicError::Io`] for any other filesystem
    /// failure.
    pub fn write<T, E, Callback>(&self, callback: Callback) -> Result<T, AtomicError<E>>
    where
        Callback: FnOnce(&mut File) -> Result<T, E>,
    {
        self.recover()
            .map_err(|error| error.map_user(|never| match never {}))?;
        let (mut guard, mut file) = sys::create_fixed(self.path, NEW_SUFFIX, self.mode)
            .map_err(|source| sys::io_error(self.path, source))?;
        let value = match callback(&mut file) {
            Ok(value) => value,
            Err(error) => return Err(AtomicError::User(error)),
        };
        sys::finish(&mut file, &guard)?;
        match swap(guard.path(), self.path)? {
            Swap::Exchanged => {
                guard.disarm();
                sys::rename(guard.path(), &sys::sibling(self.path, OLD_SUFFIX))?;
            }
            Swap::Moved => guard.disarm(),
        }
        sys::sync_parent(self.path)?;
        Ok(value)
    }

    /// Streams exactly `size` bytes from `reader` into the destination.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::ShortRead`] when the reader ends early, leaving
    /// the live file and its previous version untouched, plus the errors
    /// documented on [`AtomicSlot::write`].
    pub fn write_stream(
        &self,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), AtomicError<Infallible>> {
        let path = self.path;
        self.write(|file| stream::copy(file, size, reader))
            .map_err(|error| error.map_user(|fault| fault.into_error(path, size)))
    }

    /// Restores the previous version to the live path.
    ///
    /// After a crash between the exchange and the move to `.old`, `.new` holds
    /// the true previous version while `.old` is one generation older, so this
    /// call can roll back two generations at once. A failure while removing
    /// `.old` or `.new` is reported after the live path has already been
    /// swapped.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::Unsupported`] when the filesystem cannot exchange
    /// two files atomically, and [`AtomicError::Io`] for any filesystem
    /// failure.
    pub fn restore_previous(&self) -> Result<Outcome, AtomicError<Infallible>> {
        let old = self.previous_path();
        if !sys::exists(&old)? {
            return Ok(Outcome::Nothing);
        }
        let new = sys::sibling(self.path, NEW_SUFFIX);
        match swap(&old, self.path)? {
            Swap::Exchanged => {
                sys::remove(&old)?;
                sys::remove(&new)?;
            }
            Swap::Moved => {
                sys::remove(&new)?;
            }
        }
        sys::sync_parent(self.path)?;
        Ok(Outcome::Restored)
    }

    /// Removes the previous version and any stale temporary file.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::Io`] when a file cannot be removed or the parent
    /// directory cannot be synced.
    pub fn discard_previous(&self) -> Result<Outcome, AtomicError<Infallible>> {
        let removed_old = sys::remove(&self.previous_path())?;
        let removed_new = sys::remove(&sys::sibling(self.path, NEW_SUFFIX))?;
        if !removed_old && !removed_new {
            return Ok(Outcome::Nothing);
        }
        sys::sync_parent(self.path)?;
        Ok(Outcome::Discarded)
    }

    /// Repairs the state left by a crash.
    ///
    /// # Errors
    ///
    /// Returns [`AtomicError::Io`] when a filesystem operation fails.
    pub fn recover(&self) -> Result<Outcome, AtomicError<Infallible>> {
        let old = self.previous_path();
        let new = sys::sibling(self.path, NEW_SUFFIX);
        if !sys::exists(self.path)? && sys::exists(&old)? {
            sys::rename(&old, self.path)?;
            sys::remove(&new)?;
            sys::sync_parent(self.path)?;
            return Ok(Outcome::Recovered);
        }
        if sys::remove(&new)? {
            sys::sync_parent(self.path)?;
            return Ok(Outcome::Discarded);
        }
        Ok(Outcome::Nothing)
    }
}

pub(crate) enum Swap {
    Exchanged,
    Moved,
}

fn swap<E>(source: &Path, dest: &Path) -> Result<Swap, AtomicError<E>> {
    match sys::exchange(source, dest) {
        Ok(()) => Ok(Swap::Exchanged),
        Err(AtomicError::Io {
            source: ref error, ..
        }) if error.kind() == io::ErrorKind::NotFound => {
            sys::rename(source, dest)?;
            Ok(Swap::Moved)
        }
        Err(error) => Err(error),
    }
}
