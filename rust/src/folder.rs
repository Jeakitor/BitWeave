//! Archive format, version 3: folders and several files in one archive.
//!
//! All files are joined into one stream, which is cut into blocks. A compressed list at the end
//! holds the blocks and the files. The format is described in docs/architecture/bitweave-v3.md.
//!
//! This module never opens files itself. Names that only Windows cannot store are not refused
//! here: that is up to the code that restores files.

use std::io::{self, Read, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

use crate::archive::{
    self, Codec, Header, MAGIC, MAX_BLOCK_SIZE, MAX_ORIGINAL, MIN_BLOCK_SIZE, Reader, Stored,
    read_exact,
};
use crate::engine::{self, BlockInfo, Try};
use crate::{Error, Result, bad, read_error, write_error};

pub const VERSION: u8 = 3;
/// Magic, version u8, flags u8, block size u32.
const START_SIZE: usize = 10;
/// Then stored length of the list u64, original length u32.
const CHECKED_SIZE: usize = START_SIZE + 12;
/// Then a SHA-256 of these bytes and the list.
pub const HEADER_SIZE: usize = CHECKED_SIZE + 32;
/// Flag: everything after the block size is at the end of the archive, so that it can be written
/// from start to end. Encryption needs that.
const TRAILER: u8 = 1;
/// Flag: the archive holds one file, which is restored as a file and not as a folder.
const SINGLE: u8 = 2;
const COUNTS_SIZE: usize = 8; // blocks u32, entries u32
const BLOCK_SIZE: usize = 37; // codec u8, stored length u32, SHA-256 of the original block
const ENTRY_SIZE: usize = 19; // kind u8, size u64, date i64, length of the name u16; the name
const LIST_BLOCK_SIZE: usize = MAX_BLOCK_SIZE;
pub const MAX_LIST: usize = 256 << 20; // it is held in memory
pub const MAX_BLOCKS: usize = 1 << 22;
pub const MAX_ENTRIES: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File = 0,
    Executable = 1,
    EmptyFolder = 2,
}

impl Kind {
    pub fn from_id(id: u8) -> Option<Kind> {
        [Kind::File, Kind::Executable, Kind::EmptyFolder]
            .get(usize::from(id))
            .copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Parts separated by `/`.
    pub name: String,
    pub kind: Kind,
    /// Date of the last change, in nanoseconds since 1970 (UTC).
    pub modified: i64,
    pub size: u64,
}

struct Block {
    codec: Codec,
    body_len: u32,
    sha256: [u8; 32],
}

/// Sort key: `/` comes first, so everything in a folder directly follows its name.
fn order(name: &str) -> impl Iterator<Item = u8> {
    name.bytes().map(|b| if b == b'/' { 0 } else { b }) // no name contains a zero byte
}

/// Why `name` cannot follow `previous` in a list.
fn check_name(name: &str, previous: Option<&str>) -> std::result::Result<(), &'static str> {
    if name.len() > usize::from(u16::MAX) {
        return Err("name too long");
    }
    // an empty part also means a "/" at the start or the end
    if name.contains('\0') || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err("unsafe name");
    }
    if let Some(previous) = previous {
        if order(name).cmp(order(previous)).is_le() {
            return Err("name appears twice or is not in order");
        }
        if name
            .strip_prefix(previous)
            .is_some_and(|rest| rest.starts_with('/'))
        {
            return Err("lies inside a file or an empty folder");
        }
    }
    Ok(())
}

// ---------- writing ----------

/// The contents of all files, one after the other. Notes the size of each.
struct Joined<'a, R, F> {
    entries: &'a mut [Entry],
    open: F,
    next: usize, // entry
    current: Option<R>,
}

impl<R: Read, F: FnMut(&Entry) -> io::Result<R>> Read for Joined<'_, R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0); // must not look like the end of a file
        }
        loop {
            if let Some(file) = &mut self.current {
                let n = file.read(buffer)?;
                if n > 0 {
                    self.entries[self.next - 1].size += n as u64;
                    return Ok(n);
                }
                self.current = None;
            }
            let Some(entry) = self.entries.get_mut(self.next) else {
                return Ok(0);
            };
            if entry.kind != Kind::EmptyFolder {
                self.current = Some((self.open)(entry)?);
            }
            self.next += 1;
        }
    }
}

