//! Canonical Huffman codec (codec 1), and the code tables LZ77 shares with it.
//!
//! Body: bitmap[32] | lengths[k] | payload bit count u32 LE | payload

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::bits::{BitReader, BitWriter};
use crate::{Result, bad};

const ALPHABET: usize = 256;
const MAX_CODE_LENGTH: usize = 32;
const LOOKUP_BITS: usize = 11; // codes up to this length are decoded with one table lookup

// ---------- encoding ----------

/// A code for symbols 0..n. Length 0 means the symbol is not used.
pub struct Code {
    pub lengths: Vec<u8>,
    codes: Vec<u32>,
}

impl Code {
    pub fn new(frequencies: &[u32]) -> Self {
        let lengths = code_lengths(frequencies);
        let mut codes = vec![0; lengths.len()];
        let (mut code, mut previous) = (0u64, 0);
        for s in canonical_order(&lengths) {
            if previous > 0 {
                code = (code + 1) << (lengths[s] - previous);
            }
            codes[s] = code as u32;
            previous = lengths[s];
        }
        Code { lengths, codes }
    }

    pub fn put(&self, w: &mut BitWriter, symbol: usize) {
        w.put(self.codes[symbol], self.lengths[symbol].into());
    }

    /// Bitmap of used symbols, then one length byte per used symbol.
    pub fn write(&self, body: &mut Vec<u8>) {
        let mut bitmap = vec![0u8; self.lengths.len().div_ceil(8)];
        for (s, &len) in self.lengths.iter().enumerate() {
            if len > 0 {
                bitmap[s >> 3] |= 0x80 >> (s & 7);
            }
        }
        body.extend(bitmap);
        body.extend(self.lengths.iter().filter(|&&len| len > 0));
    }
}

/// Used symbols in (length, symbol) order.
fn canonical_order(lengths: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lengths.len()).filter(|&s| lengths[s] > 0).collect();
    order.sort_by_key(|&s| lengths[s]); // stable, so symbols stay ascending
    order
}

fn code_lengths(frequencies: &[u32]) -> Vec<u8> {
    let n = frequencies.len();
    let mut lengths = vec![0; n];
    // Entries are (frequency, smallest symbol below, node). The second is unique, so the tree is
    // always the same one. Nodes below n are symbols; node n + i has the children pairs[i].
    let mut heap: BinaryHeap<_> = (0..n)
        .filter(|&s| frequencies[s] > 0)
        .map(|s| Reverse((frequencies[s], s, s)))
        .collect();
    let mut pairs = Vec::new();
    let root = loop {
        let Some(Reverse((f1, s1, a))) = heap.pop() else {
            return lengths; // no symbols
        };
        let Some(Reverse((f2, s2, b))) = heap.pop() else {
            break a;
        };
        heap.push(Reverse((f1 + f2, s1.min(s2), n + pairs.len())));
        pairs.push((a, b));
    };
    if root < n {
        lengths[root] = 1; // a single symbol still needs a 1-bit code
        return lengths;
    }
    let mut stack = vec![(root, 0)];
    while let Some((node, depth)) = stack.pop() {
        if node < n {
            lengths[node] = depth;
        } else {
            let (a, b) = pairs[node - n];
            stack.extend([(a, depth + 1), (b, depth + 1)]);
        }
    }
    // more than 32 bits would need a block over 1 MiB
    debug_assert!(
        lengths
            .iter()
            .all(|&len| usize::from(len) <= MAX_CODE_LENGTH)
    );
    lengths
}

/// Append the bit count and the bits.
pub fn write_payload(body: &mut Vec<u8>, w: BitWriter) {
    body.extend((w.bit_len() as u32).to_le_bytes());
    body.extend(w.finish());
}

pub fn encode(block: &[u8]) -> Vec<u8> {
    let mut frequencies = [0; ALPHABET];
    for &b in block {
        frequencies[usize::from(b)] += 1;
    }
    let code = Code::new(&frequencies);
    let mut w = BitWriter::default();
    for &b in block {
        code.put(&mut w, b.into());
    }
    let mut body = Vec::new();
    code.write(&mut body);
    write_payload(&mut body, w);
    body
}

