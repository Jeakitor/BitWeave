//! Block splitting, codec choice and whole-archive compress and decompress.

use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use sha2::{Digest, Sha256};

use crate::archive::{
    self, Codec, HEADER_SIZE, Header, MAX_BLOCK_SIZE, MAX_ORIGINAL, MIN_BLOCK_SIZE, Reader, Stored,
};
use crate::{Error, Result, bad, huffman, lz77, lzw, read_error, write_error};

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

pub(crate) fn check_block_size(block_size: usize) -> Result<()> {
    if (MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&block_size) {
        return Ok(());
    }
    Err(Error::Argument(format!(
        "block size must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE}"
    )))
}

/// Compress everything `input` gives, in rounds, so the memory needed does not depend on its
/// size. `on_block` is told about every finished block. Returns the header.
pub fn compress_stream(
    input: impl Read,
    mut output: impl Write + Seek,
    block_size: usize,
    codecs: Try,
    mut on_block: impl FnMut(BlockInfo),
) -> Result<Header> {
    check_block_size(block_size)?;
    // The size and the checksum are known only at the end: leave room for the header until then.
    let start = output.stream_position().map_err(write_error)?;
    output.write_all(&[0; HEADER_SIZE]).map_err(write_error)?;

    let mut hash = Sha256::new();
    let mut original_size = 0;
    compress_rounds(
        input,
        block_size,
        codecs,
        compress_block,
        |data, results| {
            original_size += data.len() as u64;
            if original_size > MAX_ORIGINAL {
                return Err(Error::SizeLimit(format!(
                    "input exceeds the {MAX_ORIGINAL}-byte limit"
                )));
            }
            hash.update(data);
            for (body, info) in results {
                archive::write_block(&mut output, info.codec, &body).map_err(write_error)?;
                on_block(info);
            }
            Ok(())
        },
    )?;

    let header = Header {
        version: archive::VERSION,
        block_size,
        original_size,
        block_count: original_size.div_ceil(block_size as u64) as usize,
        sha256: hash.finalize().into(),
    };
    output.seek(SeekFrom::Start(start)).map_err(write_error)?;
    archive::write_header(&mut output, &header).map_err(write_error)?;
    output.seek(SeekFrom::End(0)).map_err(write_error)?;
    output.flush().map_err(write_error)?;
    Ok(header)
}

/// Read `input` in rounds and run `work` on the blocks of each round, on all cores. `finish` gets
/// the data of the round and the results, in order.
pub(crate) fn compress_rounds<T: Send>(
    mut input: impl Read,
    block_size: usize,
    codecs: Try,
    work: impl Fn(&[u8], &[Codec]) -> T + Sync,
    mut finish: impl FnMut(&[u8], Vec<T>) -> Result<()>,
) -> Result<()> {
    let candidates = match &codecs {
        Try::Default => &[Codec::Raw, Codec::Lz77][..],
        Try::All => &Codec::ALL,
        Try::Only(codec) => std::slice::from_ref(codec),
    };
    let threads = threads();
    let round_len = blocks_per_round(threads, block_size) * block_size;
    let mut data = Vec::new();
    loop {
        data.clear();
        (&mut input)
            .take(round_len as u64)
            .read_to_end(&mut data)
            .map_err(read_error)?;
        let blocks: Vec<_> = data.chunks(block_size).collect();
        let results = parallel(blocks.len(), threads, |i| work(blocks[i], candidates));
        finish(&data, results)?;
        if data.len() < round_len {
            return Ok(()); // the end of the input
        }
    }
}

/// `compress_stream` for data in memory.
pub fn compress(data: &[u8], block_size: usize, codecs: Try) -> Result<(Vec<u8>, Vec<BlockInfo>)> {
    let mut archive = Cursor::new(Vec::new());
    let mut infos = Vec::new();
    compress_stream(data, &mut archive, block_size, codecs, |info| {
        infos.push(info)
    })?;
    Ok((archive.into_inner(), infos))
}