/// Write an archive with these entries, which may come in any order. `open` gives the content of
/// a file. The sizes in `entries` are ignored: what counts is what could be read. Returns the
/// entries as they are in the archive. `on_block` is told about every finished block.
pub fn compress_stream<R: Read>(
    entries: Vec<Entry>,
    open: impl FnMut(&Entry) -> io::Result<R>,
    mut output: impl Write + Seek,
    block_size: usize,
    codecs: Try,
    on_block: impl FnMut(BlockInfo),
) -> Result<Vec<Entry>> {
    // the header is known only at the end: leave room for it until then
    let start = output.stream_position().map_err(write_error)?;
    output.write_all(&[0; HEADER_SIZE]).map_err(write_error)?;
    let (entries, list, stored) =
        write_content(entries, open, &mut output, block_size, codecs, on_block)?;
    let mut head = head(0, block_size).to_vec();
    head.extend(finish(&head, &list, stored));
    output.seek(SeekFrom::Start(start)).map_err(write_error)?;
    output.write_all(&head).map_err(write_error)?;
    output.seek(SeekFrom::End(0)).map_err(write_error)?;
    output.flush().map_err(write_error)?;
    Ok(entries)
}

/// The same for an output that can only be written from start to end. With `single`, there must be
/// exactly one entry, a file.
pub fn compress_forward<R: Read>(
    entries: Vec<Entry>,
    single: bool,
    open: impl FnMut(&Entry) -> io::Result<R>,
    mut output: impl Write,
    block_size: usize,
    codecs: Try,
    on_block: impl FnMut(BlockInfo),
) -> Result<Vec<Entry>> {
    if single && !is_single(&entries) {
        return Err(Error::Argument("not a single file".into()));
    }
    let head = head(if single { TRAILER | SINGLE } else { TRAILER }, block_size);
    output.write_all(&head).map_err(write_error)?;
    let (entries, list, stored) =
        write_content(entries, open, &mut output, block_size, codecs, on_block)?;
    let trailer = finish(&head, &list, stored);
    output.write_all(&trailer).map_err(write_error)?;
    Ok(entries)
}

fn is_single(entries: &[Entry]) -> bool {
    matches!(entries, [entry] if entry.kind != Kind::EmptyFolder)
}

fn head(flags: u8, block_size: usize) -> [u8; START_SIZE] {
    let mut head = [0; START_SIZE];
    head[..4].copy_from_slice(&MAGIC);
    head[4] = VERSION;
    head[5] = flags;
    head[6..].copy_from_slice(&(block_size as u32).to_le_bytes());
    head
}

/// What follows the head, there or at the end of the archive.
fn finish(head: &[u8], list: &[u8], stored: u64) -> Vec<u8> {
    let mut rest = stored.to_le_bytes().to_vec();
    rest.extend((list.len() as u32).to_le_bytes());
    rest.extend(checksum(&[head, &rest].concat(), list));
    rest
}

/// Write the blocks and the list. Returns the entries, the list and its stored length.
fn write_content<R: Read>(
    mut entries: Vec<Entry>,
    open: impl FnMut(&Entry) -> io::Result<R>,
    mut output: impl Write,
    block_size: usize,
    codecs: Try,
    mut on_block: impl FnMut(BlockInfo),
) -> Result<(Vec<Entry>, Vec<u8>, u64)> {
    engine::check_block_size(block_size)?;
    if entries.len() > MAX_ENTRIES {
        return Err(Error::SizeLimit(format!(
            "more than {MAX_ENTRIES} files and folders"
        )));
    }
    entries.sort_by(|a, b| order(&a.name).cmp(order(&b.name)));
    let mut previous = None;
    for (i, entry) in entries.iter_mut().enumerate() {
        entry.size = 0;
        check_name(&entry.name, previous)
            .map_err(|problem| Error::Argument(format!("entry {i}: {problem}")))?;
        previous = Some(&entry.name);
    }

    let mut blocks = Vec::new();
    let mut total = 0;
    let input = Joined {
        entries: &mut entries,
        open,
        next: 0,
        current: None,
    };
    let work = |block: &[u8], candidates: &[Codec]| {
        let (body, info) = engine::compress_block(block, candidates);
        let block = Block {
            codec: info.codec,
            body_len: body.len() as u32,
            sha256: Sha256::digest(block).into(),
        };
        (body, (block, info))
    };
    engine::compress_rounds(input, block_size, codecs, work, |data, results| {
        total += data.len() as u64;
        if total > MAX_ORIGINAL {
            return Err(too_large());
        }
        if blocks.len() + results.len() > MAX_BLOCKS {
            return Err(Error::SizeLimit(format!(
                "more than {MAX_BLOCKS} blocks: use a larger block size"
            )));
        }
        for (body, (block, info)) in results {
            output.write_all(&body).map_err(write_error)?;
            on_block(info);
            blocks.push(block);
        }
        Ok(())
    })?;

    let list = write_list(&blocks, &entries);
    if list.len() > MAX_LIST {
        return Err(Error::SizeLimit(format!(
            "the list of files exceeds the {MAX_LIST}-byte limit"
        )));
    }
    let mut stored = 0;
    let work = engine::compress_block;
    engine::compress_rounds(
        &list[..],
        LIST_BLOCK_SIZE,
        Try::Default,
        work,
        |_, results| {
            for (body, info) in results {
                archive::write_block(&mut output, info.codec, &body).map_err(write_error)?;
                stored += (archive::BLOCK_HEADER_SIZE + body.len()) as u64;
            }
            Ok(())
        },
    )?;
    Ok((entries, list, stored))
}

