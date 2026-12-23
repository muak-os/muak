//! No std, safe, sans-io, allocation-free FAT32 filesystem image builder.

#![no_std]
#![cfg_attr(feature = "alloc", feature(alloc_io))]
#![feature(core_io)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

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
pub mod units;
