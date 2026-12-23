//! Owned actions queued by the policy and rendered into borrowed effects.

use netmodel::Name;

use crate::Effect;

/// One queued supervisor action.
#[derive(Debug)]
pub(crate) enum Action {
    /// Effect whose payload is fully owned, rendered as-is.
    ///
    /// `ConfigureInterface` and `WriteResolver` borrow from configuration or
    /// resolver state, so they must use the dedicated `Configure` and
    /// `WriteResolver` arms instead.
    Effect(Effect<'static>),
    /// Configure the interface at `index` through `target`.
    Configure {
        /// Index of the interface configuration.
        index: usize,
        /// Interface that owns layer 3.
        target: Name,
    },
    /// Write the resolver configuration.
    WriteResolver,
}
