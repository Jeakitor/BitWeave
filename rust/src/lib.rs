//! BitWeave: lossless block compression with its own codecs and archive format.
//!
//! This is the fast version of the Python package in `../bitweave`, file by file. Both must
//! write exactly the same bytes; `tests/compare.py` checks that.

mod bits;
mod huffman;
mod lz77;
mod lzw;

pub mod archive;
pub mod engine;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The archive is truncated, malformed or fails verification.
    Archive(String),
    /// The input or the declared original size is over the supported limit.
    SizeLimit(String),
    /// The caller asked for something impossible, such as a wrong block size.
    Argument(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Archive(m) | Error::SizeLimit(m) | Error::Argument(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Shorthand for the most common failure.
fn bad<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Archive(message.into()))
}
