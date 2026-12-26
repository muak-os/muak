//! Log entry model and query types used to read service logs.

use core::error::Error;
use core::fmt;
use core::num::NonZeroUsize;

/// Severity level for a log entry, using syslog priority values as discriminants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    type Error = ParseLevelError;

    fn try_from(number: u8) -> Result<Self, ParseLevelError> {
        match number {
            0..=3 => Ok(Self::Error),
            4 => Ok(Self::Warn),
            5 | 6 => Ok(Self::Info),
            7 => Ok(Self::Debug),
            _ => Err(ParseLevelError),
        }
    }
}

/// Error returned when a syslog priority number cannot be mapped to a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLevelError;

impl fmt::Display for ParseLevelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown log level priority")
    }
}

impl Error for ParseLevelError {}

/// Which output stream a log line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stream {
    /// Standard output of the process.
    Stdout,
    /// Standard error of the process.
    Stderr,
}

/// A single captured log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Capture time in nanoseconds since the Unix epoch.
    pub timestamp_nanos: u64,
    /// Name of the service that produced the line.
    pub service: &'a str,
    /// Stream the line was read from.
    pub stream: Stream,
    /// Severity assigned to the line.
    pub level: Level,
    /// Captured line content.
    pub message: &'a str,
}

/// Number of trailing log entries requested by a query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tail {
    /// Every stored entry.
    #[default]
    All,
    /// Only the last `n` entries.
    Last(NonZeroUsize),
}

impl Tail {
    /// Converts a requested entry count, treating zero as every entry.
    #[must_use = "callers need the normalized tail selection"]
    pub const fn from_count(count: usize) -> Self {
        match NonZeroUsize::new(count) {
            Some(count) => Self::Last(count),
            None => Self::All,
        }
    }
}

/// Filter applied to stored log entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Query<'a> {
    /// Restricts results to one service when set.
    pub service: Option<&'a str>,
    /// Number of trailing entries to return.
    pub tail: Tail,
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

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
        let converted: [Result<Level, ParseLevelError>; 8] =
            cases.map(|(number, _)| Level::try_from(number));
        let out_of_range = Level::try_from(8_u8);

        // ASSERT
        for ((_, expected), result) in cases.into_iter().zip(converted) {
            assert_eq!(result, Ok(expected));
        }
        assert_eq!(out_of_range, Err(ParseLevelError));
    }

    #[test]
    fn parse_level_error_display_and_error_trait() {
        // ARRANGE
        let error = ParseLevelError;

        // ACT
        let rendered = error.to_string();
        let as_error: &dyn Error = &error;

        // ASSERT
        assert_eq!(rendered, "unknown log level priority");
        assert_eq!(as_error.to_string(), "unknown log level priority");
    }

    #[test]
    fn entry_borrows_service_and_message() {
        // ARRANGE
        let service = "myservice";
        let message = "started";

        // ACT
        let entry = Entry {
            timestamp_nanos: 123,
            service,
            stream: Stream::Stdout,
            level: Level::Info,
            message,
        };
        let copied = entry;

        // ASSERT
        assert_eq!(copied.timestamp_nanos, 123);
        assert_eq!(copied.service, service);
        assert_eq!(copied.stream, Stream::Stdout);
        assert_eq!(copied.level, Level::Info);
        assert_eq!(copied.message, message);
    }

    #[test]
    fn tail_from_count_maps_zero_to_all() {
        // ARRANGE
        let nonzero = NonZeroUsize::new(5).expect("5 is nonzero");

        // ACT
        let zero = Tail::from_count(0);
        let count = Tail::from_count(5);
        let maximum = Tail::from_count(usize::MAX);

        // ASSERT
        assert_eq!(zero, Tail::All);
        assert_eq!(count, Tail::Last(nonzero));
        assert_eq!(
            maximum,
            Tail::Last(NonZeroUsize::new(usize::MAX).expect("usize::MAX is nonzero"))
        );
    }

    #[test]
    fn tail_default_is_all() {
        // ARRANGE
        let expected = Tail::All;

        // ACT
        let actual = Tail::default();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn query_default_has_no_service_filter_and_all_tail() {
        // ARRANGE
        let expected = Query {
            service: None,
            tail: Tail::All,
        };

        // ACT
        let actual = Query::default();

        // ASSERT
        assert_eq!(actual, expected);
    }

    #[test]
    fn query_borrows_service_filter() {
        // ARRANGE
        let service = "myservice";
        let tail = Tail::from_count(10);

        // ACT
        let query = Query {
            service: Some(service),
            tail,
        };

        // ASSERT
        assert_eq!(query.service, Some(service));
        assert_eq!(query.tail, tail);
    }
}
