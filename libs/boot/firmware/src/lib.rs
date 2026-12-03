//! No std platform firmware identity, ESRT components, and UEFI variable storage.
//!
//! The crate has three faces. The [`variable`] port is always available and
//! allocation-free. `identity`, `esrt`, `inventory`, and `platform` need the
//! `alloc` feature. The `linux` and `error` modules need the `linux` feature,
//! which enables `alloc` and is the default.

#![no_std]
#![warn(missing_docs)]

#[cfg(any(feature = "alloc", test))]
extern crate alloc;
#[cfg(any(feature = "linux", test))]
extern crate std;

#[cfg(all(feature = "linux", not(target_os = "linux")))]
compile_error!("the `linux` firmware feature requires a Linux target");

pub mod variable;

#[cfg(feature = "alloc")]
pub mod esrt;
#[cfg(feature = "alloc")]
pub mod identity;
#[cfg(feature = "alloc")]
pub mod inventory;
#[cfg(feature = "alloc")]
pub mod platform;

#[cfg(feature = "linux")]
pub mod error;

#[cfg(all(feature = "linux", target_os = "linux"))]
pub mod linux;

/// Platform implementation chosen for this build.
#[cfg(all(feature = "linux", target_os = "linux"))]
pub type System = linux::Linux;

/// Returns a handle to the active platform implementation.
#[cfg(all(feature = "linux", target_os = "linux"))]
#[must_use = "the handle is the only way to reach the platform"]
pub fn system() -> System {
    System::new()
}
