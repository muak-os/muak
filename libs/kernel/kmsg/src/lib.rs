//! Kmsg - A small library for writing log messages to the kernel message buffer.
//!
//! This library provides direct access to `/dev/kmsg` for logging from early
//! boot processes and system daemons, with automatic fallback to stderr.

#![warn(missing_docs)]

mod sink;

extern crate alloc;

use alloc::borrow::Cow;
use std::sync::{Mutex, OnceLock};

use rustix::fd::OwnedFd;
use rustix::fs::{Mode, OFlags, open};
use rustix::io::{IoSlice, writev};
use sink::Sink;
use thiserror::Error;

/// Log an error message (priority 3).
///
/// # Examples
///
/// ```rust,no_run
/// let err = "permission denied";
///
/// // Using default component
/// kmsg::error!("Failed to open file: {}", err);
///
/// // Using dynamic component (@ prefix)
/// kmsg::error!(@ "network", "Connection failed: {}", err);
/// ```
#[macro_export]
macro_rules! error {
    (@ $component:expr, $($arg:tt)*) => {
        $crate::write_log($crate::Level::Error, Some($component), &format!($($arg)*))
    };
    ($($arg:tt)*) => {
        $crate::write_log($crate::Level::Error, None, &format!($($arg)*))
    };
}

/// Log a warning message (priority 4).
///
/// # Examples
///
/// ```rust,no_run
/// let key = "registry";
///
/// // Using default component
/// kmsg::warn!("Configuration file not found, using defaults");
///
/// // Using dynamic component (@ prefix)
/// kmsg::warn!(@ "config", "Missing key: {}", key);
/// ```
#[macro_export]
macro_rules! warn {
    (@ $component:expr, $($arg:tt)*) => {
        $crate::write_log($crate::Level::Warn, Some($component), &format!($($arg)*))
    };
    ($($arg:tt)*) => {
        $crate::write_log($crate::Level::Warn, None, &format!($($arg)*))
    };
}

/// Log an informational message (priority 6).
///
/// # Examples
///
/// ```rust,no_run
/// let port = 8080;
/// let vm_name = "web";
///
/// // Using default component
/// kmsg::info!("Server started on port {}", port);
///
/// // Using dynamic component (@ prefix)
/// kmsg::info!(@ "vm-manager", "VM {} is now running", vm_name);
/// ```
#[macro_export]
macro_rules! info {
    (@ $component:expr, $($arg:tt)*) => {
        $crate::write_log($crate::Level::Info, Some($component), &format!($($arg)*))
    };
    ($($arg:tt)*) => {
        $crate::write_log($crate::Level::Info, None, &format!($($arg)*))
    };
}

/// Log a debug message (priority 7).
///
/// This macro is only enabled when the `debug` feature is active.
/// When the feature is disabled, calls to `debug!` compile to nothing.
///
/// # Examples
///
/// ```rust,no_run
/// let args = ["--verbose"];
/// let token = "let";
///
/// // Using default component
/// kmsg::debug!("Entering function with args: {:?}", args);
///
/// // Using dynamic component (@ prefix)
/// kmsg::debug!(@ "parser", "Token: {:?}", token);
/// ```
#[cfg(feature = "debug")]
#[macro_export]
macro_rules! debug {
    (@ $component:expr, $($arg:tt)*) => {
        $crate::write_log($crate::Level::Debug, Some($component), &format!($($arg)*))
    };
    ($($arg:tt)*) => {
        $crate::write_log($crate::Level::Debug, None, &format!($($arg)*))
    };
}

/// Log a debug message when the `debug` feature is enabled; compiles away otherwise.
#[cfg(not(feature = "debug"))]
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {};
}

// Maximum atomic write size for `/dev/kmsg`.
const MAX_SIZE: usize = 992;

