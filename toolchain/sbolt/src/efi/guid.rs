//! EFI GUIDs for Secure Boot.

use uefi::{Guid, guid};

/// PKCS#7 signature type for `WIN_CERTIFICATE`.
pub const EFI_CERT_TYPE_PKCS7_GUID: Guid = guid!("4aafd29d-68df-49ee-8aa9-347d375665a7");
