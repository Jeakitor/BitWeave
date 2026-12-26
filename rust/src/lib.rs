//! BitWeave: lossless block compression with its own codecs and archive format.
//!
//! This is the fast version of the Python package in `../bitweave`, file by file. Both must
//! write exactly the same bytes; `tests/compare.py` checks that.

mod bits;
mod huffman;
mod lz77;
mod lzw;

pub mod age;
pub mod archive;
pub mod engine;
pub mod files;
pub mod folder;
pub mod tasks;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The archive is truncated, malformed or fails verification.
    Archive(String),
    /// The password is wrong. A damaged archive can look the same.
    Password,
    /// The input or the declared original size is over the supported limit.
    SizeLimit(String),
    /// The caller asked for something impossible, such as a wrong block size.
    Argument(String),
    /// Reading the input failed.
    Read(String),
    /// Writing the output failed.
    Write(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Archive(m)
            | Error::SizeLimit(m)
            | Error::Argument(m)
            | Error::Read(m)
            | Error::Write(m) => f.write_str(m),
            Error::Password => f.write_str("wrong password, or the archive is damaged"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Shorthand for the most common failure.
fn bad<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Archive(message.into()))
}

/// Reading from a `Decryptor` can also fail with an error of our own.
fn read_error(e: std::io::Error) -> Error {
    e.downcast()
        .unwrap_or_else(|e: std::io::Error| Error::Read(e.to_string()))
}

fn write_error(e: std::io::Error) -> Error {
    Error::Write(e.to_string())
}
