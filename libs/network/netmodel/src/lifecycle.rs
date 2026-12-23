//! Link lifecycle events.

use mac::Mac;

use crate::{LinkId, Name};

/// A link lifecycle event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEvent {
    /// Carrier detected on the link.
    Up {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
    /// Carrier lost on the link.
    Down {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
    /// The link was added.
    Added {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
        /// Hardware address.
        mac: Mac,
    },
    /// The link was removed.
    Deleted {
        /// Interface label.
        name: Name,
        /// Opaque backend link identifier.
        id: LinkId,
    },
}
