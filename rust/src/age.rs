//! Encryption with a password, in the age format: <https://c2sp.org/age>.
//!
//! Only its password mode (scrypt) is supported. The official `age` program can decrypt the
//! result. The ciphers, the key derivation and the random numbers come from packages; this file
//! only arranges them as the specification says. The names of the keys are those used there.
//!
//! An age file is a short text header, 16 random bytes, and the content in pieces of 64 KiB, each
//! encrypted and protected against changes on its own.

use std::io::{self, Read, Seek, SeekFrom, Write};

use base64ct::{Base64Unpadded, Encoding};
use chacha20poly1305::aead::{Aead, AeadInOut, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{Error, Result, bad, read_error, write_error};

/// Start of every age file; the version follows.
pub const MAGIC: &[u8] = b"age-encryption.org/";
const VERSION_LINE: &str = "age-encryption.org/v1\n";
const SCRYPT_LABEL: &[u8] = b"age-encryption.org/v1/scrypt";
const CHUNK: usize = 64 << 10;
const TAG: usize = 16; // proves that a piece is unchanged
const NONCE: usize = 16;
const MAX_HEADER: u64 = 512; // one with a password has less than 200 bytes

/// Turning the password into a key takes 2^18 steps and 256 MiB, as in the official program.
pub const LOG_N: u8 = 18;
/// An archive may ask for any amount of memory. This allows 1 GiB.
pub const MAX_LOG_N: u8 = 20;

/// The key that the password gives, which only encrypts the file key.
fn wrap_key(password: &str, salt: &[u8; 16], log_n: u8) -> Result<ChaCha20Poly1305> {
    // scrypt would end the program if it did not get its memory, so ask for it once before
    let memory = 1024usize << log_n;
    if Vec::<u8>::new().try_reserve_exact(memory).is_err() {
        return Err(Error::SizeLimit(format!(
            "not enough memory: the password needs {} MiB",
            memory >> 20
        )));
    }
    let params = scrypt::Params::new(log_n, 8, 1).expect("log_n is at most MAX_LOG_N");
    let salt = [SCRYPT_LABEL, salt].concat();
    let mut key = [0; 32];
    scrypt::scrypt(password.as_bytes(), &salt, &params, &mut key).expect("32 bytes are allowed");
    Ok(ChaCha20Poly1305::new(&key.into()))
}

fn derive(file_key: &[u8; 16], salt: &[u8], purpose: &str) -> [u8; 32] {
    let mut key = [0; 32];
    Hkdf::<Sha256>::new(Some(salt), file_key)
        .expand(purpose.as_bytes(), &mut key)
        .expect("32 bytes are allowed");
    key
}

fn header_mac(file_key: &[u8; 16], header: &str) -> Hmac<Sha256> {
    Hmac::<Sha256>::new_from_slice(&derive(file_key, b"", "header"))
        .expect("any length is allowed")
        .chain_update(header)
}

fn payload_cipher(file_key: &[u8; 16], nonce: &[u8; NONCE]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(&derive(file_key, nonce, "payload").into())
}

/// The number of the piece in 11 bytes, then 1 for the last piece. So pieces cannot be swapped,
/// and an archive that was cut off is noticed.
fn chunk_nonce(number: u64, last: bool) -> Nonce {
    let mut nonce = [0; 12];
    nonce[3..11].copy_from_slice(&number.to_be_bytes());
    nonce[11] = last.into();
    nonce.into()
}

// ---------- encrypting ----------

/// Encrypts what is written to it. Without `finish`, the result is incomplete and cannot be read.
pub struct Encryptor<W> {
    output: W,
    cipher: ChaCha20Poly1305,
    number: u64,
    chunk: Vec<u8>, // not encrypted yet
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    match getrandom::fill(&mut bytes) {
        Ok(()) => Ok(bytes),
        Err(e) => Err(Error::Read(format!(
            "the system gave no random numbers: {e}"
        ))),
    }
}

impl<W: Write> Encryptor<W> {
    /// `log_n` is `LOG_N` except in tests.
    pub fn new(mut output: W, password: &str, log_n: u8) -> Result<Self> {
        if password.is_empty() {
            return Err(Error::Argument("the password is empty".into()));
        }
        if !(1..=MAX_LOG_N).contains(&log_n) {
            return Err(Error::Argument(format!("log_n must be 1..{MAX_LOG_N}")));
        }
        // new for every archive: the same key must never encrypt two different contents
        let (file_key, salt, nonce) = (random()?, random()?, random()?);
        let wrapped = wrap_key(password, &salt, log_n)?
            .encrypt(&Nonce::default(), &file_key[..]) // used once, so it may be zero
            .expect("16 bytes are allowed");
        let (salt, wrapped) = (encode(&salt), encode(&wrapped));
        let header = format!("{VERSION_LINE}-> scrypt {salt} {log_n}\n{wrapped}\n---");
        let mac = encode(&header_mac(&file_key, &header).finalize().into_bytes());
        output
            .write_all(format!("{header} {mac}\n").as_bytes())
            .and_then(|()| output.write_all(&nonce))
            .map_err(write_error)?;
        Ok(Encryptor {
            output,
            cipher: payload_cipher(&file_key, &nonce),
            number: 0,
            chunk: Vec::with_capacity(CHUNK + TAG),
        })
    }

    fn write_chunk(&mut self, last: bool) -> io::Result<()> {
        let nonce = chunk_nonce(self.number, last);
        self.cipher
            .encrypt_in_place(&nonce, b"", &mut self.chunk)
            .expect("64 KiB are allowed");
        // counted before writing: after an error, no nonce is used again
        self.number += 1;
        let result = self.output.write_all(&self.chunk);
        self.chunk.clear();
        result
    }

    /// Write the last piece.
    pub fn finish(mut self) -> io::Result<()> {
        self.write_chunk(true)?;
        self.output.flush()
    }
}

impl<W: Write> Write for Encryptor<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.chunk.len() == CHUNK && !data.is_empty() {
            self.write_chunk(false)?; // only now it is known that it is not the last one
        }
        let n = data.len().min(CHUNK - self.chunk.len());
        self.chunk.extend(&data[..n]);
        Ok(n)
    }

    /// What does not fill a piece stays here until `finish`.
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn encode(bytes: &[u8]) -> String {
    Base64Unpadded::encode_string(bytes)
}

