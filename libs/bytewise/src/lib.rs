//! No std, safe, sans-io, allocation-free checked byte-slice read and write primitives.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod error;
pub mod read;
pub mod write;

mod input;
mod output;

/// Cursor reading typed values from a byte slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

/// Cursor writing typed values into a mutable byte slice.
#[derive(Debug)]
pub struct Writer<'a> {
    data: &'a mut [u8],
    offset: usize,
}