fn checksum(head: &[u8], list: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(head)
        .chain_update(list)
        .finalize()
        .into()
}

fn write_list(blocks: &[Block], entries: &[Entry]) -> Vec<u8> {
    let mut list = Vec::new();
    list.extend((blocks.len() as u32).to_le_bytes());
    list.extend((entries.len() as u32).to_le_bytes());
    for block in blocks {
        list.push(block.codec as u8);
        list.extend(block.body_len.to_le_bytes());
        list.extend(block.sha256);
    }
    for entry in entries {
        list.push(entry.kind as u8);
        list.extend(entry.size.to_le_bytes());
        list.extend(entry.modified.to_le_bytes());
        list.extend((entry.name.len() as u16).to_le_bytes());
        list.extend(entry.name.as_bytes());
    }
    list
}

// ---------- reading ----------

/// An archive whose header and list are read and checked.
pub struct Archive<R> {
    input: R,
    block_size: usize,
    blocks: Vec<Block>,
    pub entries: Vec<Entry>,
    /// It holds one file, which should be restored as a file and not as a folder.
    pub single: bool,
    start: u64, // of the blocks
    total: u64,
}

impl<R: Read + Seek> Archive<R> {
    pub fn block_size(&self) -> usize {
        self.block_size
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// `size` is the length of the archive, which starts at the beginning of `input`.
    pub fn open(mut input: R, size: u64) -> Result<Self> {
        if size < HEADER_SIZE as u64 {
            return bad("archive shorter than header");
        }
        let mut head = [0; HEADER_SIZE];
        input.rewind().map_err(read_error)?;
        read_exact(&mut input, &mut head)?;
        let (version, flags) = (head[4], head[5]);
        if head[..4] != MAGIC {
            return bad("not a BitWeave archive (bad magic)");
        }
        if version != VERSION {
            return bad(format!("unsupported version {version}"));
        }
        if flags & !(TRAILER | SINGLE) != 0 {
            return bad(format!("unknown flags {flags}"));
        }
        let (mut start, mut end) = (HEADER_SIZE as u64, size);
        if flags & TRAILER != 0 {
            start = START_SIZE as u64;
            end = size - (HEADER_SIZE - START_SIZE) as u64;
            input.seek(SeekFrom::Start(end)).map_err(read_error)?;
            read_exact(&mut input, &mut head[START_SIZE..])?;
        }
        let u32_at = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()) as usize;
        let block_size = u32_at(6);
        let stored = u64::from_le_bytes(head[10..18].try_into().unwrap());
        let original = u32_at(18);
        if !(MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&block_size) {
            return bad(format!("block size {block_size} out of range"));
        }
        if !(COUNTS_SIZE..=MAX_LIST).contains(&original) {
            return bad(format!("list length {original} out of range"));
        }
        if stored > end - start {
            return bad(format!("list of {stored} bytes exceeds the archive"));
        }
        end -= stored;
        input.seek(SeekFrom::Start(end)).map_err(read_error)?;
        let list = read_list(&mut input, stored, original).map_err(|e| match e {
            Error::Archive(m) => Error::Archive(format!("list: {m}")),
            e => e,
        })?;
        if checksum(&head[..CHECKED_SIZE], &list) != head[CHECKED_SIZE..] {
            return bad("list: checksum does not match");
        }
        let (blocks, entries, total) = parse_list(&list, block_size, end - start)?;
        let single = flags & SINGLE != 0;
        if single && !is_single(&entries) {
            return bad("marked as a single file, but holds something else");
        }
        Ok(Archive {
            input,
            block_size,
            blocks,
            entries,
            single,
            start,
            total,
        })
    }