// ---------- decrypting ----------

/// Gives the decrypted content, from any position. Nothing is given out unchecked.
pub struct Decryptor<R> {
    input: R,
    cipher: ChaCha20Poly1305,
    start: u64, // of the pieces
    end: u64,
    size: u64, // decrypted
    position: u64,
    loaded: Option<u64>, // number of the piece in `chunk`
    chunk: Vec<u8>,
}

struct Header<'a> {
    salt: [u8; 16],
    log_n: u8,
    wrapped: [u8; 32],
    checked: &'a str, // what the MAC protects
    mac: [u8; 32],
    size: usize,
}

/// Exactly `N` bytes, written in the only correct way.
fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    Base64Unpadded::decode_vec(text).ok()?.try_into().ok()
}

/// `data` starts with the header.
fn parse_header(data: &[u8]) -> Result<Header<'_>> {
    // the header is plain text, the bytes after it are not
    let text = match std::str::from_utf8(data) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&data[..e.valid_up_to()]).unwrap_or_default(),
    };
    let Some(rest) = text.strip_prefix(VERSION_LINE) else {
        return bad("unsupported version of the age format");
    };
    let Some(rest) = rest.strip_prefix("-> scrypt ") else {
        return bad("not encrypted with a password");
    };
    let parsed = || {
        let (line, rest) = rest.split_once('\n')?;
        let (salt, log_n) = line.split_once(' ')?;
        let (wrapped, rest) = rest.split_once('\n')?;
        let (mac, after) = rest.strip_prefix("--- ")?.split_once('\n')?;
        let digits = log_n.bytes().all(|b| b.is_ascii_digit()) && !log_n.starts_with('0');
        Some(Header {
            salt: decode(salt)?,
            log_n: match log_n.parse() {
                Ok(n) if digits => n,
                Err(_) if digits && !log_n.is_empty() => u8::MAX, // too large in any case
                _ => return None,
            },
            wrapped: decode(wrapped)?,
            checked: &text[..text.len() - rest.len() + "---".len()],
            mac: decode(mac)?,
            size: text.len() - after.len(),
        })
    };
    match parsed() {
        Some(header) => Ok(header),
        None => bad("malformed encryption header"),
    }
}

