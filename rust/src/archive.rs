//! Archive format, versions 1 and 2: header, block records and their checks.
//!
//! Version 2 has the same layout as version 1 and adds codec 3. Version 2 is written; both are read.

use std::io::{self, Read, Seek, SeekFrom, Write};

use crate::{Error, Result, bad, read_error};

pub const MAGIC: [u8; 4] = *b"BWV\0";
pub const VERSION: u8 = 2;
pub const HEADER_SIZE: usize = 53; // magic, version u8, block size u32, size u64, blocks u32, SHA-256
pub const BLOCK_HEADER_SIZE: usize = 5; // codec u8, body length u32
pub const MIN_BLOCK_SIZE: usize = 1024;
pub const MAX_BLOCK_SIZE: usize = 1 << 20;
/// Refuses the absurd sizes a damaged header can claim. The block count always fits its 32 bits.
pub const MAX_ORIGINAL: u64 = 1 << 40;
/// Codes are at most 32 bits per original byte. The rest of a body is at most
/// Huffman 32 + 256 + 4 bytes, LZ77 34 + 265 + 3 + 20 + 4 bytes.
pub(crate) const MAX_BODY_OVERHEAD: u64 = 326;
const _: () = assert!(MAX_ORIGINAL / MIN_BLOCK_SIZE as u64 <= u32::MAX as u64);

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

    pub(crate) fn from_id(id: u8, version: u8) -> Option<Codec> {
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

    fn body_overhead(&self) -> u64 {
        if self.version == 1 {
            292
        } else {
            MAX_BODY_OVERHEAD
        }
    }

    /// Smallest and largest possible archive with this header.
    pub fn archive_size_bounds(&self) -> std::ops::RangeInclusive<u64> {
        let count = self.block_count as u64;
        let least = HEADER_SIZE as u64 + BLOCK_HEADER_SIZE as u64 * count;
        least..=least + self.body_overhead() * count + 4 * self.original_size
    }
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
        return Err(Error::SizeLimit(format!(
            "original size {original_size} exceeds the {MAX_ORIGINAL}-byte limit"
        )));
    }
    Ok(Header {
        version,
        block_size,
        original_size,
        block_count: block_count as usize,
        sha256: head[21..].try_into().unwrap(),
    })
}

pub(crate) fn write_header(out: &mut impl Write, h: &Header) -> io::Result<()> {
    out.write_all(&MAGIC)?;
    out.write_all(&[VERSION])?;
    out.write_all(&(h.block_size as u32).to_le_bytes())?;
    out.write_all(&h.original_size.to_le_bytes())?;
    out.write_all(&(h.block_count as u32).to_le_bytes())?;
    out.write_all(&h.sha256)
}

pub(crate) fn write_block(out: &mut impl Write, codec: Codec, body: &[u8]) -> io::Result<()> {
    out.write_all(&[codec as u8])?;
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(body)
}

pub(crate) fn read_exact(input: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
    match input.read_exact(buffer) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => bad("archive changed while reading"),
        result => result.map_err(read_error),
    }
}

/// A block as it is in the archive.
pub(crate) struct Stored {
    pub codec: Codec,
    pub body: Vec<u8>,
    pub original_len: usize,
    /// Checksum of the original block, from version 3 on.
    pub sha256: Option<[u8; 32]>,
}

/// Reads an archive block by block and checks its structure. Bodies are not decoded.
pub struct Reader<R> {
    input: R,
    pub header: Header,
    next: usize, // number of the next block
    left: u64,   // bytes from here to the end of the archive
}

