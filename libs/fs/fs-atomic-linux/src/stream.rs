//! Buffered copying of a fixed number of bytes into a file.

use std::fs::File;
use std::io::{self, Read, Write as _};
use std::path::Path;

use crate::AtomicError;

const BUFFER_SIZE: usize = 8192;

pub(crate) enum Fault {
    Io(io::Error),
    ShortRead,
}

impl Fault {
    pub(crate) fn into_error<E>(self, path: &Path, expected: u64) -> AtomicError<E> {
        match self {
            Self::Io(source) => AtomicError::Io {
                path: path.to_path_buf(),
                source,
            },
            Self::ShortRead => AtomicError::ShortRead {
                path: path.to_path_buf(),
                expected,
            },
        }
    }
}

pub(crate) fn copy(file: &mut File, size: u64, reader: &mut dyn Read) -> Result<(), Fault> {
    let mut buffer = [0_u8; BUFFER_SIZE];
    let mut remaining = size;
    while remaining > 0 {
        let want = buffer
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let (chunk, _) = buffer.split_at_mut(want);
        let read = reader.read(chunk).map_err(Fault::Io)?;
        if read == 0 {
            return Err(Fault::ShortRead);
        }
        let (written, _) = buffer.split_at(read);
        file.write_all(written).map_err(Fault::Io)?;
        remaining = remaining.saturating_sub(u64::try_from(read).unwrap_or(u64::MAX));
    }

    Ok(())
}