// ---------- decoding ----------

/// Read and check what `Code::write` wrote, and move `pos` past it. Returns one length per
/// symbol. A code without symbols is all zeros: the caller decides if that is allowed.
pub fn read_lengths(body: &[u8], pos: &mut usize, alphabet: usize) -> Result<Vec<u8>> {
    let size = alphabet.div_ceil(8);
    let Some(bitmap) = body.get(*pos..*pos + size) else {
        return bad("body too short for its symbol bitmap");
    };
    let symbols: Vec<usize> = (0..size * 8)
        .filter(|s| bitmap[s >> 3] & (0x80 >> (s & 7)) != 0)
        .collect();
    if symbols.last().is_some_and(|&s| s >= alphabet) {
        return bad("unused symbol bitmap bits are set");
    }
    *pos += size;
    let Some(stored) = body.get(*pos..*pos + symbols.len()) else {
        return bad("body too short for its code lengths");
    };
    *pos += symbols.len();
    if stored
        .iter()
        .any(|&len| !(1..=MAX_CODE_LENGTH).contains(&len.into()))
    {
        return bad("Huffman code length outside 1..32");
    }
    if stored.len() == 1 {
        if stored[0] != 1 {
            return bad("single-symbol code must have length 1");
        }
    } else if !stored.is_empty()
        && stored
            .iter()
            .map(|&len| 1u64 << (MAX_CODE_LENGTH - usize::from(len)))
            .sum::<u64>()
            != 1 << MAX_CODE_LENGTH
    {
        return bad("Huffman code lengths are not a complete prefix code (Kraft sum != 1)");
    }
    let mut lengths = vec![0; alphabet];
    for (&s, &len) in symbols.iter().zip(stored) {
        lengths[s] = len;
    }
    Ok(lengths)
}

/// Read what `write_payload` wrote: (bit count, payload).
pub fn read_payload(body: &[u8], pos: usize) -> Result<(usize, &[u8])> {
    let Some((count, payload)) = body.get(pos..).and_then(|rest| rest.split_first_chunk()) else {
        return bad("body too short for its payload bit count");
    };
    let bit_count = u32::from_le_bytes(*count) as usize;
    if payload.len() != bit_count.div_ceil(8) {
        return bad("body length does not match payload bit count");
    }
    let pad = payload.len() * 8 - bit_count;
    if pad > 0 && payload[payload.len() - 1] & ((1 << pad) - 1) != 0 {
        return bad("non-zero padding bits");
    }
    Ok((bit_count, payload))
}

pub struct Decoder {
    lookup: Vec<(u16, u8)>, // next LOOKUP_BITS bits -> (symbol, code length); length 0: not here
    order: Vec<usize>,      // canonical order
    // per code length: how many codes, the first code, and where its symbol is in `order`
    count: [u64; MAX_CODE_LENGTH + 1],
    first: [u64; MAX_CODE_LENGTH + 1],
    offset: [usize; MAX_CODE_LENGTH + 1],
}

impl Decoder {
    /// `lengths` must come from `read_lengths`, which checks that they form a valid code.
    pub fn new(lengths: &[u8]) -> Self {
        let mut d = Decoder {
            lookup: Vec::with_capacity(1 << LOOKUP_BITS),
            order: canonical_order(lengths),
            count: [0; MAX_CODE_LENGTH + 1],
            first: [0; MAX_CODE_LENGTH + 1],
            offset: [0; MAX_CODE_LENGTH + 1],
        };
        for &s in &d.order {
            d.count[usize::from(lengths[s])] += 1;
        }
        let (mut code, mut index) = (0, 0);
        for len in 1..=MAX_CODE_LENGTH {
            d.first[len] = code;
            d.offset[len] = index;
            code = (code + d.count[len]) << 1;
            index += d.count[len] as usize;
        }
        // Codes ascend in canonical order, so the entries can simply be appended.
        for &s in &d.order {
            let len = lengths[s];
            if usize::from(len) <= LOOKUP_BITS {
                let entries = 1 << (LOOKUP_BITS - usize::from(len));
                d.lookup
                    .extend(std::iter::repeat_n((s as u16, len), entries));
            }
        }
        d.lookup.resize(1 << LOOKUP_BITS, (0, 0));
        d
    }

