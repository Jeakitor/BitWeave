# BitWeave compared with ZIP and gzip — 2026-12-24

Run it yourself: `py -m bench.make_dataset`, then `py -m bench.compare` (about 20 s). Method: [methodology.md](methodology.md), section 9.

## Result

On these 13 files, BitWeave's archives take the same total space as gzip's. gzip and ZIP are far faster.

- **Size, default settings (256 KiB blocks):** the total is within 0.1 % of the `gzip` program, at both its default and its best level.
- **Where BitWeave is smaller** than either `gzip` level: `python-docs.txt` (10.5 %), the two source files (about 3 %) and the CSV table (2 %). gzip only looks back 32 KiB for repeats, while BitWeave looks through the whole block, which probably explains part of this.
- **Where it is larger** than the better `gzip` level: the mixed file (4.5 %), the two program files (3 to 4 %), the PNG (1 %) and the small text file (0.6 %). On the two very repetitive files gzip's files are 3 to 4 times smaller, though all of them are tiny.
- **Speed:** Python's gzip at level 6 compresses about 45 times as fast and decompresses about 44 times as fast. It is compiled C code and BitWeave is pure Python, so this compares the tools, not the algorithms.

These results include the better match search and the larger default block size of D34. Before that change, the default archives were 4.8 % larger than those of `gzip`.

## Archive size in bytes

| File | n | BitWeave 64 KiB | BitWeave 256 KiB | gzip -6 | gzip -9 | ZIP -6 | ZIP -9 | GNU gzip -6 | GNU gzip -9 |
|---|---|---|---|---|---|---|---|---|---|
| pyexpat-library.bin | 215264 | 104246 | 102453 | 103250 | 99040 | 103338 | 99128 | 99023 | 98697 |
| python-executable.bin | 105696 | 56102 | 55661 | 55196 | 54469 | 55284 | 54557 | 54268 | 54105 |
| idle_256.png | 31216 | 31185 | 31185 | 30939 | 30882 | 31027 | 30970 | 30868 | 30868 |
| empty.bin | 0 | 53 | 53 | 20 | 20 | 108 | 108 | 20 | 20 |
| mixed.bin | 262143 | 112777 | 117479 | 113678 | 111339 | 113766 | 111427 | 112401 | 112492 |
| random.bin | 262144 | 262217 | 262202 | 262244 | 262242 | 262332 | 262330 | 262202 | 262202 |
| phrase.txt | 262144 | 2593 | 2301 | 841 | 840 | 929 | 928 | 840 | 840 |
| zeros.bin | 262144 | 1397 | 1243 | 289 | 289 | 377 | 377 | 289 | 289 |
| pydecimal.py | 239629 | 52768 | 48031 | 50332 | 49883 | 50420 | 49971 | 50255 | 49677 |
| typing.py | 143142 | 37823 | 34918 | 36537 | 36156 | 36625 | 36244 | 36358 | 36078 |
| readings.csv | 262144 | 64422 | 63935 | 71552 | 65959 | 71640 | 66047 | 65275 | 66029 |
| idle-news.txt | 60799 | 22477 | 22477 | 22544 | 22347 | 22632 | 22435 | 22380 | 22338 |
| python-docs.txt | 262144 | 81252 | 69367 | 78517 | 77659 | 78605 | 77747 | 77767 | 77526 |

"gzip" and "ZIP" are Python's own versions. "GNU gzip" is the separate `gzip` 1.15 program, checked for size only.

## Totals, without the empty file

| Tool | Total size | Ratio | Compress MB/s | Decompress MB/s |
|---|---|---|---|---|
| BitWeave 64 KiB | 829259 | 2.856 | 1.9 | 18.5 |
| BitWeave 256 KiB (default) | 811252 | 2.920 | 1.6 | 19.6 |
| BitWeave before D34, 64 KiB | 850847 | 2.784 | 2.7 | 16.7 |
| gzip -6 | 825919 | 2.868 | 72.5 | 859.7 |
| gzip -9 | 811105 | 2.920 | 38.9 | 785.3 |
| ZIP -6 | 826975 | 2.864 | 65.2 | 728.9 |
| ZIP -9 | 812161 | 2.916 | 40.9 | 700.5 |
| GNU gzip -6 | 811926 | 2.917 | not measured | not measured |
| GNU gzip -9 | 811141 | 2.920 | not measured | not measured |

Windows 11, Python 3.15.2, median of 5 runs, one machine. The "before D34" row comes from an earlier run on the same day. BitWeave's times include computing or checking a SHA-256 value. gzip and ZIP use the simpler CRC-32.

## Limits

- Small dataset (13 files, none above 256 KiB) from one computer. Larger files or a standard corpus may give a different picture.
- This Python uses zlib-ng, a fast variant of zlib. Other Python builds give slightly different sizes and speeds.
- 7-Zip was not tested.
