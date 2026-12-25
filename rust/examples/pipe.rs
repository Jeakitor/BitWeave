//! Lets `tests/compare.py` call the library many times without starting a new program each time.
//!
//! Request: operation u8, block size u32, data length u32, data (all little-endian).
//! Operations 0..=3 compress with only that codec, 4 with the default ones, 5 with all;
//! 6 decompresses. Answer: status u8, length u32, then the result or the error message.

use std::io::{Read, Write};

use bitweave::archive::Codec;
use bitweave::{Error, engine};

fn main() -> std::io::Result<()> {
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut head = [0; 9];
    while input.read_exact(&mut head).is_ok() {
        let number = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()) as usize;
        let mut data = vec![0; number(5)];
        input.read_exact(&mut data)?;
        let compress =
            |codecs| engine::compress(&data, number(1), codecs).map(|(archive, _)| archive);
        let result = match head[0] {
            6 => engine::decompress(&data),
            5 => compress(engine::Try::All),
            4 => compress(engine::Try::Default),
            id => compress(engine::Try::Only(Codec::ALL[usize::from(id)])),
        };
        let (status, bytes) = match result {
            Ok(bytes) => (b'=', bytes),
            Err(e) => {
                let kind = match e {
                    Error::Archive(_) => b'A',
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