    pub fn take(&self, r: &mut BitReader) -> Result<usize> {
        let bits = r.peek();
        let (symbol, len) = self.lookup[(bits >> (64 - LOOKUP_BITS)) as usize];
        if len > 0 {
            r.pos += usize::from(len);
            return Ok(symbol.into());
        }
        for len in LOOKUP_BITS + 1..=MAX_CODE_LENGTH {
            let code = bits >> (64 - len);
            // two-sided check: a code below `first` must not become a wrong index
            if (self.first[len]..self.first[len] + self.count[len]).contains(&code) {
                r.pos += len;
                return Ok(self.order[self.offset[len] + (code - self.first[len]) as usize]);
            }
        }
        bad("invalid Huffman code") // a single-symbol code met a 1 bit
    }
}

/// Append the decoded block to `out`.
pub fn decode(body: &[u8], out_len: usize, out: &mut Vec<u8>) -> Result<()> {
    let mut pos = 0;
    let lengths = read_lengths(body, &mut pos, ALPHABET)?;
    let used = || {
        lengths
            .iter()
            .filter(|&&len| len > 0)
            .map(|&len| usize::from(len))
    };
    let (Some(shortest), Some(longest)) = (used().min(), used().max()) else {
        return bad("Huffman bitmap has no symbols");
    };
    let (bit_count, payload) = read_payload(body, pos)?;
    if !(out_len * shortest..=out_len * longest).contains(&bit_count) {
        return bad("Huffman payload bit count impossible for this block length");
    }
    let decoder = Decoder::new(&lengths);
    let mut r = BitReader::new(payload);
    out.reserve(out_len);
    for _ in 0..out_len {
        out.push(decoder.take(&mut r)? as u8);
    }
    if r.pos != bit_count {
        return bad(format!(
            "Huffman codes use {} bits, but {bit_count} were declared",
            r.pos
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worked_example() {
        // a:5 b:2 r:2 c:1 d:1
        let body = encode(b"abracadabra");
        let lengths: Vec<u8> = body[32..37].to_vec();
        assert_eq!(lengths, [1, 3, 4, 4, 2]); // the same as in Python
        assert_eq!(body[37..41], 23u32.to_le_bytes());
        let mut out = Vec::new();
        decode(&body, 11, &mut out).unwrap();
        assert_eq!(out, b"abracadabra");
    }

    #[test]
    fn long_codes_survive() {
        // Fibonacci frequencies give the longest codes, past the lookup table
        let mut frequencies = vec![1u32, 1];
        while frequencies.len() < 33 {
            frequencies
                .push(frequencies[frequencies.len() - 1] + frequencies[frequencies.len() - 2]);
        }
        let code = Code::new(&frequencies);
        assert_eq!(code.lengths.iter().max(), Some(&32));
        let mut w = BitWriter::default();
        (0..33).for_each(|s| code.put(&mut w, s));
        let bytes = w.finish();
        let (decoder, mut r) = (Decoder::new(&code.lengths), BitReader::new(&bytes));
        for s in 0..33 {
            assert_eq!(decoder.take(&mut r), Ok(s));
        }
    }

    #[test]
    fn single_symbol_code_rejects_a_one_bit() {
        let mut body = encode(b"aaaaaaaa");
        *body.last_mut().unwrap() = 1;
        assert_eq!(
            decode(&body, 8, &mut Vec::new()),
            bad("invalid Huffman code")
        );
    }
}
