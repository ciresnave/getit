# getit roadmap

Unblocked rows, most important first.

1. FTP: a failed TLS upgrade falls back to plaintext and sends the password. Make that opt-in (breaking).
2. README examples call `get(..).unwrap()` with no `.await` and print `Bytes` with `{}`; make them compile as doctests.
3. A bare Windows path (`C:\dir\file`) parses as a URL with scheme `c` and is refused.
4. FTP: an IP-address host is refused ("missing host"); the path is not percent-decoded; nor are user and password.
5. HTTP: an error status (404, 500) returns the error page as success.
6. `get_ftp` and `get_file` block the async runtime.
7. The HTTP and HTTPS tests depend on example.com; serve them locally.
