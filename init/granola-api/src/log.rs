//! Log entry model and the read-side port used to query and follow logs.

use core::future::Future;

use tokio::sync::broadcast;

/// Severity level for a log entry, using syslog priority values as discriminants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    /// Failure that prevents further operation.
    Error = 3,
    /// Recoverable problem worth surfacing.
    Warn = 4,
    /// Normal operational message.
    Info = 6,
    /// Diagnostic detail for development.
    Debug = 7,
}

impl TryFrom<u8> for Level {
    type Error = ();

    fn try_from(number: u8) -> Result<Self, ()> {
        match number {
            0..=3 => Ok(Self::Error),
            4 => Ok(Self::Warn),
            5 | 6 => Ok(Self::Info),
            7 => Ok(Self::Debug),
            _ => Err(()),
        }
    }
}

/// Which output stream a log line came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stream {
    /// Standard output of the process.
    Stdout,
    /// Standard error of the process.
    Stderr,
}

/// A single captured log line.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Capture time in nanoseconds since the Unix epoch.
    pub timestamp_nanos: u64,
    /// Name of the service that produced the line.
    pub service: String,
    /// Stream the line was read from.
    pub stream: Stream,
    /// Severity assigned to the line.
    pub level: Level,
    /// Captured line content.
    pub message: String,
}

/// Read-side port over stored and live log entries.
pub trait Source {
    /// Queries stored log entries, optionally filtered to one service.
    fn query(
        &self,
        service: Option<String>,
        tail: usize,
    ) -> impl Future<Output = Vec<Entry>> + Send;

    /// Subscribes to live log entries.
    fn subscribe(&self) -> impl Future<Output = Option<broadcast::Receiver<Entry>>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_ordering() {
        // ARRANGE
        let levels = [Level::Error, Level::Warn, Level::Info, Level::Debug];

        // ACT
        let ascending = levels
            .iter()
            .zip(levels.iter().skip(1))
            .all(|(lower, higher)| lower < higher);

        // ASSERT
        assert!(ascending, "levels should ascend from Error to Debug");
    }

    #[test]
    fn level_try_from_maps_syslog_priorities() {
        // ARRANGE
        let cases = [
            (0_u8, Level::Error),
            (1, Level::Error),
            (2, Level::Error),
            (3, Level::Error),
            (4, Level::Warn),
            (5, Level::Info),
            (6, Level::Info),
            (7, Level::Debug),
        ];

        // ACT
        let converted: Vec<Result<Level, ()>> = cases
            .iter()
            .copied()
            .map(|(number, _)| Level::try_from(number))
            .collect();
        let out_of_range = Level::try_from(8_u8);

        // ASSERT
        for ((_, expected), result) in cases.into_iter().zip(converted) {
            assert_eq!(result, Ok(expected));
        }
        assert_eq!(out_of_range, Err(()));
    }
}