impl<R: Read + Seek> Decryptor<R> {
    /// `size` is the length of `input`, which is read from its beginning.
    pub fn new(mut input: R, size: u64, password: &str) -> Result<Self> {
        let mut data = Vec::new();
        input.rewind().map_err(read_error)?;
        (&mut input)
            .take(MAX_HEADER)
            .read_to_end(&mut data)
            .map_err(read_error)?;
        let header = parse_header(&data)?;
        if header.log_n > MAX_LOG_N {
            return Err(Error::SizeLimit(format!(
                "checking the password would need more than {} MiB of memory",
                1 << (MAX_LOG_N - 10)
            )));
        }
        let file_key = wrap_key(password, &header.salt, header.log_n)?
            .decrypt(&Nonce::default(), &header.wrapped[..])
            .map_err(|_| Error::Password)?;
        let file_key = file_key
            .try_into()
            .expect("32 bytes without the 16 of the tag");
        if header_mac(&file_key, header.checked)
            .verify_slice(&header.mac)
            .is_err()
        {
            return bad("the encryption header was changed");
        }
        let start = (header.size + NONCE) as u64;
        let nonce = data.get(header.size..header.size + NONCE);
        let nonce = nonce.and_then(|n| n.try_into().ok());
        let length = size.checked_sub(start).filter(|n| *n >= TAG as u64);
        let (Some(nonce), Some(length)) = (nonce, length) else {
            return damaged();
        };
        let chunks = length.div_ceil((CHUNK + TAG) as u64);
        let last = length - (chunks - 1) * (CHUNK + TAG) as u64;
        if last < TAG as u64 || last == TAG as u64 && chunks > 1 {
            return damaged(); // an empty piece is only right if there is nothing else
        }
        let mut decryptor = Decryptor {
            input,
            cipher: payload_cipher(&file_key, nonce),
            start,
            end: size,
            size: length - chunks * TAG as u64,
            position: 0,
            loaded: None,
            chunk: Vec::with_capacity(CHUNK + TAG),
        };
        // the last piece proves that nothing is missing, so `size` can be trusted
        decryptor.load(chunks - 1).map_err(read_error)?;
        Ok(decryptor)
    }

    /// Length of the decrypted content.
    pub fn size(&self) -> u64 {
        self.size
    }

    fn load(&mut self, number: u64) -> io::Result<()> {
        if self.loaded == Some(number) {
            return Ok(());
        }
        self.loaded = None;
        let from = self.start + number * (CHUNK + TAG) as u64;
        let length = (self.end - from).min((CHUNK + TAG) as u64);
        let last = from + length == self.end;
        self.chunk.resize(length as usize, 0);
        self.input.seek(SeekFrom::Start(from))?;
        self.input.read_exact(&mut self.chunk)?;
        let nonce = chunk_nonce(number, last);
        let result = self.cipher.decrypt_in_place(&nonce, b"", &mut self.chunk);
        if result.is_err() {
            return damaged().map_err(io::Error::other);
        }
        self.loaded = Some(number);
        Ok(())
    }
}

fn damaged<T>() -> Result<T> {
    bad("the encrypted data is damaged or incomplete")
}

impl<R: Read + Seek> Read for Decryptor<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.size || buffer.is_empty() {
            return Ok(0);
        }
        self.load(self.position / CHUNK as u64)?;
        let rest = &self.chunk[(self.position % CHUNK as u64) as usize..];
        let n = rest.len().min(buffer.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        self.position += n as u64;
        Ok(n)
    }
}

