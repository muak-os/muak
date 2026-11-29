//! Allocation-free FAT32 filesystem image builder.

#![warn(missing_docs)]

pub mod arena;
mod boot;
pub mod builder;
mod cluster;
mod dir;
pub mod error;
mod layout;
mod name;
mod sector;
mod table;
mod tree;
pub mod types;
