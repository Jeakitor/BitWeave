//! LZ77 + Huffman codec (codec 3). The block becomes literal bytes and matches ("copy `length`
//! bytes from `distance` bytes back"), which are then Huffman coded.
//!
//! Body: literal/length code | distance code | payload bit count u32 LE | payload
//! - literal symbols 0..=255; length symbol 256 + a, a = bit length of (length - 4), a - 1 extra bits
//! - distance symbol b = bit length of distance, then b - 1 extra bits
//! - extra bits are the value without its leading 1 bit

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::bits::{BitReader, BitWriter, copy_from};
use crate::huffman::{self, Code, Decoder};
use crate::{Result, bad};

const MIN_MATCH: usize = 4;
const MAX_MATCH: usize = 259;
const FIRST_LENGTH_SYMBOL: usize = 256;
const LITERAL_ALPHABET: usize = 265; // 256 bytes + length symbols for bit lengths 0..=8
const DISTANCE_ALPHABET: usize = 21; // bit lengths 1..=20; symbol 0 is never valid
const MAX_CHAIN: usize = 32; // earlier positions tried per match
const GOOD_MATCH: usize = 32; // a match this long is taken without searching the next byte
const BYTE_VALUE: i32 = 4; // one more matched byte is worth this many distance bits

const NONE: u32 = u32::MAX;

fn bit_length(x: usize) -> u32 {
    usize::BITS - x.leading_zeros()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Token {
    Literal(u8),
    Match { length: usize, distance: usize },
}

/// Finds earlier positions that start with the same 4 bytes.
struct Index<'a> {
    data: &'a [u8],
    multiplier: u32,
    shift: u32,
    latest: Vec<u32>,  // hash of 4 bytes -> latest position with that hash
    earlier: Vec<u32>, // position -> previous position with the same hash
}

impl<'a> Index<'a> {
    fn new(data: &'a [u8]) -> Self {
        // A random odd multiplier: nobody can prepare data whose strings all share one hash,
        // which would make the search very slow. It has no influence on the result.
        Self::with_multiplier(data, RandomState::new().build_hasher().finish() as u32 | 1)
    }

    fn with_multiplier(data: &'a [u8], multiplier: u32) -> Self {
        let bits = bit_length(data.len()).clamp(8, 17);
        Index {
            data,
            multiplier,
            shift: 32 - bits,
            latest: vec![NONE; 1 << bits],
            earlier: vec![NONE; data.len()],
        }
    }

    fn key(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.data[i..i + 4].try_into().unwrap())
    }

    fn hash(&self, key: u32) -> usize {
        (key.wrapping_mul(self.multiplier) >> self.shift) as usize
    }

    /// Remember position `i`.
    fn insert(&mut self, i: usize) {
        let hash = self.hash(self.key(i));
        self.earlier[i] = self.latest[hash];
        self.latest[hash] = i as u32;
    }
}