// Slices that make up one line: level, bracket, tag, closing bracket, message, newline.
const PIECES: usize = 6;
const IOVECS: usize = PIECES + 1;
const TRUNCATED_WARNING: &[u8] = b" [TRUNCATED]\n";
const FALLBACK_PREFIX: &[u8] = b"Failed to write to kmsg (falling back to stderr): ";
const PATH_ENV: &str = "KMSG_PATH";

static DEFAULT_COMPONENT: OnceLock<String> = OnceLock::new();
static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

#[repr(u8)]
#[derive(Debug, Clone, Copy)]
/// Kernel log severity levels.
pub enum Level {
    /// Error message (kernel log level 3).
    Error = 3,
    /// Warning message (kernel log level 4).
    Warn = 4,
    /// Informational message (kernel log level 6).
    Info = 6,
    /// Debug message (kernel log level 7).
    Debug = 7,
}

impl From<Level> for u8 {
    fn from(level: Level) -> Self {
        match level {
            Level::Error => 3,
            Level::Warn => 4,
            Level::Info => 6,
            Level::Debug => 7,
        }
    }
}

/// Error type for logger initialization.
#[derive(Debug, Error)]
pub enum InitError {
    /// The kmsg logger has already been initialized.
    #[error("logger already initialized")]
    AlreadyInitialized,
}

/// Initializes the default component used by logging macros and functions.
///
/// # Errors
///
/// Returns [`InitError::AlreadyInitialized`] when initialization has already happened.
pub fn init(component: &str) -> Result<(), InitError> {
    DEFAULT_COMPONENT
        .set(component.to_owned())
        .map_err(|_already_initialized| InitError::AlreadyInitialized)
}

/// Writes a formatted log message to kmsg (or stderr as fallback).
pub fn write_log(level: Level, component: Option<&str>, message: &str) {
    let component = component
        .or_else(|| DEFAULT_COMPONENT.get().map(String::as_str))
        .unwrap_or("");

    let pieces = line_pieces(level, component, message);
    ensure_fits(&pieces);
    write_or_stderr(sink(), &pieces);
}

/// Writes a plain message to kmsg with a trailing newline.
pub fn print(message: &str) {
    let pieces = [message.as_bytes(), b"\n", b"", b"", b"", b""];
    ensure_fits(&pieces);
    write_or_stderr(sink(), &pieces);
}

fn sink() -> &'static Mutex<Sink> {
    SINK.get_or_init(|| Mutex::new(Sink::open()))
}

fn open_sink() -> Option<OwnedFd> {
    open(
        path().as_ref(),
        OFlags::WRONLY | OFlags::CLOEXEC | OFlags::APPEND,
        Mode::empty(),
    )
    .ok()
}

fn path() -> Cow<'static, str> {
    std::env::var(PATH_ENV).map_or(Cow::Borrowed("/dev/kmsg"), Cow::Owned)
}

fn write_or_stderr(sink: &Mutex<Sink>, pieces: &[&[u8]; PIECES]) {
    if sink.lock().is_ok_and(|mut state| state.write(pieces)) {
        return;
    }

    // Hold the stderr lock so the whole fallback line is written atomically.
    let mut stderr = std::io::stderr().lock();
    drop(write_fallback(&mut stderr, pieces));
}

fn write_vectored(fd: &OwnedFd, pieces: &[&[u8]; PIECES]) -> bool {
    let (bufs, expected) = capped_iovecs(pieces);
    writev(fd, &bufs).is_ok_and(|written| written == expected)
}

fn write_fallback(fallback: &mut impl std::io::Write, pieces: &[&[u8]]) -> std::io::Result<()> {
    fallback.write_all(FALLBACK_PREFIX)?;

    for piece in pieces {
        fallback.write_all(piece)?;
    }

    Ok(())
}

const fn line_pieces<'a>(level: Level, component: &'a str, message: &'a str) -> [&'a [u8]; PIECES] {
    let (open, tag, close): (&'a [u8], &'a [u8], &'a [u8]) = if component.is_empty() {
        (b" ", b"", b"")
    } else {
        (b"[", component.as_bytes(), b"] ")
    };

    [
        level_prefix(level),
        open,
        tag,
        close,
        message.as_bytes(),
        b"\n",
    ]
}

