//! Resource keys: namespace, kind, API version and validated name.

use core::fmt;

/// Maximum length in bytes of a [`Name`].
pub const MAX_NAME_LEN: usize = 63;

/// The default namespace used by the first slice.
pub const DEFAULT_NAMESPACE: Namespace = Namespace::new("default");

/// Namespace a resource lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Namespace(&'static str);

impl Namespace {
    /// Wraps a static namespace string.
    #[must_use = "the namespace must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the namespace string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Kind of a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Kind(&'static str);

impl Kind {
    /// Wraps a static kind string.
    #[must_use = "the kind must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the kind string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// API version a resource kind is registered under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ApiVersion(&'static str);

impl ApiVersion {
    /// Wraps a static API version string.
    #[must_use = "the API version must be stored or used"]
    pub const fn new(value: &'static str) -> Self {
        Self(value)
    }

    /// Returns the API version string.
    #[must_use = "callers need the string value"]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Validated resource name holding any non-empty UTF-8 string of up to [`MAX_NAME_LEN`] bytes, without a DNS-label charset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name {
    bytes: [u8; MAX_NAME_LEN],
    len: u8,
}

impl Name {
    /// Validates and copies a resource name.
    ///
    /// # Errors
    ///
    /// Returns [`NameError`] when the name is empty or longer than [`MAX_NAME_LEN`] bytes.
    pub fn new(value: &str) -> Result<Self, NameError> {
        if value.is_empty() {
            return Err(NameError::Empty);
        }

        let len = u8::try_from(value.len()).map_err(|_error| NameError::TooLong)?;
        if value.len() > MAX_NAME_LEN {
            return Err(NameError::TooLong);
        }

        let mut bytes = [0_u8; MAX_NAME_LEN];
        let target = bytes.get_mut(..value.len()).ok_or(NameError::TooLong)?;
        target.copy_from_slice(value.as_bytes());

        Ok(Self { bytes, len })
    }

    /// Returns the name as a string slice.
    #[must_use = "callers need the string value"]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.bytes.get(..usize::from(self.len)).unwrap_or_default())
            .unwrap_or_default()
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when a [`Name`] cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// The name is empty.
    Empty,
    /// The name is longer than [`MAX_NAME_LEN`] bytes.
    TooLong,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Empty => f.write_str("name is empty"),
            Self::TooLong => write!(f, "name is longer than {MAX_NAME_LEN} bytes"),
        }
    }
}

impl core::error::Error for NameError {}

/// Fully qualified identity of a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    /// Namespace the resource lives in.
    pub namespace: Namespace,
    /// Kind of the resource.
    pub kind: Kind,
    /// Name of the resource.
    pub name: Name,
}

impl Key {
    /// Builds a resource key from its parts.
    #[must_use = "the key must be stored or used"]
    pub const fn new(namespace: Namespace, kind: Kind, name: Name) -> Self {
        Self {
            namespace,
            kind,
            name,
        }
    }
}