    /// Restore all files. `write` gets their contents in order, in pieces: the number of the entry
    /// and some of its bytes. It is not called for an empty file. What it got is only right if
    /// this returns Ok.
    pub fn restore(&mut self, mut write: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
        let sizes: Vec<u64> = self.entries.iter().map(|e| e.size).collect();
        let mut entry = 0;
        let mut written = 0; // of this entry
        self.restore_range(0, self.total, |mut data| {
            while !data.is_empty() {
                let missing = sizes[entry] - written;
                if missing == 0 {
                    entry += 1;
                    written = 0;
                    continue;
                }
                let (piece, rest) = data.split_at(missing.min(data.len() as u64) as usize);
                write(entry, piece)?;
                written += piece.len() as u64;
                data = rest;
            }
            Ok(())
        })
    }

    /// Restore the file `entries[entry]`. Only the blocks that hold it are read and checked.
    pub fn restore_one(
        &mut self,
        entry: usize,
        write: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let start = self.entries[..entry].iter().map(|e| e.size).sum();
        self.restore_range(start, start + self.entries[entry].size, write)
    }

    /// Restore the bytes from `start` to `end` of the joined files.
    fn restore_range(
        &mut self,
        start: u64,
        end: u64,
        mut write: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        if start == end {
            return Ok(());
        }
        let block_size = self.block_size as u64;
        let first = (start / block_size) as usize;
        let last = ((end - 1) / block_size) as usize;
        let before: u64 = self.blocks[..first]
            .iter()
            .map(|b| u64::from(b.body_len))
            .sum();
        let body = SeekFrom::Start(self.start + before);
        self.input.seek(body).map_err(read_error)?;
        let mut blocks = self.blocks[first..=last].iter();
        let mut position = first as u64 * block_size;
        let mut left = self.total - position;
        let next = || {
            let Some(block) = blocks.next() else {
                return Ok(None);
            };
            let mut body = vec![0; block.body_len as usize];
            read_exact(&mut self.input, &mut body)?;
            let original_len = left.min(block_size);
            left -= original_len;
            Ok(Some(Stored {
                codec: block.codec,
                body,
                original_len: original_len as usize,
                sha256: Some(block.sha256),
            }))
        };
        engine::restore_rounds(self.block_size, first, next, |data| {
            let length = data.len() as u64;
            let from = start.saturating_sub(position); // more than 0 only in the first block
            let to = length.min(end - position); // less than all only in the last block
            position += length;
            write(&data[from as usize..to as usize])
        })
    }
}

/// The list is stored like the blocks of a version 2 archive.
fn read_list(input: &mut (impl Read + Seek), stored: u64, original: usize) -> Result<Vec<u8>> {
    let header = Header {
        version: archive::VERSION,
        block_size: LIST_BLOCK_SIZE,
        original_size: original as u64,
        block_count: original.div_ceil(LIST_BLOCK_SIZE),
        sha256: [0; 32],
    };
    let mut reader = Reader::of_blocks(input, header, stored);
    let mut list = Vec::new();
    engine::restore_rounds(
        LIST_BLOCK_SIZE,
        0,
        || reader.read_block(),
        |block| {
            list.extend(block);
            Ok(())
        },
    )?;
    Ok(list)
}

