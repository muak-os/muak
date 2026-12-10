//! Link controller: effects, step logic, handle and registration.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod effects;
pub mod handle;
pub mod logic;
mod step;

/// Registers the link controller on a runtime.
pub fn register(runtime: &mut reconcile_runtime::engine::ControllerRuntime) {
    runtime.register(Box::new(handle::LinkController::new()));
}
