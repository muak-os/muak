//! Backend-reported link kinds.

/// Kind of a network link as reported by the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    /// Wired Ethernet link.
    Ethernet,
    /// Loopback link.
    Loopback,
    /// Wireless link.
    Wireless,
    /// Bridge link.
    Bridge,
    /// 802.1Q VLAN link.
    Vlan,
    /// Aggregated bond link.
    Bond,
    /// Dummy link with no physical backing.
    Dummy,
    /// Tunnel link.
    Tunnel,
    /// Other virtual link.
    Virtual,
    /// Link whose kind is unknown or does not match a known class.
    Other,
}
