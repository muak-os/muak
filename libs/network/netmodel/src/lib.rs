//! No std, safe, sans-io network domain vocabulary with an allocation-free core and configuration types behind the `alloc` feature.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod bond;
pub mod error;
pub mod ids;
pub mod interface;
pub mod kinds;
pub mod lifecycle;
pub mod link;
pub mod name;
pub mod plan;
#[cfg(feature = "alloc")]
pub mod settings;
pub mod status;
pub mod tag;

/// Opaque backend link identifier.
pub type LinkId = ids::LinkId;

/// Backend-reported link kind.
pub type LinkKind = kinds::LinkKind;

/// A validated interface label.
pub type Name = name::Name;

/// A validated 802.1Q VLAN identifier.
pub type VlanId = tag::VlanId;

/// Administrative state of a network link.
pub type AdminState = status::AdminState;

/// Carrier state of a network link as reported by the kernel.
pub type CarrierState = status::CarrierState;

/// Administrative and carrier state of a network link.
pub type LinkState = status::LinkState;

/// Address family an address method runs for.
pub type Family = interface::Family;

/// Lifecycle phase of an address method.
pub type MethodState = interface::MethodState;

/// A domain snapshot of a network link.
pub type Link = link::Link;

/// An IP address with its prefix length.
pub type Address = link::Address;

/// A route destination with an optional gateway.
pub type Route = link::Route;

/// Parameters of a link the runtime must ensure exists.
pub type LinkSpec = plan::LinkSpec;

/// A link lifecycle event.
pub type LinkEvent = lifecycle::LinkEvent;

/// VLAN-specific configuration.
pub type VlanConfig = tag::VlanConfig;

/// Network configuration covering DNS, IPv6 toggle, and interfaces.
#[cfg(feature = "alloc")]
pub type Config = settings::Config;

/// Declarative configuration for a single network interface.
#[cfg(feature = "alloc")]
pub type InterfaceConfig = settings::InterfaceConfig;

/// Kind of network interface.
#[cfg(feature = "alloc")]
pub type InterfaceKind = settings::InterfaceKind;

/// Bridge-specific configuration.
#[cfg(feature = "alloc")]
pub type BridgeConfig = settings::BridgeConfig;

/// IPv4 address provisioning configuration.
#[cfg(feature = "alloc")]
pub type Ipv4Config = settings::Ipv4Config;

/// IPv6 address provisioning configuration.
#[cfg(feature = "alloc")]
pub type Ipv6Config = settings::Ipv6Config;

/// Configured address families exposed for enabled feature flags.
#[cfg(feature = "alloc")]
pub type Families<'a> = settings::Families<'a>;
