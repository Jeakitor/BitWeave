//! Lets `tests/compare.py` call the library many times without starting a new program each time.
//!
//! Request: operation u8, block size u32, data length u32, data (all little-endian).
//! Operations 0..=3 compress with only that codec, 4 with the default ones, 5 with all;
//! 6 decompresses. Answer: status u8, length u32, then the result or the error message.
//!
//! With 10 added, the operation is for a format version 3 archive. The files are then sent as
//! kind u8, size u64, date i64, length of the name u16, name and content of each. With 20 added,
//! the archive is written from start to end, and marked as a single file if it holds just one.
//!
//! Operation 30 encrypts, 31 decrypts: length of the password u16, password, content.

use std::io::{self, Cursor, Read, Write};

use bitweave::age::{Decryptor, Encryptor};
use bitweave::archive::Codec;
use bitweave::folder::{Archive, Entry, Kind};
use bitweave::{Error, engine, folder};

fn compress_files(
    mut data: &[u8],
    block_size: usize,
    codecs: engine::Try,
    forward: bool,
) -> Result<Vec<u8>, Error> {
    let mut take = |n: usize| {
        let (field, rest) = data.split_at(n);
        data = rest;
        field
    };
    let mut entries = Vec::new();
    let mut contents = std::collections::HashMap::new();
    loop {
        let kind = take(1);
        if kind[0] == b'.' {
            break;
        }
        let size = u64::from_le_bytes(take(8).try_into().unwrap());
        let modified = i64::from_le_bytes(take(8).try_into().unwrap());
        let name_len = u16::from_le_bytes(take(2).try_into().unwrap());
        let name = String::from_utf8(take(name_len.into()).to_vec()).unwrap();
        contents.insert(name.clone(), take(size as usize));
        entries.push(Entry {
            name,
            kind: Kind::from_id(kind[0]).unwrap(),
            modified,
            size: 0,
        });
    }
    let mut archive = Cursor::new(Vec::new());
    let open = |entry: &Entry| io::Result::Ok(contents[&entry.name]);
    if forward {
        let single = matches!(&entries[..], [entry] if entry.kind != Kind::EmptyFolder);
        folder::compress_forward(
            entries,
            single,
            open,
            &mut archive,
            block_size,
            codecs,
            |_| (),
        )?;
    } else {
        folder::compress_stream(entries, open, &mut archive, block_size, codecs, |_| ())?;
    }
    Ok(archive.into_inner())
}

fn crypt(data: &[u8], encrypt: bool) -> Result<Vec<u8>, Error> {
    let (length, data) = data.split_at(2);
    let (password, data) = data.split_at(u16::from_le_bytes([length[0], length[1]]).into());
    let password = std::str::from_utf8(password).map_err(|_| Error::Password)?;
    let mut out = Vec::new();
    if encrypt {
        let mut encryptor = Encryptor::new(&mut out, password, 10)?; // much faster than the default
        encryptor.write_all(data).unwrap();
        encryptor.finish().unwrap();
    } else {
        Decryptor::new(Cursor::new(data), data.len() as u64, password)?
            .read_to_end(&mut out)
            .map_err(|e| Error::Archive(e.to_string()))?;
    }
    Ok(out)
}

fn decompress_files(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut archive = Archive::open(Cursor::new(data), data.len() as u64)?;
    let mut contents = vec![Vec::<u8>::new(); archive.entries.len()];
    archive.restore(|i, piece| {
        contents[i].extend(piece);
        Ok(())
    })?;
    let mut out = Vec::new();
    for (entry, content) in archive.entries.iter().zip(contents) {
        assert_eq!(entry.size, content.len() as u64);
        out.push(entry.kind as u8);
        out.extend(entry.size.to_le_bytes());
        out.extend(entry.modified.to_le_bytes());
        out.extend((entry.name.len() as u16).to_le_bytes());
        out.extend(entry.name.as_bytes());
        out.extend(content);
    }
    out.push(b'.');
    Ok(out)
}

fn main() -> io::Result<()> {
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut head = [0; 9];
    while input.read_exact(&mut head).is_ok() {
        let number = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()) as usize;
        let mut data = vec![0; number(5)];
        input.read_exact(&mut data)?;
        let (family, operation) = (head[0] / 10, head[0] % 10);
        let codecs = match operation {
            4 | 6 => engine::Try::Default,
            5 => engine::Try::All,
            id => engine::Try::Only(Codec::ALL[usize::from(id)]),
        };
        let result = match (family, operation) {
            (0, 6) => engine::decompress(&data),
            (0, _) => engine::compress(&data, number(1), codecs).map(|(archive, _)| archive),
            (3, _) => crypt(&data, operation == 0),
            (_, 6) => decompress_files(&data),
            _ => compress_files(&data, number(1), codecs, family == 2),
        };
        let (status, bytes) = match result {
            Ok(bytes) => (b'=', bytes),
            Err(e) => {
                let kind = match e {
                    Error::Archive(_) => b'A',
                    Error::Password => b'P',
                    Error::SizeLimit(_) => b'S',
                    Error::Argument(_) => b'V',
                    Error::Read(_) | Error::Write(_) => b'F',
                };
                (kind, e.to_string().into_bytes())
            }
        };
        output.write_all(&[status])?;
        output.write_all(&(bytes.len() as u32).to_le_bytes())?;
        output.write_all(&bytes)?;
        output.flush()?;
    }
    Ok(())
}
