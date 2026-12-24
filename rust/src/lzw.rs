//! LZW codec (codec 2): 12-bit codes, at most 4096 entries, no new entries once full.
//!
//! Body: the codes, then 4 zero bits if needed to fill the last byte.

use crate::bits::{BitReader, BitWriter, copy_from};
use crate::{Result, bad};

const CODE_WIDTH: u32 = 12;
const MAX_ENTRIES: usize = 1 << CODE_WIDTH;

pub fn encode(block: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::default();
    let Some((&first, rest)) = block.split_first() else {
        return Vec::new(); // the engine never makes empty blocks
    };
    // (prefix code, next byte) -> code. 0 means none: codes 0..=255 are the single bytes.
    let mut table = vec![0u16; MAX_ENTRIES << 8];
    let mut next_code = 256;
    let mut prefix = u16::from(first);
    for &b in rest {
        let entry = &mut table[usize::from(prefix) << 8 | usize::from(b)];
        if *entry > 0 {
            prefix = *entry;
            continue;
        }
        w.put(prefix.into(), CODE_WIDTH);
        if next_code < MAX_ENTRIES {
            *entry = next_code as u16;
            next_code += 1;
        }
        prefix = b.into();
    }
    w.put(prefix.into(), CODE_WIDTH);
    w.finish()
}

/// Append the decoded block to `out`.
pub fn decode(body: &[u8], out_len: usize, out: &mut Vec<u8>) -> Result<()> {
    let longest = (CODE_WIDTH as usize * out_len).div_ceil(8); // one code per byte
    if !(2..=longest).contains(&body.len()) {
        return bad(format!(
            "LZW body length {} impossible for {out_len} bytes",
            body.len()
        ));
    }
    let bit_count = body.len() * 8;
    let mut r = BitReader::new(body);
    let first = r.take(CODE_WIDTH);
    if first >= 256 {
        return bad(format!("first LZW code {first} is not a single byte"));
    }
    let end = out.len() + out_len;
    // Entry 256 + i is where its bytes already are in `out`: (start, length). Each new entry is
    // the previous string plus the byte that follows it.
    let mut entries: Vec<(usize, usize)> = Vec::new();
    let mut previous = (out.len(), 1);
    out.push(first as u8);

    while out.len() < end {
        if r.pos + CODE_WIDTH as usize > bit_count {
            let left = bit_count - r.pos;
            return bad(format!(
                "read of {CODE_WIDTH} bits overruns boundary ({left} left)"
            ));
        }
        let code = r.take(CODE_WIDTH) as usize;
        let next = 256 + entries.len();
        let len = if code < 256 {
            1
        } else if code < next {
            entries[code - 256].1
        } else if code == next && next < MAX_ENTRIES {
            previous.1 + 1 // the entry being defined right now
        } else {
            return bad(format!("LZW code {code} beyond next entry {next}"));
        };
        if out.len() + len > end {
            return bad("LZW output would exceed declared block length");
        }
        if next < MAX_ENTRIES {
            entries.push((previous.0, previous.1 + 1));
        }
        previous = (out.len(), len);
        if code < 256 {
            out.push(code as u8);
        } else {
            copy_from(out, entries[code - 256].0, len);
        }
    }

    let left = bit_count - r.pos;
    if left != 0 && left != 4 {
        return bad(format!("{left} unexpected bits after LZW stream"));
    }
    if r.take(left as u32) != 0 {
        return bad("non-zero LZW padding bits");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worked_example() {
        // codes a, b, 256 (ab), 258 (aba, being defined right now), b
        let body = encode(b"abababab");
        assert_eq!(body, [0x06, 0x10, 0x62, 0x10, 0x01, 0x02, 0x06, 0x20]);
        let mut out = b"before".to_vec();
        decode(&body, 8, &mut out).unwrap();
        assert_eq!(out, b"beforeabababab");
    }
}