/// The checksum was right, so only a wrong or malicious program makes these checks fail.
fn parse_list(
    list: &[u8],
    block_size: usize,
    bodies_size: u64,
) -> Result<(Vec<Block>, Vec<Entry>, u64)> {
    let u32_at = |i: usize| u32::from_le_bytes(list[i..i + 4].try_into().unwrap()) as usize;
    let (count, entry_count) = (u32_at(0), u32_at(4)); // the list has at least 8 bytes
    if count > MAX_BLOCKS || entry_count > MAX_ENTRIES {
        return bad(format!(
            "too many blocks ({count}) or entries ({entry_count})"
        ));
    }
    let Some((records, mut rest)) = list[COUNTS_SIZE..].split_at_checked(count * BLOCK_SIZE) else {
        return bad("list too short for its blocks");
    };

    let mut entries: Vec<Entry> = Vec::new();
    let mut total = 0;
    for i in 0..entry_count {
        let Some((record, after)) = rest.split_first_chunk::<ENTRY_SIZE>() else {
            return bad(format!("entry {i}: truncated"));
        };
        let size = u64::from_le_bytes(record[1..9].try_into().unwrap());
        let modified = i64::from_le_bytes(record[9..17].try_into().unwrap());
        let name_len = u16::from_le_bytes([record[17], record[18]]);
        let Some((name, after)) = after.split_at_checked(usize::from(name_len)) else {
            return bad(format!("entry {i}: truncated"));
        };
        let Some(kind) = Kind::from_id(record[0]) else {
            return bad(format!("entry {i}: unknown kind {}", record[0]));
        };
        if kind == Kind::EmptyFolder && size > 0 {
            return bad(format!("entry {i}: an empty folder has a size"));
        }
        let Ok(name) = std::str::from_utf8(name) else {
            return bad(format!("entry {i}: name is not UTF-8"));
        };
        if let Err(problem) = check_name(name, entries.last().map(|e| e.name.as_str())) {
            return bad(format!("entry {i}: {problem}"));
        }
        if size > MAX_ORIGINAL - total {
            return Err(too_large());
        }
        total += size;
        entries.push(Entry {
            name: name.to_owned(),
            kind,
            modified,
            size,
        });
        rest = after;
    }
    if !rest.is_empty() {
        return bad(format!("list: {} unexpected trailing bytes", rest.len()));
    }

    if count as u64 != total.div_ceil(block_size as u64) {
        return bad(format!(
            "block count {count} inconsistent with size {total}"
        ));
    }
    let mut blocks = Vec::with_capacity(count);
    let mut left = total;
    let mut stored = 0;
    for (i, record) in records.chunks_exact(BLOCK_SIZE).enumerate() {
        let length = left.min(block_size as u64);
        left -= length;
        let body_len = u32::from_le_bytes(record[1..5].try_into().unwrap());
        let Some(codec) = Codec::from_id(record[0], VERSION) else {
            return bad(format!(
                "block {i}: invalid codec id {} for version {VERSION}",
                record[0]
            ));
        };
        if codec == Codec::Raw && u64::from(body_len) != length {
            return bad(format!("block {i}: raw body length {body_len} != {length}"));
        }
        if u64::from(body_len) > 4 * length + archive::MAX_BODY_OVERHEAD {
            return bad(format!(
                "block {i}: body length {body_len} impossible for {length} bytes"
            ));
        }
        stored += u64::from(body_len);
        blocks.push(Block {
            codec,
            body_len,
            sha256: record[5..].try_into().unwrap(),
        });
    }
    if stored != bodies_size {
        return bad("archive size does not match its blocks");
    }
    Ok((blocks, entries, total))
}