/// How many bytes from `a` and from `b` on are the same, up to `limit`. Needs a < b.
fn common_length(data: &[u8], a: usize, b: usize, limit: usize) -> usize {
    let (x, y) = (&data[a..a + limit], &data[b..b + limit]);
    let mut n = 0;
    for (p, q) in x.as_chunks::<8>().0.iter().zip(y.as_chunks::<8>().0) {
        let different = u64::from_le_bytes(*p) ^ u64::from_le_bytes(*q);
        if different != 0 {
            return n + (different.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    n + x[n..]
        .iter()
        .zip(&y[n..])
        .take_while(|(p, q)| p == q)
        .count()
}

/// A match found at one byte is held until the next byte has been searched too (lazy matching).
/// If that one is better, the held match is dropped and its first byte becomes a literal.
/// Must choose exactly as `find_tokens` in lz77.py does.
fn find_tokens(mut index: Index) -> Vec<Token> {
    let data = index.data;
    let n = data.len();
    // is (length, distance) better than (length2, distance2)? Far matches need more extra bits.
    let better = |length: usize, distance: usize, length2: usize, distance2: usize| {
        BYTE_VALUE * (length as i32 - length2 as i32)
            > bit_length(distance) as i32 - bit_length(distance2) as i32
    };
    let mut tokens = Vec::with_capacity(n / 4);
    let mut held = None; // match (length, distance) that starts at i - 1
    let mut i = 0;
    while i < n {
        let (mut best, mut distance) = (MIN_MATCH - 1, 0); // distance 0 means no match
        if i + MIN_MATCH <= n {
            index.insert(i);
            if held.is_none_or(|(length, _)| length < GOOD_MATCH) {
                let limit = MAX_MATCH.min(n - i);
                let key = index.key(i);
                let mut candidate = index.earlier[i];
                let mut tried = 0;
                while candidate != NONE && tried < MAX_CHAIN {
                    let c = candidate as usize;
                    candidate = index.earlier[c];
                    if index.key(c) != key {
                        continue; // other bytes with the same hash do not count as a try
                    }
                    tried += 1;
                    // a longer match must agree on the byte just past the current best
                    if data[c + best] == data[i + best] {
                        let length = common_length(data, c, i, limit);
                        if length > best && (distance == 0 || better(length, i - c, best, distance))
                        {
                            (best, distance) = (length, i - c);
                            if best == limit {
                                break;
                            }
                        }
                    }
                }
            }
        }

        if let Some((length, held_distance)) = held {
            if distance > 0 && better(best, distance, length, held_distance) {
                tokens.push(Token::Literal(data[i - 1]));
                held = Some((best, distance));
                i += 1;
                continue;
            }
            tokens.push(Token::Match {
                length,
                distance: held_distance,
            });
            let end = i - 1 + length;
            // remember positions inside the match too, but only every 8th in a long one (speed)
            for j in (i + 1..end.min(n + 1 - MIN_MATCH)).step_by(if length < 64 { 1 } else { 8 }) {
                index.insert(j);
            }
            held = None;
            i = end;
            continue;
        }
        if distance > 0 {
            held = Some((best, distance));
        } else {
            tokens.push(Token::Literal(data[i]));
        }
        i += 1;
    }
    tokens
}

/// The bits of `x` after its leading 1 bit.
fn put_extra(w: &mut BitWriter, x: usize) {
    let width = bit_length(x).saturating_sub(1);
    w.put((x & ((1 << width) - 1)) as u32, width);
}

pub fn encode(block: &[u8]) -> Vec<u8> {
    let tokens = find_tokens(Index::new(block));
    let length_symbol = |length| FIRST_LENGTH_SYMBOL + bit_length(length - MIN_MATCH) as usize;
    let mut literals = [0; LITERAL_ALPHABET];
    let mut distances = [0; DISTANCE_ALPHABET];
    for t in &tokens {
        match *t {
            Token::Literal(b) => literals[usize::from(b)] += 1,
            Token::Match { length, distance } => {
                literals[length_symbol(length)] += 1;
                distances[bit_length(distance) as usize] += 1;
            }
        }
    }
    let (literals, distances) = (Code::new(&literals), Code::new(&distances));
    let mut w = BitWriter::default();
    for t in &tokens {
        match *t {
            Token::Literal(b) => literals.put(&mut w, b.into()),
            Token::Match { length, distance } => {
                literals.put(&mut w, length_symbol(length));
                put_extra(&mut w, length - MIN_MATCH);
                distances.put(&mut w, bit_length(distance) as usize);
                put_extra(&mut w, distance);
            }
        }
    }
    let mut body = Vec::new();
    literals.write(&mut body);
    distances.write(&mut body);
    huffman::write_payload(&mut body, w);
    body
}

/// Append the decoded block to `out`.
pub fn decode(body: &[u8], out_len: usize, out: &mut Vec<u8>) -> Result<()> {
    let mut pos = 0;
    let literals = huffman::read_lengths(body, &mut pos, LITERAL_ALPHABET)?;
    if literals.iter().all(|&len| len == 0) {
        return bad("LZ77 body has no symbols");
    }
    let distances = huffman::read_lengths(body, &mut pos, DISTANCE_ALPHABET)?;
    if distances[0] > 0 {
        return bad("invalid LZ77 distance symbol");
    }
    let used = |lengths: &[u8]| lengths.iter().any(|&len| len > 0);
    if used(&distances) != used(&literals[FIRST_LENGTH_SYMBOL..]) {
        return bad("LZ77 length and distance codes do not belong together");
    }
    let (bit_count, payload) = huffman::read_payload(body, pos)?;
    let (literals, distances) = (Decoder::new(&literals), Decoder::new(&distances));

    let mut r = BitReader::new(payload);
    let block_start = out.len();
    let end = block_start + out_len;
    out.reserve(out_len);
    while out.len() < end {
        let symbol = literals.take(&mut r)?;
        if symbol < FIRST_LENGTH_SYMBOL {
            out.push(symbol as u8);
            continue;
        }
        let mut length = MIN_MATCH;
        if symbol > FIRST_LENGTH_SYMBOL {
            let extra = (symbol - FIRST_LENGTH_SYMBOL - 1) as u32;
            length += (1 << extra | r.take(extra)) as usize;
        }
        let extra = distances.take(&mut r)? as u32 - 1; // symbol 0 was refused above
        let distance = (1 << extra | r.take(extra)) as usize;
        if distance > out.len() - block_start {
            return bad("LZ77 match starts before its block");
        }
        if out.len() + length > end {
            return bad("LZ77 output would exceed declared block length");
        }
        copy_from(out, out.len() - distance, length);
    }
    if r.pos != bit_count {
        return bad(format!(
            "LZ77 codes use {} bits, but {bit_count} were declared",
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
        let tokens = find_tokens(Index::new(b"abcabcabcabc"));
        assert_eq!(tokens[..3], b"abc".map(Token::Literal));
        assert_eq!(
            tokens[3..],
            [Token::Match {
                length: 9,
                distance: 3
            }]
        );
    }

    #[test]
    fn prepared_data_cannot_share_one_hash() {
        // 4-byte strings that all get hash 0 with a multiplier the attacker knows
        let known: u32 = 2_654_435_761;
        let mut inverse = 1u32;
        for _ in 0..5 {
            inverse = inverse.wrapping_mul(2u32.wrapping_sub(known.wrapping_mul(inverse)));
        }
        let data: Vec<u8> = (0..1u32 << 14)
            .flat_map(|v| v.wrapping_mul(inverse).to_le_bytes())
            .collect();
        let hashes = |index: &Index| {
            let mut all: Vec<_> = (0..data.len())
                .step_by(4)
                .map(|i| index.hash(index.key(i)))
                .collect();
            all.sort();
            all.dedup();
            all.len()
        };
        let weak = Index::with_multiplier(&data, known);
        assert_eq!(hashes(&weak), 1);
        let index = Index::new(&data);
        assert!(hashes(&index) > 1000, "{}", hashes(&index));
        assert_eq!(find_tokens(weak), find_tokens(index)); // the multiplier changes speed only
    }
}
