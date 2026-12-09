//! Controller runtime vocabulary and engine: machines, effects, journal, clock and stop.
//!
//! The journal lives in `audit`; step buffering lives in `stages`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod audit;
pub mod clock;
pub mod definitions;
pub mod effects;
pub mod engine;
pub mod handles;
pub mod machine;
pub mod observer;
pub mod outcome;
pub mod stages;
pub mod stop;
