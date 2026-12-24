# README claims and tests

Audit of 2026-12-24: each run-time sentence in `README.md` needs a test that fails if it is false.

- Claims audited: 22; 10 had no test.
- Sentences removed or folded away as unpinnable: 0.
- Claims now: 22; tested 21; untested 1.

Untested:

- A successful download over TLS: the loopback server has no certificate the system trusts, and `getit` takes no custom one.

Known-bad check (behaviour broken, test fails): default FTP port, TLS-handshake refusal and plaintext fallback, slow big reply.
The other tests were not checked that way.