fn too_large() -> Error {
    Error::SizeLimit(format!(
        "the files exceed the {MAX_ORIGINAL}-byte limit in total"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry {
            name: name.into(),
            kind,
            modified: 7,
            size: 99, // wrong on purpose: must be ignored
        }
    }

    /// Gives at most 1000 bytes at a time, as a slow disk may do.
    struct Slow<'a>(&'a [u8]);

    impl Read for Slow<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let n = buffer.len().min(1000);
            self.0.read(&mut buffer[..n])
        }
    }

    #[test]
    fn files_across_blocks_and_rounds() {
        // more than one round on any computer with up to 16 threads
        let data: Vec<u8> = (0..40usize << 20).map(|i| (i / 1000) as u8).collect();
        let sizes = [
            ("a", 0),
            ("b", 1),
            ("c/d", data.len()),
            ("c/e", 0),
            ("f", 1 << 20),
        ];
        let mut entries: Vec<_> = sizes.iter().map(|(n, _)| entry(n, Kind::File)).collect();
        entries.push(entry("g", Kind::EmptyFolder));
        let content = |e: &Entry| {
            let (_, size) = sizes.iter().find(|(n, _)| *n == e.name).unwrap();
            &data[..*size]
        };
        let mut file = Cursor::new(Vec::new());
        let raw = Try::Only(Codec::Raw);
        let open = |e: &Entry| Ok(Slow(content(e)));
        let written =
            compress_stream(entries, open, &mut file, MAX_BLOCK_SIZE, raw, |_| ()).unwrap();

        let size = file.get_ref().len() as u64;
        let mut archive = Archive::open(file, size).unwrap();
        assert_eq!(archive.entries, written);
        let mut restored = vec![Vec::<u8>::new(); written.len()];
        let write = |i: usize, piece: &[u8]| {
            restored[i].extend(piece);
            Ok(())
        };
        archive.restore(write).unwrap();
        for (e, data) in written.iter().zip(&restored) {
            assert_eq!(e.size, data.len() as u64);
            if e.kind == Kind::File {
                assert!(data == content(e));
            }
        }
    }

    #[test]
    fn one_file_at_a_time() {
        // sizes at and around the edges of blocks of 1024 bytes
        let sizes = [0, 1, 1023, 1024, 1024, 0, 500, 3000, 548, 1, 2047, 0, 5, 0];
        let data: Vec<u8> = (0..5000u32).map(|i| (i * i / 7) as u8).collect();
        let name = |i: usize| format!("{i:02}");
        let entries = (0..sizes.len())
            .map(|i| entry(&name(i), Kind::File))
            .collect();
        let content = |i: usize| &data[i..i + sizes[i]];
        let open = |e: &Entry| Ok(content(e.name.parse().unwrap()));
        let mut file = Cursor::new(Vec::new());
        compress_stream(entries, open, &mut file, 1024, Try::Default, |_| ()).unwrap();
        let size = file.get_ref().len() as u64;
        let mut archive = Archive::open(&mut file, size).unwrap();
        let mut one = |i: usize| {
            let mut restored: Vec<u8> = Vec::new();
            let result = archive.restore_one(i, |piece| {
                restored.extend(piece);
                Ok(())
            });
            result.map(|()| restored)
        };
        for i in (0..sizes.len()).rev() {
            assert_eq!(one(i).unwrap(), content(i), "{i}");
        }

        // damage in the first block matters only for the files in it
        file.get_mut()[HEADER_SIZE + 3] ^= 1;
        let mut archive = Archive::open(&mut file, size).unwrap();
        for i in 0..sizes.len() {
            let result = archive.restore_one(i, |_| Ok(()));
            assert_eq!(result.is_err(), (1..=2).contains(&i), "{i}");
        }
    }

    #[test]
    fn written_from_start_to_end() {
        let forward = |entries: Vec<Entry>, single| {
            let mut out = Vec::new(); // cannot seek
            let open = |_: &Entry| Ok(&[5u8; 3000][..]);
            compress_forward(entries, single, open, &mut out, 1024, Try::Default, |_| ())
                .map(|entries| (out, entries))
        };
        let (a, b) = (entry("a", Kind::File), entry("b", Kind::EmptyFolder));
        for (entries, single) in [
            (vec![a.clone()], true),
            (vec![a.clone()], false),
            (vec![a.clone(), b.clone()], false),
            (vec![], false),
        ] {
            let (data, written) = forward(entries, single).unwrap();
            let mut archive = Archive::open(Cursor::new(&data), data.len() as u64).unwrap();
            assert_eq!((&archive.entries, archive.single), (&written, single));
            let mut restored: Vec<u8> = Vec::new();
            let write = |_: usize, piece: &[u8]| {
                restored.extend(piece);
                Ok(())
            };
            archive.restore(write).unwrap();
            assert!(restored == vec![5u8; restored.len()]);
            assert_eq!(restored.is_empty(), written.is_empty());
            for i in 0..data.len() {
                let short = Archive::open(Cursor::new(&data[..i]), i as u64);
                assert!(short.is_err(), "{i} bytes");
            }
        }
        for wrong in [vec![], vec![b.clone()], vec![a, b]] {
            assert!(matches!(forward(wrong, true), Err(Error::Argument(_))));
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_stops_everything() {
        let entries = vec![entry("a", Kind::File), entry("b", Kind::File)];
        let open = |e: &Entry| match e.name.as_str() {
            "a" => Ok(&b"some data"[..]),
            _ => Err(io::Error::other("b: no access")),
        };
        let file = Cursor::new(Vec::new());
        let result = compress_stream(entries, open, file, 1024, Try::Default, |_| ());
        assert_eq!(result, Err(Error::Read("b: no access".into())));
    }

    #[test]
    fn a_full_disk_is_reported() {
        let write = |room: usize| {
            let mut disk = vec![0; room];
            let open = |_: &Entry| Ok(&[5u8; 3000][..]);
            let entries = vec![entry("a", Kind::File)];
            let raw = Try::Only(Codec::Raw);
            compress_stream(entries, open, Cursor::new(&mut disk[..]), 1024, raw, |_| ())
        };
        let enough = (0..).find(|room| write(*room).is_ok()).unwrap();
        assert!(enough > HEADER_SIZE + 3000);
        for room in 0..enough {
            assert!(matches!(write(room), Err(Error::Write(_))), "{room}");
        }
    }
}
