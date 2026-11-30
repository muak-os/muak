//! Formatting and `std::error::Error` implementation for `AtomicError`.

use core::fmt;
use std::error;

use crate::AtomicError;

impl<E: fmt::Display + fmt::Debug> fmt::Display for AtomicError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Io {
                ref path,
                ref source,
            } => write!(f, "I/O error at {}: {source}", path.display()),
            Self::Unsupported { ref path, feature } => {
                write!(f, "unsupported {feature} at {}", path.display())
            }
            Self::ShortRead { ref path, expected } => write!(
                f,
                "short read writing {}: expected {expected} bytes",
                path.display()
            ),
            Self::User(ref error) => write!(f, "user error: {error}"),
        }
    }
}

impl<E: fmt::Display + fmt::Debug> error::Error for AtomicError<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match *self {
            Self::Io { ref source, .. } => Some(source),
            Self::Unsupported { .. } | Self::ShortRead { .. } | Self::User(_) => None,
        }
    }
}
