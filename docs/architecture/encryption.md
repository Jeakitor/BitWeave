# Encryption

Status: **final** with the release of version 0.5.0. Later versions of BitWeave must keep reading these archives. Accepted in D40; the reasons are in the [proposal](encryption-proposal.md).

**BitWeave's encryption is new and has not been reviewed by independent experts.** The method is well known and public, but mistakes in using it are possible. For secrets where a mistake would be serious, use an established program such as [age](https://age-encryption.org) or [VeraCrypt](https://veracrypt.io).

## What it does

`compress --encrypt` puts the archive into an [age file](https://c2sp.org/age) with a password. Contents, names, dates and sizes of the files are hidden. Restoring everything notices any change. `--only` and `inspect` check only the parts they read, as in archives without a password.

**Not hidden or not protected:**

- The size of the archive, that it is an age file, and when the archive was made.
- A weak password can be guessed. BitWeave warns below 12 characters. Several random words are a good choice.
- The original files stay where they are, unencrypted. So do restored files. While restoring, the data is in `NAME.<number>.tmp` beside the target; a power failure can leave it there.
- Someone can replace the archive with an older one that has the same password, or delete it.
- The password is in the memory of the computer while BitWeave works, and is not wiped reliably.

**A forgotten password cannot be recovered**, by nobody.

## Layout

```
age file  =  header (text, with the encrypted key)  +  16 random bytes  +  pieces of 64 KiB
content   =  archive of format version 3 with flag 1, and flag 2 for a single file
```

Everything about the age file is in [its specification](https://c2sp.org/age); BitWeave adds nothing to it. The parts used are scrypt (password to key), ChaCha20-Poly1305 (encryption and protection against changes), HKDF and HMAC with SHA-256.

- **Only passwords.** Files encrypted for a key are refused, and so is the text form of age files.
- **scrypt setting:** 2^18, which takes 256 MiB of memory. Archives can ask for more, up to 2^20 (1 GiB). Anything above is refused, and so is a setting for which the computer has too little memory.
- **New random values for every archive**, from the operating system: the key, the salt and the nonce.
- **A single file** is also stored with its name and date. Restoring sets the date and uses the name you give.

Every archive can also be opened without BitWeave's own encryption code: `age --decrypt -o plain.bwv archive.bwv` gives a version 3 archive without encryption, for BitWeave 0.5.0 or newer.

## Rules for the command

- The password is asked for, or read from the only line of `--password-file`. It is never an option by itself, since other programs could see it.
- A password given for an archive that is **not** encrypted is an error: someone may have replaced the archive.
- With a folder or several inputs, `--overwrite` replaces an encrypted file only if its name ends with `.bwv`. BitWeave cannot see whether other encrypted files are its own.
- "Wrong password, or the archive is damaged": if the start of the archive is damaged, the two cannot be told apart.
- The output can never replace the password file.

## How it is tested

| Check | Where |
|---|---|
| All 147 official test files for age are accepted or refused as intended. Most use features that BitWeave must refuse; their encrypted contents are tested again with a password | `rust/tests/age_check.py` |
| Against a separate age implementation in Python, written from the specification only | `rust/tests/age_check.py`, `rust/tests/age_reference.py` |
| Against the official `age` program, both directions | `rust/tests/age_official.py`, on GitHub (Linux) |
| Every changed bit, missing, added or swapped pieces | `rust/src/age.rs`, `rust/tests/age_check.py` |
| The command and the password prompt | `tests/test_cli.py` |

What tests cannot show is that random values are really random. That part is `random()` and `Encryptor::new` in `rust/src/age.rs`, and deserves the closest look in a review.
