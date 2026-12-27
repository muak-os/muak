//! Shared internal HTTP header names.

/// Internal header carrying the TLS-authenticated client certificate fingerprint.
///
/// `apid` sets this header from the TLS session; backends must not trust
/// client-supplied values.
pub const CLIENT_FINGERPRINT: &str = "x-muak-client-fingerprint";
