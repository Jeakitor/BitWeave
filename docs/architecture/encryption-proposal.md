# Proposal: encryption

Status: **accepted** by the owner with all six recommendations, 2026-12-26 (D40). What was built is described in [encryption.md](encryption.md).

## Goal

`bitweave compress --encrypt` protects an archive with a password. Without the password, nobody can read the contents, names, dates or sizes of the files, or change the archive without being noticed.

## What it protects against, and what not

| Situation | Protected? |
|---|---|
| Someone finds or copies the archive (lost USB stick, cloud storage, e-mail) | yes, if the password is good |
| Someone changes the archive | yes: restoring stops with an error |
| Someone guesses a weak password | **no**. Guessing is made slow, but not impossible |
| Someone replaces the archive with an older one made with the same password | **no**, this cannot be seen |
| The size of the archive | **visible**, and with it roughly how much is inside |
| A virus on the computer, or someone watching you type | **no** |
| The original files | **not touched**: they stay on the disk unencrypted |

**A forgotten password cannot be recovered.** There is no back door and no reset.

## Main idea: use the age format

[age](https://c2sp.org/age) is a published format for encrypted files with a precise specification, independent programs in Go and Rust, and 147 public test files. We would use its password mode as it is and invent nothing:

| Part of age | What it does |
|---|---|
| scrypt | turns the password into a key, slowly and with much memory, so that guessing is expensive |
| ChaCha20-Poly1305 | encrypts pieces of 64 KiB and notices any change in them |
| Numbered pieces with a mark on the last one | notices pieces that are swapped, missing or cut off |

An encrypted archive would be an ordinary age file with a BitWeave archive in it. The official `age` program can decrypt it, which gives us an independent check of every step.

Compared with the alternatives:

| | Own format from reviewed parts | **age format** | ZIP or 7z encryption |
|---|---|---|---|
| Who designed the protection | we did | specialists, public since 2019 | others |
| Independent program to check against | none | **`age`, `rage`** | yes |
| Public test files for attacks | none | **147** | not looked into |
| Fits large files and `--only` | yes | **yes**, pieces can be read on their own | would mean another archive format |

The earlier sketch in the [folder proposal](format-v3-proposal.md#encryption-later) (encrypting each block and the list separately) would be the first column. This proposal replaces it.

## How to include it: the main decision

BitWeave's rule so far: only well-known, reviewed packages, nothing home-made. There are two ways to use the age format:

| | A: the finished `age` package | B: small packages plus own code |
|---|---|---|
| Packages in total (today: 25) | **160**, without a password prompt | **49**, with one |
| Our own code | very little | roughly 300 lines: the text header, the numbering of the pieces |
| Ciphers and key derivation | packages | **the same kind of packages** (RustCrypto) |
| Maturity | calls all versions before 1.0 beta; changes often | the ciphers are at 0.x too, but used far more widely |
| Known security problems | one, for plugins, which we would not use; fixed in 2024 | two: `chacha20` (2019) and the password prompt `rpassword` (May 2026), both fixed in the versions we would use |

The counts are entries in `Cargo.lock` for all systems together, so each program contains fewer.

**Recommendation: B**, with these conditions:

1. No own cipher, no own key derivation, no own random numbers. Those come from packages.
2. The 147 official test files run on every push. Files for features we do not have must be refused.
3. In both directions against the official `age` program, on every push.
4. A third check in Python, only in the tests, never for real data.
5. The code stays in one file that can be reviewed alone.

**What speaks against B:** it bends the rule. The method is not ours, but some code around it is, and mistakes in such code can be hard to see. The test files check decrypting thoroughly, but not that random values are really random and never reused. That part is a few lines and needs a careful look by a person. Whoever prefers the strict rule should choose A and accept the many packages. The archives would be the same, so switching later stays possible.

About reviews: NCC Group reviewed the RustCrypto ChaCha20-Poly1305 package in 2020 without significant findings. That was an older version. I found no public security review of the `age` Rust package. **BitWeave itself would be unreviewed**, and the README must say so.

## Changes to the archive format

Writing an age file goes strictly from start to end. BitWeave writes its header last, at the start of the file, because it knows some values only then. Going back is impossible here, and an unencrypted temporary file on the disk would defeat the purpose.

Version 3 has an unused flags field, and version 0.4.0 refuses archives that use it. Two flags would solve this:

| Flag | Meaning |
|---|---|
| 1 | The length of the list and the checksum (44 bytes) are at the end of the archive instead of in the header |
| 2 | The archive holds a single file, which is restored as a file and not as a folder |

Only encrypted archives would use them. Unencrypted archives stay byte for byte as they are. Version 0.4.0 calls an encrypted archive "not a BitWeave archive".

With a single file, its name and date would be stored too, but only in encrypted form.

## Commands

```
bitweave compress --encrypt my-folder backup.bwv      asks for the password twice
bitweave decompress backup.bwv restored               notices the encryption and asks
bitweave inspect backup.bwv                           asks too, since the names are hidden
```

- **The password is never part of the command.** It would stay in the command history and be visible to other programs. While typing, nothing is shown.
- **For scripts:** `--password-file FILE`.
- **An empty password is refused,** and one with fewer than 12 characters gives a warning.
- **Checked as always:** after compressing, the archive is opened again from the disk with the password and restored as a test.
- **Wrong password:** "wrong password, or the archive is damaged". The two cannot be told apart.
- **`--only` works** and decrypts only what it needs.

## Cost

Measured with Python's built-in scrypt on the owner's laptop. The Rust package may differ:

| scrypt setting | Memory | Time per password |
|---|---|---|
| 2^17 | 128 MiB | 0.36 s |
| **2^18** | 256 MiB | 0.69 s |
| 2^19 | 512 MiB | 1.36 s |
| 2^20 | 1024 MiB | 2.84 s |

- **Setting for new archives: 2^18**, as in the official Go program. Compressing derives the key twice, because of the check.
- **Largest setting accepted: 2^20.** An archive can ask for any setting, so without a limit a prepared one could use up all memory.
- **Size:** 16 bytes per 64 KiB, about 0.02 %, plus some 200 bytes.
- **Speed of the encryption itself:** not measured yet. That is part of step 1.

## Python version

Python's standard library has scrypt, but not ChaCha20-Poly1305. The Python version would say clearly that it cannot open encrypted archives. Encrypting with slow, home-written Python code would be exactly what the rule forbids.

## Steps

1. **Encryption alone:** the age part as a separate module, with the official test files, the comparison with `age`, and a speed measurement. No command yet.
2. **Format:** the two flags in Rust and Python, with damaged and forged archives as before.
3. **Command:** `--encrypt`, password prompt, `--password-file`.
4. **Texts:** specification, a plain explanation of what is protected, and a call for reviews.

Released as 0.5.0, described as new and not independently reviewed.

## Risks

- **Mistakes in encryption do not show.** Everything seems to work, and the protection is still weak. This is the reason for the outside test files and programs.
- **Lost passwords mean lost data.** The prompt and the README must say so before the first use.
- **Letters such as ü** can be typed in two forms that look the same, mainly between Macs and other systems. The password then seems wrong. The prompt should recommend plain letters.
- **Ctrl+C at the password prompt** can leave a Linux or Mac terminal without visible typing. This needs its own test.
- **Memory is not wiped reliably.** Someone with access to the running computer could find the password there.
- **An archive for others:** the password has to reach them safely, and not with the archive.

## Not part of this

Key files and public keys, several passwords, changing the password of an existing archive, digital signatures, deleting the original files, hiding the size.

## Decisions

| # | Question | Recommendation |
|---|---|---|
| 1 | Which format? | age, password mode only |
| 2 | Finished `age` package or small packages plus own code? | Small packages (B), with the five conditions |
| 3 | Hide file names too? | Yes, always. `inspect` then needs the password |
| 4 | Short passwords | Warn below 12 characters, refuse only an empty one |
| 5 | Password for scripts | `--password-file`, never in the command itself |
| 6 | Python version | Refuses encrypted archives with a clear message |

## Sources

- [age specification](https://c2sp.org/age) and [test files](https://github.com/C2SP/CCTV/tree/main/age)
- [Official Go program](https://github.com/FiloSottile/age), where the setting 2^18 comes from, and [the Rust package](https://github.com/str4d/rage)
- [NCC Group: review of the RustCrypto packages, 2020](https://www.nccgroup.com/research/public-report-rustcrypto-aesgcm-and-chacha20pluspoly1305-implementation-review/)
- [OWASP: password storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html): at least 2^17 for scrypt, for stored logins
- Known security problems looked up at [osv.dev](https://osv.dev), package counts from `cargo generate-lockfile`, both on 2026-12-26
