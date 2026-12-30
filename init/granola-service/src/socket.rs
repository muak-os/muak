//! Named socket activation handles inherited from granola.

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::fd::{FromRawFd as _, RawFd};
use std::os::unix::net::UnixListener as StdUnixListener;

use anyhow::{Context as _, Result, bail};
use tokio::net::UnixListener;

const LISTEN_PID: &str = "LISTEN_PID";
const LISTEN_FDS: &str = "LISTEN_FDS";
const LISTEN_FDNAMES: &str = "LISTEN_FDNAMES";
const FIRST_LISTEN_FD: RawFd = 3;

static LISTENERS_CLAIMED: AtomicBool = AtomicBool::new(false);

/// Validated socket activation listeners inherited from granola.
pub struct Listeners {
    names: Vec<String>,
    taken: Vec<bool>,
}

impl Listeners {
    /// Takes the listener declared under `name`.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` was not activated, was already taken, or
    /// the inherited descriptor cannot be converted into an asynchronous listener.
    pub fn take(&mut self, name: &str) -> Result<UnixListener> {
        let index = self.reserve(name)?;
        let fd = listener_fd(index)?;
        listener_from_fd(fd).with_context(|| format!("failed to acquire listener `{name}`"))
    }

    fn from_names(names: Vec<String>) -> Self {
        let taken = vec![false; names.len()];

        Self { names, taken }
    }

    fn reserve(&mut self, name: &str) -> Result<usize> {
        let Some(index) = self.names.iter().position(|candidate| candidate == name) else {
            bail!("service was not activated for socket `{name}`");
        };
        let Some(taken) = self.taken.get_mut(index) else {
            bail!("socket `{name}` is out of range");
        };
        if *taken {
            bail!("socket `{name}` was already taken");
        }
        *taken = true;

        Ok(index)
    }
}

/// Reads and validates the socket activation environment inherited from granola.
///
/// # Errors
///
/// Returns an error when the process was not launched with a valid matching
/// `LISTEN_PID`, `LISTEN_FDS` and `LISTEN_FDNAMES` contract.
pub fn listeners() -> Result<Listeners> {
    let pid = listen_var(LISTEN_PID, std::env::var_os(LISTEN_PID))?;
    let fds = listen_var(LISTEN_FDS, std::env::var_os(LISTEN_FDS))?;
    let names = listen_var(LISTEN_FDNAMES, std::env::var_os(LISTEN_FDNAMES))?;
    listeners_from(
        pid.as_deref(),
        fds.as_deref(),
        names.as_deref(),
        std::process::id(),
        &LISTENERS_CLAIMED,
    )
}

fn listen_var(name: &str, value: Option<OsString>) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value.into_string() {
        Ok(text) => Ok(Some(text)),
        Err(_invalid) => bail!("{name} is not valid UTF-8"),
    }
}

fn listeners_from(
    pid: Option<&str>,
    fds: Option<&str>,
    names: Option<&str>,
    current_pid: u32,
    claimed: &AtomicBool,
) -> Result<Listeners> {
    let names = parse_listen_env(pid, fds, names, current_pid)?;
    if claimed
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("socket activation listeners were already claimed in this process");
    }

    Ok(Listeners::from_names(names))
}

fn parse_listen_env(
    pid: Option<&str>,
    fds: Option<&str>,
    names: Option<&str>,
    current_pid: u32,
) -> Result<Vec<String>> {
    let Some(pid) = pid else {
        bail!("socket activation is not available: LISTEN_PID is unset");
    };
    let pid: u32 = pid.parse().context("invalid LISTEN_PID")?;
    if pid != current_pid {
        bail!("LISTEN_PID {pid} does not match this process ({current_pid})");
    }
    let Some(fds) = fds else {
        bail!("socket activation is not available: LISTEN_FDS is unset");
    };
    let count: usize = fds.parse().context("invalid LISTEN_FDS")?;
    if count == 0 {
        bail!("LISTEN_FDS must be at least 1");
    }
    let Some(names) = names else {
        bail!("socket activation is not available: LISTEN_FDNAMES is unset");
    };
    let names: Vec<String> = names.split(':').map(str::to_owned).collect();
    if names.len() != count {
        bail!(
            "LISTEN_FDS is {count} but LISTEN_FDNAMES declares {} names",
            names.len()
        );
    }
    let mut unique = HashSet::with_capacity(names.len());
    for name in &names {
        if name.is_empty() {
            bail!("socket activation names must not be empty");
        }
        if !unique.insert(name.as_str()) {
            bail!("duplicate socket activation name `{name}`");
        }
    }

    Ok(names)
}

fn listener_fd(index: usize) -> Result<RawFd> {
    let offset = RawFd::try_from(index).context("listener index is out of range")?;
    FIRST_LISTEN_FD
        .checked_add(offset)
        .context("listener descriptor is out of range")
}

