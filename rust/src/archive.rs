//! Archive format, versions 1 and 2: header, block records and their checks.
//!
//! Version 2 has the same layout as version 1 and adds codec 3. Version 2 is written; both are read.

use crate::{Error, Result, bad};

pub const MAGIC: [u8; 4] = *b"BWV\0";
pub const VERSION: u8 = 2;
pub const HEADER_SIZE: usize = 53; // magic, version u8, block size u32, size u64, blocks u32, SHA-256
pub const BLOCK_HEADER_SIZE: usize = 5; // codec u8, body length u32
pub const MIN_BLOCK_SIZE: usize = 1024;
pub const MAX_BLOCK_SIZE: usize = 1 << 20;
pub const MAX_ORIGINAL: u64 = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Raw = 0,
    Huffman = 1,
    Lzw = 2,
    Lz77 = 3,
}

impl Codec {
    /// In id order. On equal size the earlier codec wins.
    pub const ALL: [Codec; 4] = [Codec::Raw, Codec::Huffman, Codec::Lzw, Codec::Lz77];

    pub fn name(self) -> &'static str {
        ["raw", "huffman", "lzw", "lz77"][self as usize]
    }

    fn from_id(id: u8, version: u8) -> Option<Codec> {
        let known = if version == 1 {
            &Self::ALL[..3]
        } else {
            &Self::ALL[..]
        };
        known.get(usize::from(id)).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub block_size: usize,
    pub original_size: u64,
    pub block_count: usize,
    pub sha256: [u8; 32],
}

impl Header {
    /// Original length of block i. It is not stored: only the last block can be shorter.
    pub fn block_length(&self, i: usize) -> usize {
        let start = i as u64 * self.block_size as u64;
        (self.original_size - start).min(self.block_size as u64) as usize
    }

    /// Smallest and largest possible archive with this header.
    pub fn archive_size_bounds(&self) -> std::ops::RangeInclusive<u64> {
        // Codes are at most 32 bits per original byte. The rest of a body is at most
        // Huffman 32 + 256 + 4 bytes, LZ77 34 + 265 + 3 + 20 + 4 bytes.
        let overhead = if self.version == 1 { 292 } else { 326 };
        let least = (HEADER_SIZE + BLOCK_HEADER_SIZE * self.block_count) as u64;
        least..=least + overhead * self.block_count as u64 + 4 * self.original_size
    }
}

pub fn too_large(size: u64) -> Error {
    Error::SizeLimit(format!(
        "original size {size} exceeds the {MAX_ORIGINAL}-byte limit"
    ))
}

pub fn parse_header(head: &[u8; HEADER_SIZE]) -> Result<Header> {
    let u32_at = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
    let version = head[4];
    let block_size = u32_at(5) as usize;
    let original_size = u64::from_le_bytes(head[9..17].try_into().unwrap());
    let block_count = u32_at(17);
    if head[..4] != MAGIC {
        return bad("not a BitWeave archive (bad magic)");
    }
    if !(1..=VERSION).contains(&version) {
        return bad(format!("unsupported version {version}"));
    }
    if !(MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&block_size) {
        return bad(format!("block size {block_size} out of range"));
    }
    // count before limit: a damaged size almost always breaks this and is reported as malformed
    if u64::from(block_count) != original_size.div_ceil(block_size as u64) {
        return bad(format!(
            "block count {block_count} inconsistent with size {original_size}"
        ));
    }
    if original_size > MAX_ORIGINAL {
        return Err(too_large(original_size));
    }
    Ok(Header {
        version,
        block_size,
        original_size,
        block_count: block_count as usize,
        sha256: head[21..].try_into().unwrap(),
    })
}

/// Start an archive. The block records follow, each added with `push_block`.
pub(crate) fn write_header(h: &Header) -> Vec<u8> {
    let mut out = Vec::from(MAGIC);
    out.push(VERSION);
    out.extend((h.block_size as u32).to_le_bytes());
    out.extend(h.original_size.to_le_bytes());
    out.extend((h.block_count as u32).to_le_bytes());
    out.extend(h.sha256);
    out
}

pub(crate) fn push_block(archive: &mut Vec<u8>, codec: Codec, body: &[u8]) {
    archive.push(codec as u8);
    archive.extend((body.len() as u32).to_le_bytes());
    archive.extend(body);
}

/// Check the structure and return the header and the blocks. Bodies are not decoded.
pub fn unpack(data: &[u8]) -> Result<(Header, Vec<(Codec, &[u8])>)> {
    let Some((head, mut rest)) = data.split_first_chunk() else {
        return bad("archive shorter than header");
    };
    let h = parse_header(head)?;
    if !h.archive_size_bounds().contains(&(data.len() as u64)) {
        return bad(format!("archive size {} outside valid bounds", data.len()));
    }
    let mut blocks = Vec::with_capacity(h.block_count); // the size check above limits this
    for i in 0..h.block_count {
        let Some((&[id, a, b, c, d], after)) = rest.split_first_chunk() else {
            return bad(format!("block {i}: truncated block header"));
        };
        let body_len = u32::from_le_bytes([a, b, c, d]) as usize;
        let Some(codec) = Codec::from_id(id, h.version) else {
            return bad(format!(
                "block {i}: invalid codec id {id} for version {}",
                h.version
            ));
        };
        let Some((body, after)) = after.split_at_checked(body_len) else {
            return bad(format!(
                "block {i}: body length {body_len} exceeds remaining data"
            ));
        };
        if codec == Codec::Raw && body_len != h.block_length(i) {
            return bad(format!(
                "block {i}: raw body length {body_len} != {}",
                h.block_length(i)
            ));
        }
        blocks.push((codec, body));
        rest = after;
    }
    if !rest.is_empty() {
        return bad(format!("{} unexpected trailing bytes", rest.len()));
    }
    Ok((h, blocks))
}
