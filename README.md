# GetIt! :truck:

Get the contents of a local file or a URL with one call.

```toml
[dependencies]
getit = "0.3"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Needs Rust 1.88 or newer. On Linux, the `ftp` feature (on by default) also needs OpenSSL and its
development files to build.

```rust,no_run
#[tokio::main]
async fn main() -> Result<(), String> {
    let bytes = getit::get("https://www.example.com").await?;
    println!("{}", String::from_utf8_lossy(&bytes));
    Ok(())
}
```

`get(source: &str)` returns `Result<bytes::Bytes, String>` (to name the type, add
`bytes = "1"`). It must run inside a Tokio runtime.
Anything that does not parse as a URL and has no `://` in it, or whose scheme is a single letter
(a Windows drive), is read as a file path; other text that does not parse is an error. A redirect to anything but `http` or `https` is an error.
Relative paths are resolved against the current directory, HTTP redirects are followed,
and a server that sends nothing for 30 seconds is an error. Connecting is limited to 30 seconds for
each address tried; looking up the server name has no limit.
There is no limit on the size of a file or on the time a whole transfer takes (wrap the call
in `tokio::time::timeout` if you need one).

## What you can pass

| Source | Meaning |
| --- | --- |
| `notes.txt`, `dir/file`, `/etc/hosts`, `C:\dir\file` | A local file path |
| `file:///home/user/file.txt` | A local file URL |
| `http://...`, `https://...` | A web request. A 4xx or 5xx status is an error. |
| `ftp://user:password@host:port/file` | An FTP download; the connection must upgrade to TLS, which then carries the file too (needs the `ftp` feature) |

No test covers a successful FTP download over TLS: `getit` trusts only the system's
certificates and takes no other, so a local test server cannot be trusted.

Any other URL scheme is an error. In FTP URLs, write special characters in the user
name, password and path percent-encoded (`@` is `%40`); line breaks are refused. The
port defaults to 21. `ftps://` is treated the same as `ftp://`: the connection starts
in the clear and is upgraded with `AUTH TLS` before the login. For an anonymous login,
write it out: `ftp://anonymous:guest@host/file`.

## FTP servers without TLS

`get` refuses a server that will not upgrade to TLS, before sending the user name or
password. If you accept that they and the file may travel **unencrypted**, say so.
`get_allowing_plaintext_ftp(source: &str)` returns the same type and exists only with the
`ftp` feature. It still tries TLS first, but carries on in plaintext if the
upgrade fails for any reason, **including a failed TLS handshake, which is what a bad certificate causes**. Other sources behave as
they do with `get`.

```rust,no_run
# #[cfg(feature = "ftp")]
# async fn run() -> Result<(), String> {
let bytes = getit::get_allowing_plaintext_ftp("ftp://user:password@host/file.txt").await?;
# Ok(())
# }
```

The `ftp` feature is on by default; turn it off with
`getit = { version = "0.3", default-features = false }`.

## Non-goals

GetIt is not a full HTTP or FTP client. For that, see
[reqwest](https://github.com/seanmonstar/reqwest), [ureq](https://github.com/algesten/ureq)
or [suppaftp](https://github.com/veeso/suppaftp).
