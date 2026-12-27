# Fresh-eyes trial of the README

Each reader is a new agent given only `README.md`, 2026-12-24.

| Reader | Model | Guesses |
| --- | --- | --- |
| 1 | Sonnet | guesses not counted; fixed |
| 2 | Haiku | 3; fixed |
| 3 | Haiku | 3; fixed |
| narrow check (not a clean trial) | Haiku | fixes answered |
| after rewording | Sonnet | 0 at `78a2653` |

2026-12-27, one Sonnet reader at `50a94dd`, asked for a program that fetches a path or URL and never
sends anything unencrypted over FTP. It compiled and ran correctly on Windows. Added for what it had to
guess: the minimum Rust version, OpenSSL on Linux, and that TLS also carries the file (read from
`suppaftp`, which sends `PROT P`; no test downloads over TLS).