impl<R> Seek for Decryptor<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const FAST: u8 = 4; // the real setting would take minutes in a debug build

    fn encrypt(data: &[u8], piece: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encryptor = Encryptor::new(&mut out, "secret", FAST).unwrap();
        for piece in data.chunks(piece) {
            encryptor.write_all(piece).unwrap();
        }
        encryptor.finish().unwrap();
        out
    }

    fn open(data: &[u8], password: &str) -> Result<Decryptor<Cursor<Vec<u8>>>> {
        Decryptor::new(Cursor::new(data.to_vec()), data.len() as u64, password)
    }

    fn decrypt(data: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut decryptor = open(data, "secret")?;
        decryptor.read_to_end(&mut out).map_err(read_error)?;
        Ok(out)
    }

    fn sample(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i * i / 7) as u8).collect()
    }

    #[test]
    fn round_trips_at_the_borders_of_pieces() {
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 1] {
            let data = sample(size);
            for piece in [1000, CHUNK, 3 * CHUNK] {
                assert!(decrypt(&encrypt(&data, piece)).unwrap() == data, "{size}");
            }
        }
    }

    #[test]
    fn reads_from_any_position() {
        let data = sample(2 * CHUNK + 500);
        let mut decryptor = open(&encrypt(&data, 1000), "secret").unwrap();
        assert_eq!(decryptor.size(), data.len() as u64);
        for start in [CHUNK - 3, 0, 2 * CHUNK + 1, CHUNK, data.len()] {
            let mut piece = vec![0; 10.min(data.len() - start)];
            decryptor.seek(SeekFrom::Start(start as u64)).unwrap();
            decryptor.read_exact(&mut piece).unwrap();
            assert_eq!(piece, data[start..start + piece.len()]);
        }
        assert_eq!(
            decryptor.seek(SeekFrom::End(5)).unwrap(),
            data.len() as u64 + 5
        );
        assert_eq!(decryptor.read(&mut [0; 9]).unwrap(), 0);
        assert!(decryptor.seek(SeekFrom::Current(-(1 << 40))).is_err());
    }

    #[test]
    fn nothing_repeats() {
        // the same input and password must give other random values, keys and contents
        let (a, b) = (encrypt(&[7; 100], 100), encrypt(&[7; 100], 100));
        let (x, y) = (parse_header(&a).unwrap(), parse_header(&b).unwrap());
        assert!(x.salt != y.salt && x.wrapped != y.wrapped && x.mac != y.mac);
        assert_ne!(a[x.size..][..NONCE], b[y.size..][..NONCE]);
        assert_ne!(a[x.size + NONCE..], b[y.size + NONCE..]);
        // equal pieces look different too
        let c = encrypt(&[7; 2 * CHUNK], CHUNK);
        let pieces = &c[parse_header(&c).unwrap().size + NONCE..];
        assert!(pieces[..CHUNK] != pieces[CHUNK + TAG..][..CHUNK]);
    }

    #[test]
    fn every_change_is_noticed() {
        let small = encrypt(b"some text", 100);
        for i in 0..small.len() {
            for bit in 0..8 {
                let mut changed = small.clone();
                changed[i] ^= 1 << bit;
                // a larger work factor is slow, and an even larger one is refused
                if !matches!(parse_header(&changed), Ok(h) if h.log_n != FAST) {
                    assert!(decrypt(&changed).is_err(), "byte {i}, bit {bit}");
                }
            }
            assert!(decrypt(&small[..i]).is_err(), "{i} bytes left");
        }
        assert!(decrypt(&[&small[..], b"x"].concat()).is_err());

        let large = encrypt(&sample(3 * CHUNK), 1000);
        let start = parse_header(&large).unwrap().size + NONCE;
        let (head, pieces) = large.split_at(start);
        let pieces: Vec<_> = pieces.chunks(CHUNK + TAG).collect();
        for order in [
            &[0, 1][..],
            &[1, 0, 2],
            &[0, 2],
            &[0, 1, 2, 2],
            &[0, 1, 1, 2],
            &[],
        ] {
            let mixed: Vec<_> = order.iter().map(|&i: &usize| pieces[i]).collect();
            assert!(
                decrypt(&[head, &mixed.concat()].concat()).is_err(),
                "{order:?}"
            );
        }
    }

    #[test]
    fn explains_what_is_wrong() {
        let good = encrypt(b"x", 1);
        assert_eq!(open(&good, "Secret").err(), Some(Error::Password));
        let text = String::from_utf8_lossy(&good).into_owned();
        let with = |from: &str, to: &str| decrypt(text.replacen(from, to, 1).as_bytes());
        for (from, to, message) in [
            ("/v1", "/v2", "unsupported version of the age format"),
            ("scrypt", "X25519", "not encrypted with a password"),
            (" 4\n", " 04\n", "malformed encryption header"),
            (" 4\n", " \n", "malformed encryption header"),
            (" 4\n", " +4\n", "malformed encryption header"),
        ] {
            assert_eq!(with(from, to), Err(Error::Archive(message.into())));
        }
        for too_large in [" 21\n", " 64\n", " 256\n", " 99999999999999999999999\n"] {
            assert!(matches!(with(" 4\n", too_large), Err(Error::SizeLimit(_))));
        }
        let empty = Encryptor::new(Vec::new(), "", FAST);
        assert!(matches!(empty.err(), Some(Error::Argument(_))));
    }
}
