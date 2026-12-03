//! Secure Boot key lifecycle policy.
//!
//! This module resolves, persists, and removes the signing hierarchy on STATE
//! and reconciles it with the firmware Secure Boot variables.

pub mod material;
pub mod reconcile;
pub mod reset;