impl<R: Read + Seek> Reader<R> {
    /// Checks the whole structure first, so that damage there is found before any work is done.
    /// `size` is the length of the archive.
    pub fn new(input: R, size: u64) -> Result<Self> {
        if size < HEADER_SIZE as u64 {
            return bad("archive shorter than header");
        }
        let mut reader = Reader {
            input,
            header: Header {
                version: VERSION,
                block_size: MIN_BLOCK_SIZE,
                original_size: 0,
                block_count: 0,
                sha256: [0; 32],
            },
            next: 0,
            left: size,
        };
        let mut head = [0; HEADER_SIZE];
        reader.read(&mut head)?;
        reader.header = parse_header(&head)?;
        if !reader.header.archive_size_bounds().contains(&size) {
            return bad(format!("archive size {size} outside valid bounds"));
        }
        while let Some((_, body_len)) = reader.next_block()? {
            reader.skip_body(body_len)?;
        }
        // back to the first block
        let start = SeekFrom::Current(-((size - HEADER_SIZE as u64) as i64));
        reader.input.seek(start).map_err(read_error)?;
        reader.next = 0;
        reader.left = size - HEADER_SIZE as u64;
        Ok(reader)
    }

    /// For block records without a header of their own: the next `size` bytes of `input`.
    pub(crate) fn of_blocks(input: R, header: Header, size: u64) -> Self {
        Reader {
            input,
            header,
            next: 0,
            left: size,
        }
    }

    fn read(&mut self, buffer: &mut [u8]) -> Result<()> {
        self.left -= buffer.len() as u64;
        read_exact(&mut self.input, buffer)
    }

    /// The next block, or None after the last one.
    pub(crate) fn read_block(&mut self) -> Result<Option<Stored>> {
        let Some((codec, body_len)) = self.next_block()? else {
            return Ok(None);
        };
        Ok(Some(Stored {
            codec,
            body: self.read_body(body_len)?,
            original_len: self.header.block_length(self.next - 1),
            sha256: None,
        }))
    }

    /// Codec and body length of the next block, or None after the last one. The body must be
    /// read or skipped before the next call.
    pub fn next_block(&mut self) -> Result<Option<(Codec, usize)>> {
        let (h, i) = (&self.header, self.next);
        if i == h.block_count {
            if self.left > 0 {
                return bad(format!("{} unexpected trailing bytes", self.left));
            }
            return Ok(None);
        }
        let (version, original_len) = (h.version, h.block_length(i));
        let longest = 4 * original_len as u64 + h.body_overhead();
        if self.left < BLOCK_HEADER_SIZE as u64 {
            return bad(format!("block {i}: truncated block header"));
        }
        let mut record = [0; BLOCK_HEADER_SIZE];
        self.read(&mut record)?;
        let [id, a, b, c, d] = record;
        let body_len = u32::from_le_bytes([a, b, c, d]) as usize;
        let Some(codec) = Codec::from_id(id, version) else {
            return bad(format!(
                "block {i}: invalid codec id {id} for version {version}"
            ));
        };
        if body_len as u64 > self.left {
            return bad(format!(
                "block {i}: body length {body_len} exceeds remaining data"
            ));
        }
        if codec == Codec::Raw && body_len != original_len {
            return bad(format!(
                "block {i}: raw body length {body_len} != {original_len}"
            ));
        }
        // limits the memory for one block
        if body_len as u64 > longest {
            return bad(format!(
                "block {i}: body length {body_len} impossible for {original_len} bytes"
            ));
        }
        self.next += 1;
        Ok(Some((codec, body_len)))
    }

    pub fn read_body(&mut self, body_len: usize) -> Result<Vec<u8>> {
        let mut body = vec![0; body_len];
        self.read(&mut body)?;
        Ok(body)
    }

    pub fn skip_body(&mut self, body_len: usize) -> Result<()> {
        self.left -= body_len as u64;
        self.input
            .seek_relative(body_len as i64)
            .map_err(read_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_limit() {
        let header = |original_size: u64| {
            let mut out = Vec::new();
            let h = Header {
                version: VERSION,
                block_size: MAX_BLOCK_SIZE,
                original_size,
                block_count: original_size.div_ceil(MAX_BLOCK_SIZE as u64) as usize,
                sha256: [0; 32],
            };
            write_header(&mut out, &h).unwrap();
            parse_header(&out.try_into().unwrap())
        };
        assert_eq!(header(MAX_ORIGINAL).unwrap().original_size, MAX_ORIGINAL);
        assert!(matches!(header(MAX_ORIGINAL + 1), Err(Error::SizeLimit(_))));
    }
}