fn listener_from_fd(fd: RawFd) -> Result<UnixListener> {
    // SAFETY: granola passes each declared listener at its activation descriptor,
    // `listeners` claims the process-wide activation environment at most once so
    // no other handle can own the same descriptors, and `reserve` prevents taking
    // the same descriptor twice from one handle.
    let std_listener = unsafe { StdUnixListener::from_raw_fd(fd) };
    std_listener
        .set_nonblocking(true)
        .context("failed to set granola socket non-blocking")?;
    UnixListener::from_std(std_listener).context("failed to create async UnixListener")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_and_multiple_activated_listeners() {
        // ARRANGE
        let cases = [
            ("1", "api", vec!["api".to_owned()]),
            ("2", "api:admin", vec!["api".to_owned(), "admin".to_owned()]),
        ];

        // ACT
        let parsed: Vec<_> = cases
            .iter()
            .map(|case| parse_listen_env(Some("42"), Some(case.0), Some(case.1), 42))
            .collect();

        // ASSERT
        for (case, result) in cases.iter().zip(parsed) {
            assert_eq!(result.expect("valid activation"), case.2);
        }
    }

    #[test]
    fn rejects_pid_mismatch() {
        // ARRANGE
        let pid = Some("41");

        // ACT
        let error = parse_listen_env(pid, Some("1"), Some("api"), 42).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("does not match"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_missing_listen_variables() {
        // ARRANGE
        let cases = [
            (None, Some("1"), Some("api")),
            (Some("42"), None, Some("api")),
            (Some("42"), Some("1"), None),
        ];

        // ACT
        let outcomes: Vec<_> = cases
            .iter()
            .map(|case| parse_listen_env(case.0, case.1, case.2, 42))
            .collect();

        // ASSERT
        for outcome in outcomes {
            assert!(outcome.is_err(), "missing activation variable was accepted");
        }
    }

    #[test]
    fn rejects_invalid_or_zero_listener_counts() {
        // ARRANGE
        let counts = ["abc", "-1", "0"];

        // ACT
        let outcomes: Vec<_> = counts
            .iter()
            .map(|count| parse_listen_env(Some("42"), Some(count), Some("api"), 42))
            .collect();

        // ASSERT
        for (count, outcome) in counts.iter().zip(outcomes) {
            assert!(outcome.is_err(), "LISTEN_FDS={count} was accepted");
        }
    }

    #[test]
    fn rejects_count_and_name_mismatch() {
        // ARRANGE
        let pid = Some("42");
        let fds = Some("2");
        let names = Some("api");

        // ACT
        let error = parse_listen_env(pid, fds, names, 42).unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("declares 1 names"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn rejects_empty_duplicate_or_blank_names() {
        // ARRANGE
        let cases = [("1", ""), ("1", ":"), ("2", "api:"), ("2", "api:api")];

        // ACT
        let outcomes: Vec<_> = cases
            .iter()
            .map(|case| parse_listen_env(Some("42"), Some(case.0), Some(case.1), 42))
            .collect();

        // ASSERT
        for (case, outcome) in cases.iter().zip(outcomes) {
            assert!(
                outcome.is_err(),
                "fds={} names={:?} was accepted",
                case.0,
                case.1
            );
        }
    }

    #[test]
    fn take_rejects_an_unknown_listener_name() {
        // ARRANGE
        let mut listeners = Listeners::from_names(vec!["api".to_owned()]);

        // ACT
        let error = listeners.take("admin").unwrap_err();

        // ASSERT
        assert!(
            error.to_string().contains("not activated"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn reserve_returns_index_and_rejects_missing_or_repeated_take() {
        // ARRANGE
        let mut listeners = Listeners::from_names(vec!["api".to_owned(), "admin".to_owned()]);

        // ACT
        let first = listeners.reserve("admin");
        let second = listeners.reserve("admin");
        let missing = listeners.reserve("other");

        // ASSERT
        assert_eq!(first.expect("index"), 1);
        assert!(second.unwrap_err().to_string().contains("already taken"));
        assert!(missing.unwrap_err().to_string().contains("not activated"));
    }

    #[test]
    fn listener_descriptors_start_at_three() {
        // ARRANGE
        let indices = [0_usize, 1, 2];

        // ACT
        let fds: Vec<_> = indices
            .iter()
            .map(|index| listener_fd(*index).expect("descriptor"))
            .collect();

        // ASSERT
        assert_eq!(fds, [3_i32, 4_i32, 5_i32]);
        assert!(
            listener_fd(usize::MAX)
                .unwrap_err()
                .to_string()
                .contains("out of range"),
            "overflowing descriptor index must be rejected"
        );
    }

    #[test]
    fn listeners_can_be_claimed_only_once() {
        // ARRANGE
        let claimed = AtomicBool::new(false);

        // ACT
        let first = listeners_from(Some("42"), Some("1"), Some("api"), 42, &claimed);
        let second = listeners_from(Some("42"), Some("1"), Some("api"), 42, &claimed);

        // ASSERT
        assert!(first.is_ok(), "first claim failed");
        let error = second.err().expect("second claim must fail");
        assert!(
            error.to_string().contains("already claimed"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn failed_parse_does_not_claim_listeners() {
        // ARRANGE
        let claimed = AtomicBool::new(false);

        // ACT
        let failed = listeners_from(Some("42"), Some("0"), Some("api"), 42, &claimed);
        let retry = listeners_from(Some("42"), Some("1"), Some("api"), 42, &claimed);

        // ASSERT
        assert!(failed.is_err(), "invalid activation must fail");
        assert!(retry.is_ok(), "a failed parse must not claim listeners");
    }

    #[test]
    fn rejects_non_utf8_listen_variables() {
        // ARRANGE
        use std::os::unix::ffi::OsStringExt as _;
        let raw = OsString::from_vec(vec![0xff]);

        // ACT
        let error = listen_var(LISTEN_PID, Some(raw)).unwrap_err();

        // ASSERT
        let message = error.to_string();
        assert!(
            message.contains("LISTEN_PID") && message.contains("UTF-8"),
            "unexpected error: {message}"
        );
    }
}
