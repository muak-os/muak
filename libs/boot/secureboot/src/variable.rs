//! UEFI firmware variable identity, updates, and the store port.

use core::fmt;

/// Namespace for `PK`, `KEK`, `SetupMode`, and `SecureBoot`.
pub const EFI_GLOBAL_VARIABLE: Guid = Guid::from_bytes([
    0x61, 0xdf, 0xe4, 0x8b, 0xca, 0x93, 0xd2, 0x11, 0xaa, 0x0d, 0x00, 0xe0, 0x98, 0x03, 0x2b, 0x8c,
]);

/// Namespace for `db` and `dbx`.
pub const EFI_IMAGE_SECURITY_DATABASE: Guid = Guid::from_bytes([
    0xcb, 0xb2, 0x19, 0xd7, 0x3a, 0x3d, 0x96, 0x45, 0xa3, 0xbc, 0xda, 0xd0, 0x0e, 0x67, 0x65, 0x6f,
]);

/// UEFI GUID identifying a variable namespace or a signature type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    bytes: [u8; 16],
}

impl Guid {
    /// Creates a GUID from its EFI wire bytes.
    #[must_use = "dropping it discards the GUID"]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self { bytes }
    }

    /// Returns the EFI wire bytes of the GUID.
    #[must_use = "callers need the bytes to parse or emit EFI structures"]
    pub const fn to_bytes(self) -> [u8; 16] {
        self.bytes
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = &self.bytes;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
             {:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            bytes[3],
            bytes[2],
            bytes[1],
            bytes[0],
            bytes[5],
            bytes[4],
            bytes[7],
            bytes[6],
            bytes[8],
            bytes[9],
            bytes[10],
            bytes[11],
            bytes[12],
            bytes[13],
            bytes[14],
            bytes[15]
        )
    }
}

/// Identifies a UEFI firmware variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Id {
    name: &'static str,
    vendor_guid: Guid,
}

impl Id {
    /// Creates a firmware variable identifier.
    #[must_use = "dropping it discards the variable identifier"]
    pub const fn new(name: &'static str, vendor_guid: Guid) -> Self {
        Self { name, vendor_guid }
    }

    /// Returns the firmware variable name.
    #[must_use = "callers need the name to address the variable"]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the firmware variable vendor GUID.
    #[must_use = "callers need the GUID to address the variable"]
    pub const fn vendor_guid(&self) -> &Guid {
        &self.vendor_guid
    }
}

/// Firmware variable update.
pub struct Update<'a> {
    id: Id,
    attributes: u32,
    data: &'a [u8],
}

impl<'a> Update<'a> {
    /// Creates a firmware variable update.
    #[must_use = "dropping it discards the variable contents"]
    pub const fn new(id: Id, attributes: u32, data: &'a [u8]) -> Self {
        Self {
            id,
            attributes,
            data,
        }
    }

    /// Returns the target firmware variable identifier.
    #[must_use = "callers need the identifier to address the variable"]
    pub const fn id(&self) -> &Id {
        &self.id
    }

    /// Returns the EFI variable attribute bits.
    #[must_use = "callers must branch on the variable attributes"]
    pub const fn attributes(&self) -> u32 {
        self.attributes
    }

    /// Returns the variable data without the `efivarfs` attribute header.
    #[must_use = "callers need the payload to parse the variable"]
    pub const fn data(&self) -> &'a [u8] {
        self.data
    }
}

/// Storage for UEFI firmware variables.
pub trait Store {
    /// Error returned when firmware variable storage fails.
    type Error: fmt::Display;

    /// Returns whether a firmware variable exists.
    fn exists(&self, id: &Id) -> bool;

    /// Returns whether firmware variable storage is currently available.
    fn is_available(&self) -> bool;

    /// Returns whether the system was booted through EFI firmware.
    fn is_boot(&self) -> bool;

    /// Prepares firmware variable storage and reports whether it is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the store cannot prepare firmware variable storage.
    fn prepare(&self) -> Result<bool, Self::Error>;

    /// Streams a firmware variable payload without platform storage metadata.
    ///
    /// `visit` receives the payload in chunks and returns false to stop early.
    /// `visit` may be called with empty chunks, so presence must be taken from
    /// the `Ok(bool)` return, not from whether `visit` ran. Returns `Ok(true)`
    /// when the variable exists, `Ok(false)` when it is absent.
    ///
    /// # Errors
    ///
    /// Returns an error if the store cannot read the firmware variable.
    fn read(&self, id: &Id, visit: &mut dyn FnMut(&[u8]) -> bool) -> Result<bool, Self::Error>;

    /// Writes a firmware variable update.
    ///
    /// # Errors
    ///
    /// Returns an error if the store cannot write the firmware variable.
    fn write(&self, update: Update<'_>) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::format;

    use super::*;

    #[test]
    fn guid_display_uses_the_efi_text_form() {
        // ARRANGE
        let global = EFI_GLOBAL_VARIABLE;
        let database = EFI_IMAGE_SECURITY_DATABASE;

        // ACT
        let global_text = format!("{global}");
        let database_text = format!("{database}");
        let roundtrip = Guid::from_bytes(global.to_bytes());

        // ASSERT
        assert_eq!(global_text, "8be4df61-93ca-11d2-aa0d-00e098032b8c");
        assert_eq!(database_text, "d719b2cb-3d3a-4596-a3bc-dad00e67656f");
        assert_eq!(roundtrip, global, "wire bytes must round trip");
    }
}