const fn level_prefix(level: Level) -> &'static [u8] {
    match level {
        Level::Error => b"<3>",
        Level::Warn => b"<4>",
        Level::Info => b"<6>",
        Level::Debug => b"<7>",
    }
}

fn total_len(pieces: &[&[u8]]) -> usize {
    pieces
        .iter()
        .fold(0, |sum, piece| sum.saturating_add(piece.len()))
}

fn ensure_fits(pieces: &[&[u8]]) {
    debug_assert!(
        total_len(pieces) <= MAX_SIZE,
        "kmsg message exceeds MAX_SIZE ({} bytes, got {} bytes). \
         Messages larger than {} bytes may be split or interleaved by the kernel. \
         Please make the message shorter!",
        MAX_SIZE,
        total_len(pieces),
        MAX_SIZE
    );
}

fn capped_iovecs<'a>(pieces: &[&'a [u8]; PIECES]) -> ([IoSlice<'a>; IOVECS], usize) {
    let total = total_len(pieces);

    if total <= MAX_SIZE {
        let bufs = core::array::from_fn(|index| {
            let piece = pieces.get(index).copied().unwrap_or_default();
            IoSlice::new(piece)
        });

        return (bufs, total);
    }

    let mut remaining = MAX_SIZE.saturating_sub(TRUNCATED_WARNING.len());
    let bufs = core::array::from_fn(|index| {
        if index == PIECES {
            return IoSlice::new(TRUNCATED_WARNING);
        }

        let piece = pieces.get(index).copied().unwrap_or_default();
        let take = piece.len().min(remaining);
        remaining = remaining.saturating_sub(take);
        IoSlice::new(piece.get(..take).unwrap_or_default())
    });

    (bufs, MAX_SIZE)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard, OnceLock as TestOnceLock};

    use super::sink::WRITE_BUDGET;
    use super::*;

    static LOGGER_LOCK: TestOnceLock<Mutex<()>> = TestOnceLock::new();

    struct KmsgPathGuard {
        previous: Option<OsString>,
    }

    impl KmsgPathGuard {
        fn set(path: &Path) -> Self {
            let previous = std::env::var_os(PATH_ENV);
            // SAFETY: tests serialize env mutation with `LOGGER_LOCK`.
            unsafe {
                std::env::set_var(PATH_ENV, path);
            }

            Self { previous }
        }
    }

    impl Drop for KmsgPathGuard {
        fn drop(&mut self) {
            match self.previous.as_deref() {
                // SAFETY: tests serialize env mutation with `LOGGER_LOCK`.
                Some(previous) => unsafe { std::env::set_var(PATH_ENV, previous) },
                // SAFETY: tests serialize env mutation with `LOGGER_LOCK`.
                None => unsafe { std::env::remove_var(PATH_ENV) },
            }
        }
    }

    struct SharedOutput {
        _env: KmsgPathGuard,
        _lock: MutexGuard<'static, ()>,
        path: PathBuf,
    }

    fn logger_lock() -> &'static Mutex<()> {
        LOGGER_LOCK.get_or_init(|| Mutex::new(()))
    }

    fn temp_kmsg_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kmsg-{name}-{}", std::process::id()))
    }

    fn prepare_output_file(name: &str) -> PathBuf {
        let path = temp_kmsg_file(name);
        // Truncate in place: the cached sink fd keeps the original inode.
        fs::write(&path, b"").expect("temporary kmsg file must be creatable");
        path
    }

    fn open_append(path: &Path) -> OwnedFd {
        open(
            path,
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::APPEND,
            Mode::empty(),
        )
        .expect("temporary kmsg file must be openable")
    }

    fn sink_with_fd(fd: OwnedFd) -> Mutex<Sink> {
        Mutex::new(Sink {
            fd: Some(fd),
            writes: 0,
        })
    }

    fn capture_line(name: &str, level: Level, component: &str, message: &str) -> Vec<u8> {
        let path = prepare_output_file(name);
        let sink = sink_with_fd(open_append(&path));
        write_or_stderr(&sink, &line_pieces(level, component, message));
        fs::read(&path).expect("written kmsg output must be readable")
    }

    fn shared_output() -> SharedOutput {
        let lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let path = prepare_output_file("shared");
        let env = KmsgPathGuard::set(&path);
        assert!(
            sink()
                .lock()
                .expect("shared kmsg sink must not be poisoned")
                .fd
                .is_some(),
            "the shared kmsg sink must be openable"
        );

        SharedOutput {
            _env: env,
            _lock: lock,
            path,
        }
    }

    fn read_shared(output: &SharedOutput) -> String {
        fs::read_to_string(&output.path).expect("shared kmsg output must be readable")
    }

    #[test]
    fn level_numeric_values() {
        // ARRANGE

        // ACT

        // ASSERT
        assert_eq!(u8::from(Level::Error), 3);
        assert_eq!(u8::from(Level::Warn), 4);
        assert_eq!(u8::from(Level::Info), 6);
        assert_eq!(u8::from(Level::Debug), 7);
    }

    #[test]
    fn level_debug_repr() {
        // ARRANGE

        // ACT

        // ASSERT
        assert_eq!(format!("{:?}", Level::Error), "Error");
        assert_eq!(format!("{:?}", Level::Warn), "Warn");
        assert_eq!(format!("{:?}", Level::Info), "Info");
        assert_eq!(format!("{:?}", Level::Debug), "Debug");
    }

    #[test]
    fn line_with_component_encodes_level_and_tag() {
        // ARRANGE

        // ACT
        let out = capture_line("with-component", Level::Info, "myapp", "hello");

        // ASSERT
        assert_eq!(out, b"<6>[myapp] hello\n");
    }

    #[test]
    fn line_without_component_omits_brackets() {
        // ARRANGE

        // ACT
        let out = capture_line("without-component", Level::Error, "", "oops");

        // ASSERT
        assert_eq!(out, b"<3> oops\n");
    }

    #[test]
    fn line_priority_byte_matches_level() {
        // ARRANGE
        let cases = [
            (Level::Error, b'3'),
            (Level::Warn, b'4'),
            (Level::Info, b'6'),
            (Level::Debug, b'7'),
        ];

        // ACT & ASSERT
        for (level, digit) in cases {
            let out = capture_line("priority", level, "t", "m");
            assert_eq!(out.get(1), Some(&digit), "wrong priority for {level:?}");
        }
    }

    #[test]
    fn line_preserves_message_verbatim() {
        // ARRANGE
        let msg = "Special: !@#$%^&*() and Unicode: \u{65E5}\u{672C}\u{8A9E}";

        // ACT
        let out = capture_line("verbatim", Level::Warn, "c", msg);

        // ASSERT
        let expected = format!("<4>[c] {msg}\n");
        assert_eq!(
            out,
            expected.as_bytes(),
            "formatted output must preserve the original message"
        );
    }

    #[test]
    fn line_component_with_punctuation() {
        // ARRANGE

        // ACT
        let out = capture_line("punctuation", Level::Info, "my-component.v1", "test");

        // ASSERT
        assert_eq!(out, b"<6>[my-component.v1] test\n");
    }

    #[test]
    fn line_with_empty_message() {
        // ARRANGE

        // ACT
        let out = capture_line("empty-message", Level::Info, "svc", "");

        // ASSERT
        assert_eq!(out, b"<6>[svc] \n");
    }

    #[test]
    fn line_always_ends_with_newline() {
        // ARRANGE

        // ACT & ASSERT
        for component in ["", "c"] {
            let out = capture_line("newline", Level::Info, component, "msg");
            assert!(
                out.ends_with(b"\n"),
                "missing newline for component {component:?}"
            );
        }
    }

    #[test]
    fn line_at_exactly_max_size_is_not_truncated() {
        // ARRANGE
        let overhead = "<6>[test] \n".len();
        let message = "x".repeat(MAX_SIZE - overhead);

        // ACT
        let out = capture_line("exact-max", Level::Info, "test", &message);

        // ASSERT
        assert_eq!(out.len(), MAX_SIZE, "the boundary line must fill MAX_SIZE");
        assert!(
            !out.ends_with(TRUNCATED_WARNING),
            "a line at exactly MAX_SIZE must not be truncated"
        );
        assert_eq!(out, format!("<6>[test] {message}\n").as_bytes());
    }

    #[test]
    fn line_within_max_size() {
        // ARRANGE
        let prefix_overhead = "<6>[test] \n".len();
        let safe_size = MAX_SIZE - prefix_overhead - 1;
        let msg = "x".repeat(safe_size);

        // ACT
        let out = capture_line("within-max", Level::Info, "test", &msg);

        // ASSERT
        assert!(out.len() <= MAX_SIZE, "formatted output exceeds MAX_SIZE");
    }

    #[test]
    fn short_line_iovecs_omit_truncation_marker() {
        // ARRANGE
        let pieces = line_pieces(Level::Info, "svc", "hi");

        // ACT
        let (bufs, expected) = capped_iovecs(&pieces);

        // ASSERT
        assert_eq!(expected, "<6>[svc] hi\n".len());
        assert!(
            bufs.get(PIECES).is_some_and(|marker| marker.is_empty()),
            "short lines must not be followed by the truncation marker"
        );
    }

    #[test]
    fn truncated_line_respects_max_size() {
        // ARRANGE
        let message = "x".repeat(MAX_SIZE + 32);

        // ACT
        let out = capture_line("truncated", Level::Info, "test", &message);

        // ASSERT
        assert_eq!(out.len(), MAX_SIZE, "truncated lines must respect MAX_SIZE");
        assert!(
            out.ends_with(TRUNCATED_WARNING),
            "truncated lines must include the truncation marker"
        );
        assert!(
            out.starts_with(b"<6>[test] "),
            "truncated lines must keep the level and component prefix"
        );
    }

    #[test]
    fn fallback_message_is_exact() {
        // ARRANGE
        let pieces = line_pieces(Level::Info, "svc", "hello");
        let mut fallback = Vec::new();

        // ACT
        write_fallback(&mut fallback, &pieces).expect("fallback writes into the buffer");

        // ASSERT
        assert_eq!(
            fallback, b"Failed to write to kmsg (falling back to stderr): <6>[svc] hello\n",
            "fallback messages must be the exact prefixed line"
        );
    }

    #[test]
    fn falls_back_to_stderr_when_sink_write_fails() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let source = prepare_output_file("unwritable-sink");
        let read_only = open(&source, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())
            .expect("read-only sink must be openable");
        let sink = sink_with_fd(read_only);
        let missing = std::env::temp_dir().join(format!("missing-dir-{}/kmsg", std::process::id()));
        let _path_guard = KmsgPathGuard::set(&missing);
        let captured = temp_kmsg_file("stderr-capture");
        drop(fs::remove_file(&captured));
        let stderr_file = open(
            &captured,
            OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .expect("stderr capture file must be creatable");
        let saved = rustix::io::dup(rustix::stdio::stderr()).expect("stderr must be duplicable");
        let pieces = line_pieces(Level::Info, "svc", "boom");

        // ACT
        rustix::stdio::dup2_stderr(&stderr_file).expect("stderr must be redirectable");
        write_or_stderr(&sink, &pieces);
        rustix::stdio::dup2_stderr(&saved).expect("stderr must be restorable");

        // ASSERT
        assert_eq!(
            fs::read(&captured).expect("captured stderr must be readable"),
            b"Failed to write to kmsg (falling back to stderr): <6>[svc] boom\n",
            "a failing sink must trigger the exact stderr fallback line"
        );
        drop(fs::remove_file(&captured));
        drop(fs::remove_file(&source));
    }

    #[test]
    fn failing_cached_sink_retries_through_fresh_open() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let stale = prepare_output_file("stale-sink");
        let stale_fd = open(&stale, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())
            .expect("read-only sink must be openable");
        let sink = sink_with_fd(stale_fd);
        let fresh = prepare_output_file("fresh-sink");
        let _path_guard = KmsgPathGuard::set(&fresh);
        let pieces = line_pieces(Level::Info, "svc", "retried");

        // ACT
        write_or_stderr(&sink, &pieces);

        // ASSERT
        assert_eq!(
            fs::read(&fresh).expect("fresh kmsg output must be readable"),
            b"<6>[svc] retried\n",
            "a failing cached sink must be retried through a freshly opened KMSG_PATH"
        );
        drop(fs::remove_file(&fresh));
        drop(fs::remove_file(&stale));
    }

    #[test]
    fn open_sink_uses_configured_path() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let path = prepare_output_file("open-configured");
        let _path_guard = KmsgPathGuard::set(&path);

        // ACT
        let opened = open_sink();

        // ASSERT
        let fd = opened.expect("the configured kmsg path must be openable");
        writev(&fd, &[IoSlice::new(b"probe")]).expect("probe write must succeed");
        assert_eq!(
            fs::read(&path).expect("probe output must be readable"),
            b"probe",
            "the sink must point at the configured path"
        );
        drop(fd);
        drop(fs::remove_file(&path));
    }

    #[test]
    fn open_sink_returns_none_for_missing_path() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let missing = std::env::temp_dir().join(format!("missing-dir-{}/kmsg", std::process::id()));
        let _path_guard = KmsgPathGuard::set(&missing);

        // ACT
        let opened = open_sink();

        // ASSERT
        assert!(
            opened.is_none(),
            "unopenable paths must fall back to stderr"
        );
    }

    #[test]
    fn open_sink_with_default_path_does_not_panic() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let previous = std::env::var_os(PATH_ENV);
        // SAFETY: tests serialize env mutation with `LOGGER_LOCK`.
        unsafe {
            std::env::remove_var(PATH_ENV);
        }

        // ACT
        let opened = std::panic::catch_unwind(|| open_sink().is_some());

        if let Some(previous) = previous {
            // SAFETY: tests serialize env mutation with `LOGGER_LOCK`.
            unsafe {
                std::env::set_var(PATH_ENV, previous);
            }
        }

        // ASSERT
        assert!(
            opened.is_ok(),
            "logging must not panic when using the default kmsg path"
        );
    }

    #[test]
    fn sink_path_is_resolved_once() {
        // ARRANGE
        let output = shared_output();
        sink()
            .lock()
            .expect("shared kmsg sink must not be poisoned")
            .writes = 0;
        let other = prepare_output_file("other-sink");
        let _other_guard = KmsgPathGuard::set(&other);

        // ACT
        write_log(Level::Info, Some("svc"), "cached");

        // ASSERT
        assert_eq!(read_shared(&output), "<6>[svc] cached\n");
        assert_eq!(
            fs::read(&other).expect("secondary kmsg output must be readable"),
            b"",
            "the sink must not be reopened when the environment changes"
        );
        drop(fs::remove_file(&other));
    }

    #[test]
    fn rotates_sink_after_write_budget() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let first = prepare_output_file("budget-first");
        let first_guard = KmsgPathGuard::set(&first);
        let mut sink = Sink::open();
        let first_sink_open = sink.fd.is_some();
        let pieces = line_pieces(Level::Info, "svc", "line");

        // ACT
        let mut within_budget = true;
        for _ in 0..WRITE_BUDGET {
            within_budget &= sink.write(&pieces);
        }
        drop(first_guard);
        let second = prepare_output_file("budget-second");
        let second_guard = KmsgPathGuard::set(&second);
        let rotated = sink.write(&pieces);
        let writes_after_rotation = sink.writes;

        // ASSERT
        assert!(first_sink_open, "the first kmsg sink must be openable");
        assert!(within_budget, "writes within the budget must succeed");
        assert!(rotated, "the write after the budget must succeed");
        assert_eq!(
            writes_after_rotation, 1,
            "rotation must reset the write budget"
        );
        let expected_first = "<6>[svc] line\n".repeat(WRITE_BUDGET);
        assert_eq!(
            fs::read(&first).expect("first kmsg output must be readable"),
            expected_first.as_bytes(),
            "writes within the budget must stay on the first descriptor"
        );
        assert_eq!(
            fs::read(&second).expect("second kmsg output must be readable"),
            b"<6>[svc] line\n",
            "the write after the budget must use a fresh descriptor"
        );
        drop(second_guard);
        drop(fs::remove_file(&first));
        drop(fs::remove_file(&second));
    }

    #[test]
    fn transient_rotation_open_failure_retries_on_next_write() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let first = prepare_output_file("transient-first");
        let first_guard = KmsgPathGuard::set(&first);
        let mut sink = Sink::open();
        assert!(sink.fd.is_some(), "the first kmsg sink must be openable");
        let pieces = line_pieces(Level::Info, "svc", "line");
        for _ in 0..WRITE_BUDGET {
            assert!(sink.write(&pieces), "writes within the budget must succeed");
        }
        let missing =
            std::env::temp_dir().join(format!("missing-rotation-dir-{}/kmsg", std::process::id()));
        drop(first_guard);
        let missing_guard = KmsgPathGuard::set(&missing);

        // ACT
        let blocked = sink.write(&pieces);
        let writes_after_failure = sink.writes;
        let recovered = prepare_output_file("transient-recovered");
        let recovered_guard = KmsgPathGuard::set(&recovered);
        let retried = sink.write(&pieces);

        // ASSERT
        assert!(!blocked, "a failed rotation open must fail the write");
        assert_eq!(
            writes_after_failure, WRITE_BUDGET,
            "a failed rotation must not reset the write budget"
        );
        assert!(retried, "the next write must retry opening a fresh sink");
        assert_eq!(
            fs::read(&recovered).expect("recovered kmsg output must be readable"),
            b"<6>[svc] line\n",
            "the retried write must land in the newly configured path"
        );
        assert_eq!(
            fs::read(&first).expect("first kmsg output must be readable"),
            "<6>[svc] line\n".repeat(WRITE_BUDGET).as_bytes(),
            "the failed rotation must not write through the stale descriptor"
        );
        drop(recovered_guard);
        drop(missing_guard);
        drop(fs::remove_file(&recovered));
        drop(fs::remove_file(&first));
    }

    #[test]
    fn public_api_writes_formatted_logs_to_configured_path() {
        // ARRANGE
        let output = shared_output();

        // ACT
        write_log(Level::Info, Some("svc"), "hello");
        write_log(Level::Error, Some("svc"), "oops");

        // ASSERT
        assert_eq!(
            read_shared(&output),
            "<6>[svc] hello\n<3>[svc] oops\n",
            "configured kmsg output must preserve the formatted wire format"
        );
    }

    #[test]
    fn write_log_without_component_uses_resolved_tag() {
        // ARRANGE
        let output = shared_output();
        let expected = DEFAULT_COMPONENT.get().map_or_else(
            || "<3> oops\n".to_owned(),
            |component| format!("<3>[{component}] oops\n"),
        );

        // ACT
        write_log(Level::Error, None, "oops");

        // ASSERT
        assert_eq!(
            read_shared(&output),
            expected,
            "write_log without a component must use the resolved default tag"
        );
    }

    #[test]
    fn print_writes_plain_message_with_newline() {
        // ARRANGE
        let output = shared_output();

        // ACT
        print("plain");

        // ASSERT
        assert_eq!(
            read_shared(&output),
            "plain\n",
            "print must append exactly one trailing newline"
        );
    }

    #[test]
    fn macros_write_expected_levels_and_components() {
        // ARRANGE
        let output = shared_output();

        // ACT
        error!(@ "svc", "failed {}", 1_i32);
        warn!(@ "net", "warn {}", 2_i32);
        info!(@ "svc", "ready {}", 3_i32);
        debug!(@ "dbg", "trace {}", 4);

        // ASSERT
        let contents = read_shared(&output);
        assert!(
            contents.contains("<3>[svc] failed 1\n"),
            "error! must emit priority 3 with the explicit component"
        );
        assert!(
            contents.contains("<4>[net] warn 2\n"),
            "warn! must emit priority 4 with an explicit component"
        );
        assert!(
            contents.contains("<6>[svc] ready 3\n"),
            "info! must emit priority 6 with the explicit component"
        );
        assert!(
            !contents.contains("trace 4") || contents.contains("<7>[dbg] trace 4\n"),
            "debug! must either compile away or emit a priority-7 line"
        );
    }

    #[test]
    fn write_debug_level_to_configured_path() {
        // ARRANGE
        let output = shared_output();

        // ACT
        write_log(Level::Debug, Some("dbg"), "trace");

        // ASSERT
        assert_eq!(
            read_shared(&output),
            "<7>[dbg] trace\n",
            "debug-level logs must encode priority 7 with the supplied component"
        );
    }

    #[test]
    fn falls_back_cleanly_without_sink() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let pieces = line_pieces(Level::Info, "svc", "fallback");
        let sink = Mutex::new(Sink {
            fd: None,
            writes: 0,
        });

        // ACT
        let result = std::panic::catch_unwind(|| write_or_stderr(&sink, &pieces));

        // ASSERT
        assert!(
            result.is_ok(),
            "logging must not panic when the kmsg device cannot be opened"
        );
    }

    #[test]
    fn init_fails_on_second_call() {
        // ARRANGE
        let _lock = logger_lock()
            .lock()
            .expect("logger lock must not be poisoned");
        let first_result = init("svc");

        // ACT
        let second_result = init("other");

        // ASSERT
        assert!(
            matches!(first_result, Ok(()))
                || matches!(first_result, Err(InitError::AlreadyInitialized)),
            "the first initialization must either succeed or observe prior initialization"
        );
        assert!(
            matches!(second_result, Err(InitError::AlreadyInitialized)),
            "the second initialization must return AlreadyInitialized"
        );
    }

    #[test]
    fn init_error_display_and_debug() {
        // ARRANGE
        let err = InitError::AlreadyInitialized;

        // ASSERT
        assert!(
            format!("{err:?}").contains("AlreadyInitialized"),
            "debug output must include the variant name"
        );
        assert!(
            !err.to_string().is_empty(),
            "display output must not be empty"
        );
    }

    #[test]
    fn uses_default_component_after_init() {
        // ARRANGE
        let output = shared_output();
        let init_result = init("svc");

        // ACT
        write_log(Level::Warn, None, "degraded");

        // ASSERT
        assert!(
            matches!(init_result, Ok(()))
                || matches!(init_result, Err(InitError::AlreadyInitialized)),
            "the logger must initialize or already be initialized"
        );
        assert_eq!(
            read_shared(&output),
            "<4>[svc] degraded\n",
            "write_log must use the initialized default component when none is provided"
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    fn rejects_oversized_messages_in_debug() {
        // ARRANGE
        let output = shared_output();
        let message = "x".repeat(MAX_SIZE + 1);

        // ACT
        let result = std::panic::catch_unwind(|| {
            write_log(Level::Info, Some("svc"), &message);
        });

        // ASSERT
        assert!(
            result.is_err(),
            "oversized messages must panic in debug builds"
        );
        assert_eq!(
            read_shared(&output),
            "",
            "oversized messages must not reach the kmsg sink"
        );
    }
}
