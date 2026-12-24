//! Bit-level writer and reader, and the copy step LZ77 and LZW share. Most significant bit first.

#[derive(Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    pending: u64, // the low `count` bits are not in `bytes` yet
    count: u32,   // 0..=7 between calls
}

impl BitWriter {
    /// Append the low `width` bits of `value`. Higher bits must be zero; width is at most 32.
    pub fn put(&mut self, value: u32, width: u32) {
        debug_assert!(width <= 32 && u64::from(value) < 1 << width);
        self.pending = self.pending << width | u64::from(value);
        self.count += width;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.pending >> self.count) as u8);
        }
    }

    pub fn bit_len(&self) -> usize {
        self.bytes.len() * 8 + self.count as usize
    }

    /// The bytes, with zero bits added to fill the last one.
    pub fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
        self.bytes
    }
}

/// Reads past the end give zeros. Decoders compare `pos` with the declared bit count at the end.
pub struct BitReader<'a> {
    data: &'a [u8],
    pub pos: usize, // in bits
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }

    /// The next bits, starting at the top of the result. At least 57 of them are real.
    pub fn peek(&self) -> u64 {
        let first = self.pos >> 3;
        let mut word = [0; 8];
        if let Some(chunk) = self.data.get(first..first + 8) {
            word.copy_from_slice(chunk);
        } else if let Some(rest) = self.data.get(first..) {
            word[..rest.len()].copy_from_slice(rest);
        }
        u64::from_be_bytes(word) << (self.pos & 7)
    }

    /// Take `width` bits, at most 32.
    pub fn take(&mut self, width: u32) -> u32 {
        if width == 0 {
            return 0;
        }
        let value = self.peek() >> (64 - width);
        self.pos += width as usize;
        value as u32
    }
}

/// Append `len` bytes, starting with the one at `start`. The copy may run into its own output:
/// it then repeats the bytes from `start` on.
pub fn copy_from(out: &mut Vec<u8>, start: usize, mut len: usize) {
    while len > 0 {
        let step = len.min(out.len() - start);
        out.extend_from_within(start..start + step);
        len -= step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_every_width() {
        let mut w = BitWriter::default();
        for width in 1..=32 {
            w.put(1 << (width - 1), width);
            w.put(0, width);
        }
        assert_eq!(w.bit_len(), 32 * 33);
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        for width in 1..=32 {
            assert_eq!((r.take(width), r.take(width)), (1 << (width - 1), 0));
        }
        assert_eq!((r.take(32), r.pos), (0, 32 * 34)); // past the end
    }

    #[test]
    fn copies_overlap() {
        let mut out = b"xab".to_vec();
        copy_from(&mut out, 1, 5);
        assert_eq!(out, b"xabababa");
    }
}
