//! Controller runtime vocabulary: machines, step buffers, effects, journal, clock, and stop.
//!
//! The journal lives in `audit`; step buffering lives in `stages`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

use reconcile_queue as _;
use reconcile_store as _;

pub mod audit;
pub mod clock;
pub mod definitions;
pub mod effects;
pub mod machine;
pub mod observer;
pub mod outcome;
pub mod stages;
pub mod stop;
