//! Block splitting, codec choice and whole-archive compress and decompress.

use sha2::{Digest, Sha256};

use crate::archive::{self, Codec, Header, MAX_BLOCK_SIZE, MAX_ORIGINAL, MIN_BLOCK_SIZE};
use crate::{Error, Result, bad, huffman, lz77, lzw};

pub const DEFAULT_BLOCK_SIZE: usize = 262_144;

/// Which codecs to try. Every block keeps the smallest result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Try {
    /// Raw and LZ77. Huffman or LZW alone almost never beat LZ77.
    Default,
    All,
    /// Only this one, even when the result is larger.
    Only(Codec),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockInfo {
    pub codec: Codec,
    pub original_len: usize,
    /// Body size for every codec tried.
    pub sizes: Vec<(Codec, usize)>,
}

fn encode(codec: Codec, block: &[u8]) -> Vec<u8> {
    match codec {
        Codec::Raw => block.to_vec(),
        Codec::Huffman => huffman::encode(block),
        Codec::Lzw => lzw::encode(block),
        Codec::Lz77 => lz77::encode(block),
    }
}

pub fn compress(data: &[u8], block_size: usize, codecs: Try) -> Result<(Vec<u8>, Vec<BlockInfo>)> {
    if data.len() as u64 > MAX_ORIGINAL {
        return Err(Error::SizeLimit(format!(
            "input exceeds the {MAX_ORIGINAL}-byte limit"
        )));
    }
    if !(MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&block_size) {
        return Err(Error::Argument(format!(
            "block size must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE}"
        )));
    }
    let candidates = match &codecs {
        Try::Default => &[Codec::Raw, Codec::Lz77][..],
        Try::All => &Codec::ALL,
        Try::Only(codec) => std::slice::from_ref(codec),
    };
    let mut archive = archive::write_header(&Header {
        version: archive::VERSION,
        block_size,
        original_size: data.len() as u64,
        block_count: data.len().div_ceil(block_size),
        sha256: Sha256::digest(data).into(),
    });
    let mut infos = Vec::new();
    for block in data.chunks(block_size) {
        let bodies: Vec<_> = candidates
            .iter()
            .map(|&codec| (codec, encode(codec, block)))
            .collect();
        let sizes = bodies
            .iter()
            .map(|(codec, body)| (*codec, body.len()))
            .collect();
        // min_by_key returns the first of equal sizes; there is always a candidate
        let (codec, body) = bodies
            .into_iter()
            .min_by_key(|(_, body)| body.len())
            .unwrap();
        archive::push_block(&mut archive, codec, &body);
        infos.push(BlockInfo {
            codec,
            original_len: block.len(),
            sizes,
        });
    }
    Ok((archive, infos))
}

pub fn decompress(archive: &[u8]) -> Result<Vec<u8>> {
    let (h, blocks) = archive::unpack(archive)?;
    let mut out = Vec::new(); // grows with the decoded data, not with the size the header claims
    for (i, (codec, body)) in blocks.into_iter().enumerate() {
        let len = h.block_length(i);
        match codec {
            Codec::Raw => out.extend(body), // unpack checked its length
            Codec::Huffman => huffman::decode(body, len, &mut out)?,
            Codec::Lzw => lzw::decode(body, len, &mut out)?,
            Codec::Lz77 => lz77::decode(body, len, &mut out)?,
        }
    }
    if h.sha256[..] != Sha256::digest(&out)[..] {
        return bad("SHA-256 mismatch: reconstructed content differs from stored digest");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_picks_the_smallest() {
        let text = b"the cat sat on the mat. ".repeat(300);
        for data in [&b""[..], b"x", &text[..1024], &text[..1025], &text] {
            for codecs in [Try::Default, Try::All]
                .into_iter()
                .chain(Codec::ALL.map(Try::Only))
            {
                let (archive, infos) = compress(data, 1024, codecs).unwrap();
                assert_eq!(decompress(&archive).unwrap(), data);
                assert_eq!(infos.len(), data.len().div_ceil(1024));
                for info in infos {
                    let size = info.sizes.iter().find(|s| s.0 == info.codec).unwrap().1;
                    assert!(info.sizes.iter().all(|s| s.1 >= size));
                }
            }
        }
    }

    #[test]
    fn refuses_bad_arguments() {
        for size in [0, 1023, MAX_BLOCK_SIZE + 1] {
            assert!(matches!(
                compress(b"x", size, Try::Default),
                Err(Error::Argument(_))
            ));
        }
        let large = vec![0; MAX_ORIGINAL as usize + 1];
        assert!(matches!(
            compress(&large, 1024, Try::Default),
            Err(Error::SizeLimit(_))
        ));
    }

    #[test]
    fn detects_a_changed_checksum() {
        let (mut archive, _) = compress(b"hello", 1024, Try::Default).unwrap();
        archive[21] ^= 1;
        assert!(matches!(decompress(&archive), Err(Error::Archive(m)) if m.starts_with("SHA-256")));
    }
}
