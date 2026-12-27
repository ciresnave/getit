# Mutation record

## At `c162ef5`

2026-12-26, cargo-mutants 27.1.0, default features. 22 tests (`cargo test -- --list`). 25 mutants:
23 caught, 0 missed, 2 unviable, 0 timeouts (300 s limit). Baseline passed.

## At `f3242f8`

2026-12-25, default features. 22 tests (CI log: 20 unit tests and 2 doc tests). 25 mutants:
23 caught, 0 missed, 2 unviable, 0 timeouts (300 s limit). Baseline passed.

A hand break of the FTP data-connection timeout once hung for about two hours instead of failing.
A hang is not a detection; the test was fixed in `59d34b0` and then failed by name (see
`docs/README-CLAIMS.md`).

## Earlier run

- Commit tested: `1e78505c4747b280a70d852cdc33f6733099f8f7` (default features), 2026-12-24.
- 12 tests (`cargo test -- --list`); 21 mutants listed by cargo-mutants.
- Baseline passed. 21 caught, 0 missed, 0 unviable, 0 timeout.
