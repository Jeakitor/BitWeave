//! Block splitting, codec choice and whole-archive compress and decompress.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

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
    let blocks: Vec<_> = data.chunks(block_size).collect();
    let mut infos = Vec::with_capacity(blocks.len());
    let threads = threads();
    for round in blocks.chunks(blocks_per_round(threads, block_size)) {
        let results = parallel(round.len(), threads, |i| {
            compress_block(round[i], candidates)
        });
        for (body, info) in results {
            archive::push_block(&mut archive, info.codec, &body);
            infos.push(info);
        }
    }
    Ok((archive, infos))
}

fn compress_block(block: &[u8], candidates: &[Codec]) -> (Vec<u8>, BlockInfo) {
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
    let info = BlockInfo {
        codec,
        original_len: block.len(),
        sizes,
    };
    (body, info)
}

pub fn decompress(archive: &[u8]) -> Result<Vec<u8>> {
    let (h, blocks) = archive::unpack(archive)?;
    let mut out = Vec::new(); // grows with the decoded data, not with the size the header claims
    let threads = threads();
    let per_round = blocks_per_round(threads, h.block_size);
    for (r, round) in blocks.chunks(per_round).enumerate() {
        let results = parallel(round.len(), threads, |i| {
            decompress_block(round[i], h.block_length(r * per_round + i))
        });
        for block in results {
            out.extend(block?); // in order, so the first damaged block is the one reported
        }
    }
    if h.sha256[..] != Sha256::digest(&out)[..] {
        return bad("SHA-256 mismatch: reconstructed content differs from stored digest");
    }
    Ok(out)
}

fn decompress_block((codec, body): (Codec, &[u8]), len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    match codec {
        Codec::Raw => out.extend(body), // unpack checked its length
        Codec::Huffman => huffman::decode(body, len, &mut out)?,
        Codec::Lzw => lzw::decode(body, len, &mut out)?,
        Codec::Lz77 => lz77::decode(body, len, &mut out)?,
    }
    Ok(out)
}

// ---------- several processor cores ----------

fn threads() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// Blocks are handled in rounds of 2 MiB per thread. That limits the memory for finished blocks
/// that wait for their turn, and gives every thread enough work to be worth starting.
fn blocks_per_round(threads: usize, block_size: usize) -> usize {
    (threads << 21) / block_size
}

/// Run `work` for 0..count on up to `threads` threads. The results are in order, so the number
/// of threads never changes the outcome.
fn parallel<T: Send>(count: usize, threads: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if threads.min(count) <= 1 {
        return (0..count).map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= count {
                return done;
            }
            done.push((i, work(i)));
        }
    };
    let mut results: Vec<(usize, T)> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(count))
            .map(|_| scope.spawn(worker))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, result)| result).collect()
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
    fn threads_keep_the_order() {
        for (count, threads) in [(0, 4), (1, 4), (1000, 1), (1000, 7), (3, 64)] {
            let want: Vec<_> = (0..count).map(|i| i * i).collect();
            assert_eq!(parallel(count, threads, |i| i * i), want);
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
