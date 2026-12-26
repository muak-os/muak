//! Log entry and stream/level model types.

use serde::{Deserialize, Serialize};

/// Output stream a log line was captured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    /// Standard output stream.
    Stdout,
    /// Standard error stream.
    Stderr,
}

/// Severity level for a log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Failure that prevents further operation.
    Error,
    /// Recoverable problem worth surfacing.
    Warn,
    /// Normal operational message.
    Info,
    /// Diagnostic detail for development.
    Debug,
}

impl TryFrom<u8> for Level {
    type Error = u8;

    fn try_from(number: u8) -> Result<Self, u8> {
        match number {
            0..=3 => Ok(Self::Error),
            4 => Ok(Self::Warn),
            5 | 6 => Ok(Self::Info),
            7 => Ok(Self::Debug),
            other => Err(other),
        }
    }
}

/// A single captured log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Capture timestamp preserving the legacy nanosecond value.
    pub timestamp: u64,
    /// Name of the service that produced the line.
    pub service: String,
    /// Stream the line was read from.
    pub stream: Stream,
    /// Captured line content.
    pub message: String,
    /// Severity assigned to the line.
    pub level: Level,
}

/// Ordered list of log entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entries {
    /// Log entries in server-defined order.
    pub entries: Vec<Entry>,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    use super::{Entries, Entry, Level, Stream};

    fn roundtrip<T>(value: &T)
    where
        T: Serialize + DeserializeOwned + PartialEq + core::fmt::Debug,
    {
        let json = serde_json::to_string(value).expect("serializes value");
        let decoded: T = serde_json::from_str(&json).expect("deserializes value");
        assert_eq!(&decoded, value, "roundtrip must preserve value");
    }

    #[test]
    fn level_try_from_maps_syslog_priorities() {
        // ARRANGE
        let cases = [
            (0_u8, Level::Error),
            (1_u8, Level::Error),
            (2_u8, Level::Error),
            (3_u8, Level::Error),
            (4_u8, Level::Warn),
            (5_u8, Level::Info),
            (6_u8, Level::Info),
            (7_u8, Level::Debug),
        ];

        // ACT
        let converted: Vec<Result<Level, u8>> = cases
            .iter()
            .copied()
            .map(|(number, _)| Level::try_from(number))
            .collect();
        let out_of_range = [Level::try_from(8_u8), Level::try_from(255_u8)];

        // ASSERT
        for ((_, expected), result) in cases.into_iter().zip(converted) {
            assert_eq!(result, Ok(expected));
        }
        assert_eq!(out_of_range, [Err(8_u8), Err(255_u8)]);
    }

    #[test]
    fn level_ordering_ascends_from_error_to_debug() {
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
    fn log_types_roundtrip_with_snake_case_fields() {
        // ARRANGE
        let entry = Entry {
            timestamp: 42_u64,
            service: "kernel".to_owned(),
            stream: Stream::Stderr,
            message: "hello".to_owned(),
            level: Level::Warn,
        };
        let entries = Entries {
            entries: vec![entry.clone()],
        };

        // ACT
        let entry_json = serde_json::to_value(&entry).expect("serializes entry");
        let entries_json = serde_json::to_value(&entries).expect("serializes entries");
        let with_unknown: Entries = serde_json::from_value(json!({
            "entries": [{
                "timestamp": 42_u64,
                "service": "kernel",
                "stream": "stderr",
                "message": "hello",
                "level": "warn",
                "future": true
            }],
            "extra": 1_i32
        }))
        .expect("ignores unknown fields");

        // ASSERT
        assert_eq!(
            entry_json,
            json!({
                "timestamp": 42_u64,
                "service": "kernel",
                "stream": "stderr",
                "message": "hello",
                "level": "warn"
            })
        );
        assert_eq!(
            entries_json,
            json!({
                "entries": [{
                    "timestamp": 42_u64,
                    "service": "kernel",
                    "stream": "stderr",
                    "message": "hello",
                    "level": "warn"
                }]
            })
        );
        assert_eq!(with_unknown.entries.len(), 1);
        roundtrip(&entry);
        roundtrip(&entries);
    }

    #[test]
    fn log_enums_use_snake_case_names() {
        // ARRANGE
        let streams = [
            (Stream::Stdout, json!("stdout")),
            (Stream::Stderr, json!("stderr")),
        ];
        let levels = [
            (Level::Error, json!("error")),
            (Level::Warn, json!("warn")),
            (Level::Info, json!("info")),
            (Level::Debug, json!("debug")),
        ];

        // ACT
        for (stream, expected) in streams {
            // ASSERT
            assert_eq!(
                serde_json::to_value(stream).expect("serializes stream"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<Stream>(expected).expect("deserializes stream"),
                stream
            );
        }
        for (level, expected) in levels {
            // ASSERT
            assert_eq!(
                serde_json::to_value(level).expect("serializes level"),
                expected
            );
            assert_eq!(
                serde_json::from_value::<Level>(expected).expect("deserializes level"),
                level
            );
        }
    }
}