pub(crate) fn compress_block(block: &[u8], candidates: &[Codec]) -> (Vec<u8>, BlockInfo) {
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

/// Restore an archive of `size` bytes, in rounds. The output is only right if this returns Ok:
/// the checksum can be compared only at the end.
pub fn decompress_stream(
    input: impl Read + Seek,
    size: u64,
    mut output: impl Write,
) -> Result<Header> {
    let mut reader = Reader::new(input, size)?;
    let mut hash = Sha256::new();
    let block_size = reader.header.block_size;
    restore_rounds(
        block_size,
        0,
        || reader.read_block(),
        |block| {
            hash.update(block);
            output.write_all(block).map_err(write_error)
        },
    )?;
    if reader.header.sha256[..] != hash.finalize()[..] {
        return bad("SHA-256 mismatch: reconstructed content differs from stored digest");
    }
    output.flush().map_err(write_error)?;
    Ok(reader.header)
}

/// Restore the blocks that `next` gives, on all cores, and pass them to `write` in order. `first` is
/// the number of the first one, for error messages.
pub(crate) fn restore_rounds(
    block_size: usize,
    first: usize,
    mut next: impl FnMut() -> Result<Option<Stored>>,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let threads = threads();
    let per_round = blocks_per_round(threads, block_size);
    let mut done = first; // blocks
    loop {
        let mut round = Vec::new();
        while round.len() < per_round
            && let Some(block) = next()?
        {
            round.push(block);
        }
        if round.is_empty() {
            return Ok(());
        }
        let results = parallel(round.len(), threads, |i| restore_block(&round[i], done + i));
        for block in results {
            write(&block?)?; // in order, so the first damaged block is the one reported
        }
        done += round.len();
    }
}

/// `decompress_stream` for an archive in memory.
pub fn decompress(archive: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    decompress_stream(Cursor::new(archive), archive.len() as u64, &mut out)?;
    Ok(out)
}

fn restore_block(block: &Stored, i: usize) -> Result<Vec<u8>> {
    let (body, len) = (&block.body, block.original_len);
    let mut out = Vec::new();
    match block.codec {
        Codec::Raw => out.extend(body), // the length was checked before
        Codec::Huffman => huffman::decode(body, len, &mut out)?,
        Codec::Lzw => lzw::decode(body, len, &mut out)?,
        Codec::Lz77 => lz77::decode(body, len, &mut out)?,
    }
    if block
        .sha256
        .is_some_and(|sum| sum[..] != Sha256::digest(&out)[..])
    {
        return bad(format!("block {i}: checksum does not match"));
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

    /// A disk with room for `free` bytes.
    struct SmallDisk {
        file: Cursor<Vec<u8>>,
        free: usize,
    }

    impl Write for SmallDisk {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let room = self.free.saturating_sub(self.file.position() as usize);
            if room == 0 && !data.is_empty() {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.file.write(&data[..room.min(data.len())])
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Seek for SmallDisk {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.file.seek(to)
        }
    }

    #[test]
    fn a_full_disk_is_reported() {
        let data = b"the cat sat on the mat. ".repeat(300);
        let (archive, _) = compress(&data, 1024, Try::Default).unwrap();
        let disk = |free| {
            let file = Cursor::new(Vec::new());
            std::io::BufWriter::with_capacity(100, SmallDisk { file, free })
        };
        let limits = [archive.len(), data.len()].map(|n| [n - 1, n]);
        for free in (0..data.len()).step_by(97).chain(limits.concat()) {
            let result = compress_stream(&data[..], disk(free), 1024, Try::Default, |_| ());
            match result {
                Ok(_) => assert!(free >= archive.len()),
                Err(e) => assert!(free < archive.len() && matches!(e, Error::Write(_))),
            }
            let result = decompress_stream(Cursor::new(&archive), archive.len() as u64, disk(free));
            match result {
                Ok(_) => assert_eq!(free, data.len()),
                Err(e) => assert!(free < data.len() && matches!(e, Error::Write(_))),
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
    }

    #[test]
    fn sizes_around_the_end_of_a_round() {
        let block_size = MAX_BLOCK_SIZE;
        let round = blocks_per_round(threads(), block_size) * block_size;
        let data: Vec<u8> = (0..2 * round).map(|i| (i / 1000) as u8).collect();
        for len in [round - 1, round, round + 1, 2 * round] {
            let (archive, infos) =
                compress(&data[..len], block_size, Try::Only(Codec::Raw)).unwrap();
            assert_eq!(infos.len(), len.div_ceil(block_size));
            assert!(decompress(&archive).unwrap() == data[..len]);
        }
    }

    #[test]
    fn detects_a_changed_checksum() {
        let (mut archive, _) = compress(b"hello", 1024, Try::Default).unwrap();
        archive[21] ^= 1;
        assert!(matches!(decompress(&archive), Err(Error::Archive(m)) if m.starts_with("SHA-256")));
    }
}
