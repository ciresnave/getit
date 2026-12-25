# README claims and tests

Audit of 2026-12-24: each run-time sentence in `README.md` needs a test that fails if it is false.

- Claims audited: 22; 10 had no test.
- Sentences removed or folded away as unpinnable: 0.
- Claims now: 22; tested 21; untested 1.
- After ROADMAP row 2 (stall timeouts): 25 claims (the connect limit counted on its own); tested 23; untested 2.

Untested:

- The limit on connecting: every stall test accepts the connection first, so removing a connect timeout passes the tests.
- Trust in the system's certificates: `https_returns_the_body` downloads over TLS from a local server, but trusts its certificate through a test-only hook.

## Known-bad check of the new tests

One hand break at a time (not cargo-mutants): did the named test fail?

| Test | Failed | Break |
| --- | --- | --- |
| `http_redirects_are_followed` | yes | no redirects |
| `get_outside_a_tokio_runtime_panics` | yes | file read on the async thread |
| `the_plaintext_variant_reads_other_sources_like_get` | yes | plaintext variant reads another source |
| `ftp_needs_the_ftp_feature` | yes | other unsupported-scheme text (no ftp) |
| `ftp_failed_tls_handshake_is_refused_unless_plaintext_is_allowed` | yes | plaintext variant reads another source |
| `ftp_port_defaults_to_21` | yes | default port 2121 |
| `a_slow_big_http_reply_is_read_whole` | yes | 1 s HTTP timeout |
| `a_silent_http_server_is_given_up_on` | yes | no HTTP read timeout |
| `an_http_reply_that_stalls_is_given_up_on` | yes | no HTTP read timeout |
| `a_silent_ftp_server_is_given_up_on` | yes | no FTP read timeout |
| `a_silent_ftp_data_connection_is_given_up_on` | yes | no FTP data-connection read timeout |

The first run of the last break never ended: the fake server did not hang up, so the test waited about two hours.
A hang is not a detection. The server now hangs up after five timeouts (`59d34b0`), and the test fails by name at that commit.
