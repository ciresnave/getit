//! Get the contents of a local file, or of an `http`, `https`, `ftp` or `ftps` URL.
//!
//! See [`get`].

use bytes::Bytes;
#[cfg(feature = "ftp")]
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

/// How long a server may send nothing before the request is given up.
const STALL_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });

/// How long each attempt to connect to one address may take. The test value is under the
/// two seconds after which Windows refuses a connection that the listener has no room for.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Gets the contents of a file path or a `file`, `http`, `https`, `ftp` or `ftps` URL.
///
/// Anything that does not parse as a URL and has no `://` in it, and anything whose scheme is a
/// single letter (a Windows drive, as in `C:\\dir\\file`), is read as a file path. Other text
/// that does not parse is an error.
///
/// Each wait for the server to send more is given up after 30 seconds. So is each attempt to
/// connect to one of its addresses; looking up the name has no limit.
/// The whole transfer has no time limit.
///
/// An HTTP error status (4xx or 5xx) is an error. FTP connections must upgrade to TLS;
/// see [`get_allowing_plaintext_ftp`] for servers that cannot.
pub async fn get(url_str: &str) -> Result<Bytes, String> {
    dispatch(url_str, false).await
}

/// Like [`get`], but if an FTP server does not accept a TLS upgrade, reconnects and
/// sends the user name, password and file **unencrypted**.
#[cfg(feature = "ftp")]
pub async fn get_allowing_plaintext_ftp(url_str: &str) -> Result<Bytes, String> {
    dispatch(url_str, true).await
}

async fn dispatch(url_str: &str, allow_plaintext: bool) -> Result<Bytes, String> {
    #[cfg(not(feature = "ftp"))]
    let _ = allow_plaintext;

    match Url::parse(url_str) {
        Ok(url) if url.scheme().len() > 1 => match url.scheme() {
            "http" | "https" => get_http(url).await,
            #[cfg(feature = "ftp")]
            "ftp" | "ftps" => blocking(move || get_ftp(&url, allow_plaintext)).await,
            "file" => match url.to_file_path() {
                Ok(path) => get_file(path).await,
                Err(()) => Err(format!("Not a local file URL: {}", url.path())),
            },
            _ => Err(format!("Unsupported scheme: {}", url.scheme())),
        },
        Err(err) if url_str.contains("://") => Err(format!("Invalid URL: {}", err)),
        _ => get_file(Path::new(url_str).to_path_buf()).await,
    }
}

/// Runs blocking I/O off the async worker threads.
async fn blocking<F>(f: F) -> Result<Bytes, String>
where
    F: FnOnce() -> Result<Bytes, String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| format!("Background task failed: {}", err))?
}

async fn get_file(path: PathBuf) -> Result<Bytes, String> {
    blocking(move || {
        if !path.exists() {
            return Err(format!("File does not exist: {}", path.display()));
        }
        std::fs::read(&path)
            .map(Bytes::from)
            .map_err(|err| format!("Failed to read file: {}", err))
    })
    .await
}

async fn get_http(url: Url) -> Result<Bytes, String> {
    let builder = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_TIMEOUT);
    // The test's HTTPS server has a certificate that only the test knows.
    #[cfg(test)]
    let builder = match tests::TEST_ROOT.get() {
        Some(der) => builder.tls_certs_only([reqwest::Certificate::from_der(der).unwrap()]),
        None => builder,
    };
    let client = builder
        .build()
        .map_err(|err| format!("Request failed: {}", err))?;
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|err| format!("Request failed: {}", err))?;
    response
        .bytes()
        .await
        .map_err(|err| format!("Failed to read response: {}", err))
}

/// Percent-decodes part of an FTP URL. A line break would end the FTP command early
/// and start another one, so it is refused.
#[cfg(feature = "ftp")]
fn decode(part: &str) -> Result<String, String> {
    let decoded = percent_encoding::percent_decode_str(part)
        .decode_utf8()
        .map_err(|err| format!("Invalid FTP URL: {}", err))?;
    if decoded.contains(['\r', '\n']) {
        return Err("Invalid FTP URL: line break".to_string());
    }
    Ok(decoded.into_owned())
}

#[cfg(feature = "ftp")]
fn server_address(url: &Url, host: &str) -> String {
    format!("{}:{}", host, url.port().unwrap_or(21))
}

/// Connects with a time limit, and limits how long each read and write may wait.
#[cfg(feature = "ftp")]
fn dial(address: SocketAddr) -> std::io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(STALL_TIMEOUT))?;
    stream.set_write_timeout(Some(STALL_TIMEOUT))?;
    Ok(stream)
}

/// Tries each address the server name resolves to.
#[cfg(feature = "ftp")]
fn dial_server(server: &str) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::other("the name has no address");
    for address in server.to_socket_addrs()? {
        match dial(address) {
            Ok(stream) => return Ok(stream),
            Err(err) => last = err,
        }
    }
    Err(last)
}

#[cfg(feature = "ftp")]
fn get_ftp(url: &Url, allow_plaintext: bool) -> Result<Bytes, String> {
    use suppaftp::native_tls::TlsConnector;
    use suppaftp::{FtpError, NativeTlsConnector, NativeTlsFtpStream};

    // `address` keeps the brackets of an IPv6 host; the TLS name must not have them.
    let address = url
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| "Invalid FTP URL: missing host".to_string())?;
    let name = address.trim_start_matches('[').trim_end_matches(']');
    let server = server_address(url, address);
    let user = decode(url.username())?;
    let password = decode(url.password().unwrap_or(""))?;
    let path = decode(url.path())?;

    let connect = || {
        dial_server(&server)
            .map_err(FtpError::ConnectionError)
            .and_then(NativeTlsFtpStream::connect_with_stream)
            .map(|stream| {
                stream.passive_stream_builder(|address| {
                    dial(address).map_err(FtpError::ConnectionError)
                })
            })
            .map_err(|err| format!("Failed to connect to FTP server: {}", err))
    };
    let tls = TlsConnector::new().map_err(|err| format!("Failed to set up TLS: {}", err))?;
    let mut ftp_stream = match connect()?.into_secure(NativeTlsConnector::from(tls), name) {
        Ok(secured) => secured,
        Err(_) if allow_plaintext => connect()?,
        Err(err) => return Err(format!("Failed to secure FTP connection: {}", err)),
    };

    ftp_stream
        .login(user.as_str(), password.as_str())
        .map_err(|err| format!("Failed to log in: {}", err))?;

    let data = ftp_stream
        .retr_as_buffer(&path)
        .map_err(|err| format!("Error retrieving file: {}", err))?;

    // The file is already here; a server that fails to say goodbye does not lose it.
    let _ = ftp_stream.quit();
    Ok(Bytes::from(data.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "ftp")]
    use std::io::{BufRead, BufReader};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    #[cfg(feature = "ftp")]
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Instant;

    pub(super) static TEST_ROOT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

    /// Serves one fixed HTTP response and returns the server's URL.
    fn http_server(status: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            let reply =
                format!("HTTP/1.1 {status}\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody");
            stream.write_all(reply.as_bytes()).unwrap();
        });
        url
    }

    #[tokio::test]
    async fn http_returns_the_body() {
        let url = http_server("200 OK");
        assert_eq!(&get(&url).await.unwrap()[..], b"body");
    }

    #[tokio::test]
    async fn http_error_status_is_an_error() {
        for status in ["404 Not Found", "500 Internal Server Error"] {
            let url = http_server(status);
            assert!(get(&url).await.unwrap_err().contains(&status[..3]));
        }
    }

    #[tokio::test]
    async fn https_returns_the_body() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_rustls::{rustls, TlsAcceptor};

        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        TEST_ROOT.set(made.cert.der().to_vec()).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
        let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.into())
            .unwrap();
        let acceptor = TlsAcceptor::from(std::sync::Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = acceptor.accept(socket).await.unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).await.unwrap();
            let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody";
            stream.write_all(reply).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let bytes = get(&format!("https://localhost:{port}/")).await.unwrap();
        assert_eq!(&bytes[..], b"body");
    }

    /// A local FTP server with no TLS support. Returns its port and the command
    /// lines it receives.
    #[cfg(feature = "ftp")]
    fn mock_ftp_server(body: &'static [u8]) -> (u16, Arc<Mutex<Vec<String>>>) {
        ftp_server(body, "502 no TLS here")
    }

    /// `auth` answers `AUTH`. After a `234` the server sends bytes that are not TLS.
    #[cfg(feature = "ftp")]
    fn ftp_server(body: &'static [u8], auth: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = control.local_addr().unwrap().port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&commands);
        thread::spawn(move || {
            for stream in control.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                stream.write_all(b"220 ready\r\n").unwrap();
                let mut data = None;
                while let Some(Ok(line)) = lines.next() {
                    seen.lock().unwrap().push(line.clone());
                    let reply = match line.split(' ').next().unwrap_or("") {
                        "AUTH" if auth.starts_with("234") => {
                            let reply = format!("{auth}\r\nnot a TLS record\r\n");
                            stream.write_all(reply.as_bytes()).unwrap();
                            break;
                        }
                        "AUTH" => auth.to_string(),
                        "USER" => "331 password please".to_string(),
                        "PASS" if line.ends_with("wrong") => "530 no".to_string(),
                        "PASS" => "230 logged in".to_string(),
                        "PASV" => {
                            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                            let p = listener.local_addr().unwrap().port();
                            data = Some(listener);
                            format!("227 passive (127,0,0,1,{},{})", p / 256, p % 256)
                        }
                        "RETR" => {
                            stream.write_all(b"150 sending\r\n").unwrap();
                            let (mut socket, _) = data.take().unwrap().accept().unwrap();
                            socket.write_all(body).unwrap();
                            drop(socket);
                            "226 done".to_string()
                        }
                        "QUIT" => "221 bye".to_string(),
                        _ => "200 ok".to_string(),
                    };
                    stream.write_all(format!("{reply}\r\n").as_bytes()).unwrap();
                }
            }
        });
        (port, commands)
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn ftp_without_tls_is_refused_before_the_password_is_sent() {
        let (port, commands) = mock_ftp_server(b"secret");
        for scheme in ["ftp", "ftps"] {
            let err = get(&format!("{scheme}://me:hunter2@localhost:{port}/f"))
                .await
                .unwrap_err();
            assert!(err.starts_with("Failed to secure FTP connection"), "{err}");
        }
        let commands = commands.lock().unwrap();
        assert!(commands.iter().any(|c| c.starts_with("AUTH")));
        assert!(!commands
            .iter()
            .any(|c| c.starts_with("USER") || c.starts_with("PASS")));
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn ftp_plaintext_is_opt_in_and_parts_are_percent_decoded() {
        let (port, commands) = mock_ftp_server(b"hello over ftp");
        let url = format!("ftp://a%40b:p%23w@127.0.0.1:{port}/pub/a%20file");
        let bytes = get_allowing_plaintext_ftp(&url).await.unwrap();
        assert_eq!(&bytes[..], b"hello over ftp");
        let commands = commands.lock().unwrap();
        assert!(
            commands.iter().any(|c| c.starts_with("AUTH")),
            "{commands:?}"
        );
        for expected in ["USER a@b", "PASS p#w", "RETR /pub/a file"] {
            assert!(commands.iter().any(|c| c == expected), "{commands:?}");
        }
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn ftp_line_break_in_a_url_is_refused() {
        let (port, commands) = mock_ftp_server(b"x");
        let url = format!("ftp://u:p@localhost:{port}/a%0D%0ADELE%20b");
        let err = get_allowing_plaintext_ftp(&url).await.unwrap_err();
        assert_eq!(err, "Invalid FTP URL: line break");
        assert!(commands.lock().unwrap().is_empty());
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn ftp_failed_login_is_an_error() {
        let (port, _) = mock_ftp_server(b"x");
        let url = format!("ftp://u:wrong@localhost:{port}/f");
        let err = get_allowing_plaintext_ftp(&url).await.unwrap_err();
        assert!(err.starts_with("Failed to log in"), "{err}");
    }

    #[tokio::test]
    async fn a_url_that_does_not_parse_is_not_repeated() {
        let err = get("ftp://user:hunter2-fake@127.0.0.1:99999/f")
            .await
            .unwrap_err();
        assert!(err.starts_with("Invalid URL"), "{err}");
        assert!(!err.contains("hunter2-fake"), "{err}");
    }

    #[tokio::test]
    async fn a_one_letter_scheme_is_a_path() {
        let err = get("z:no-such-file").await.unwrap_err();
        assert_eq!(err, "File does not exist: z:no-such-file");
    }

    #[tokio::test]
    async fn a_redirect_to_ftp_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            let reply = "HTTP/1.1 302 Found\r\nLocation: ftp://127.0.0.1:1/f\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let err = get(&url).await.unwrap_err();
        assert!(err.starts_with("Request failed"), "{err}");
    }

    #[tokio::test]
    async fn http_redirects_are_followed() {
        let target = http_server("200 OK");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(reply.as_bytes()).unwrap();
        });
        assert_eq!(&get(&url).await.unwrap()[..], b"body");
    }

    #[test]
    fn get_outside_a_tokio_runtime_panics() {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut future = Box::pin(get("Cargo.toml"));
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::future::Future::poll(future.as_mut(), &mut context).is_ready()
        }));
        assert!(polled.is_err());
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn the_plaintext_variant_reads_other_sources_like_get() {
        assert_eq!(
            get_allowing_plaintext_ftp("Cargo.toml").await,
            get("Cargo.toml").await
        );
    }

    #[cfg(not(feature = "ftp"))]
    #[tokio::test]
    async fn ftp_needs_the_ftp_feature() {
        let err = get("ftp://u:p@localhost/f").await.unwrap_err();
        assert_eq!(err, "Unsupported scheme: ftp");
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn ftp_failed_tls_handshake_is_refused_unless_plaintext_is_allowed() {
        let (port, commands) = ftp_server(b"after all", "234 go ahead");
        let url = format!("ftp://u:p@localhost:{port}/f");
        let err = get(&url).await.unwrap_err();
        assert!(err.starts_with("Failed to secure FTP connection"), "{err}");
        assert!(!commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("PASS")));

        let bytes = get_allowing_plaintext_ftp(&url).await.unwrap();
        assert_eq!(&bytes[..], b"after all");
    }

    #[cfg(feature = "ftp")]
    #[test]
    fn ftp_port_defaults_to_21() {
        let server = |url| server_address(&Url::parse(url).unwrap(), "host");
        assert_eq!(server("ftp://host/f"), "host:21");
        assert_eq!(server("ftps://host/f"), "host:21");
        assert_eq!(server("ftp://host:2121/f"), "host:2121");
    }

    #[tokio::test]
    async fn a_slow_big_http_reply_is_read_whole() {
        const SIZE: usize = 20 * 1024 * 1024;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            // Each pause is under the stall timeout; together they are over it.
            let pause = STALL_TIMEOUT * 2 / 3;
            thread::sleep(pause);
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&vec![7; SIZE / 2]).unwrap();
            thread::sleep(pause);
            stream.write_all(&vec![7; SIZE - SIZE / 2]).unwrap();
        });
        assert_eq!(get(&url).await.unwrap().len(), SIZE);
    }

    #[tokio::test]
    async fn get_file_test() {
        let bytes = get("Cargo.toml").await.unwrap();
        assert_eq!(&bytes[..], std::fs::read("Cargo.toml").unwrap());
    }

    #[tokio::test]
    async fn absolute_path_and_file_url_are_read() {
        let path = std::env::current_dir().unwrap().join("Cargo.toml");
        let url = Url::from_file_path(&path).unwrap();
        let by_path = get(path.to_str().unwrap()).await.unwrap();
        assert_eq!(by_path, get(url.as_ref()).await.unwrap());
    }

    #[tokio::test]
    async fn missing_file_and_unknown_scheme_are_errors() {
        let missing = get("no/such/file").await.unwrap_err();
        assert!(missing.starts_with("File does not exist"), "{missing}");
        let scheme = get("gopher://example.com/").await.unwrap_err();
        assert_eq!(scheme, "Unsupported scheme: gopher");
    }

    /// Accepts connections, sends `greeting` to each and then stays silent. It hangs up
    /// after a while, so that a missing timeout fails a test instead of hanging it.
    fn silent_server(greeting: &'static [u8]) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                thread::spawn(move || {
                    // An HTTP client treats a reply that arrives before its request as an
                    // error, so read the request first. An FTP server speaks first.
                    if greeting.starts_with(b"HTTP") {
                        let _ = std::io::Read::read(&mut stream, &mut [0; 1024]);
                    }
                    stream.write_all(greeting).unwrap();
                    thread::sleep(STALL_TIMEOUT * 5);
                });
            }
        });
        port
    }

    /// Whether the request was given up on before the silent server hung up.
    fn gave_up(start: Instant) -> bool {
        start.elapsed() < STALL_TIMEOUT * 4
    }

    /// A listener that never accepts, with its queue of waiting connections filled, so
    /// that the next attempt to connect to it gets no answer.
    fn unanswering_server() -> (TcpListener, Vec<std::net::TcpStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut waiting = Vec::new();
        while let Ok(stream) =
            std::net::TcpStream::connect_timeout(&address, Duration::from_millis(300))
        {
            waiting.push(stream);
            assert!(waiting.len() < 10_000, "the queue never filled");
        }
        (listener, waiting)
    }

    /// Whether connecting was given up on at the limit: not at once, and before the
    /// operating system would have given up by itself.
    fn gave_up_connecting(start: Instant) -> bool {
        let waited = start.elapsed();
        waited > CONNECT_TIMEOUT * 9 / 10 && waited < CONNECT_TIMEOUT * 17 / 10
    }

    #[tokio::test]
    async fn an_unanswered_http_connection_is_given_up_on() {
        let (listener, _waiting) = unanswering_server();
        let port = listener.local_addr().unwrap().port();
        let start = Instant::now();
        let err = get(&format!("http://127.0.0.1:{port}/")).await.unwrap_err();
        assert!(err.starts_with("Request failed"), "{err}");
        assert!(gave_up_connecting(start), "{:?}", start.elapsed());
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn an_unanswered_ftp_connection_is_given_up_on() {
        let (listener, _waiting) = unanswering_server();
        let port = listener.local_addr().unwrap().port();
        let start = Instant::now();
        let err = get(&format!("ftp://127.0.0.1:{port}/f")).await.unwrap_err();
        assert!(err.starts_with("Failed to connect"), "{err}");
        assert!(gave_up_connecting(start), "{:?}", start.elapsed());
    }

    #[tokio::test]
    async fn a_silent_http_server_is_given_up_on() {
        let port = silent_server(b"");
        let start = Instant::now();
        let err = get(&format!("http://127.0.0.1:{port}/")).await.unwrap_err();
        assert!(err.starts_with("Request failed"), "{err}");
        assert!(gave_up(start));
    }

    #[tokio::test]
    async fn an_http_reply_that_stalls_is_given_up_on() {
        let port = silent_server(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhalf");
        let start = Instant::now();
        let err = get(&format!("http://127.0.0.1:{port}/")).await.unwrap_err();
        assert!(err.starts_with("Failed to read response"), "{err}");
        assert!(gave_up(start));
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn a_silent_ftp_server_is_given_up_on() {
        let port = silent_server(b"");
        let start = Instant::now();
        let err = get(&format!("ftp://127.0.0.1:{port}/f")).await.unwrap_err();
        assert!(err.starts_with("Failed to connect"), "{err}");
        assert!(gave_up(start));
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn a_silent_ftp_data_connection_is_given_up_on() {
        let data = silent_server(b"");
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = control.local_addr().unwrap().port();
        thread::spawn(move || {
            // The first connection is refused TLS; the second is the plaintext retry.
            for stream in control.incoming() {
                let mut stream = stream.unwrap();
                // Hang up in the end, so that a client with no timeout fails the test
                // instead of waiting for ever.
                stream.set_read_timeout(Some(STALL_TIMEOUT * 5)).unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                stream.write_all(b"220 ready\r\n").unwrap();
                while let Some(Ok(line)) = lines.next() {
                    let reply = match line.split(' ').next().unwrap_or("") {
                        "AUTH" => "502 no".to_string(),
                        "USER" => "230 in".to_string(),
                        "PASV" => {
                            format!("227 passive (127,0,0,1,{},{})", data / 256, data % 256)
                        }
                        "RETR" => "150 sending".to_string(),
                        _ => "200 ok".to_string(),
                    };
                    stream.write_all(format!("{reply}\r\n").as_bytes()).unwrap();
                }
            }
        });
        let url = format!("ftp://u:p@127.0.0.1:{port}/f");
        let start = Instant::now();
        let err = get_allowing_plaintext_ftp(&url).await.unwrap_err();
        assert!(err.starts_with("Error retrieving file"), "{err}");
        assert!(gave_up(start));
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn an_anonymous_login_written_out_is_sent_as_written() {
        let (port, commands) = mock_ftp_server(b"public");
        let url = format!("ftp://anonymous:guest@localhost:{port}/f");
        let bytes = get_allowing_plaintext_ftp(&url).await.unwrap();
        assert_eq!(&bytes[..], b"public");
        let commands = commands.lock().unwrap();
        for expected in ["USER anonymous", "PASS guest"] {
            assert!(commands.iter().any(|c| c == expected), "{commands:?}");
        }
    }

    /// Answers `AUTH` with `234`, speaks TLS with a certificate no system trusts and
    /// reports whether the client went on to send anything over it. (A finished
    /// handshake says nothing: some TLS libraries check the certificate after it.)
    #[cfg(feature = "ftp")]
    fn ftp_server_with_a_bad_certificate() -> (u16, std::sync::mpsc::Receiver<bool>) {
        use tokio_rustls::rustls;

        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.into())
            .unwrap();
        let config = Arc::new(config);
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = control.local_addr().unwrap().port();
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut stream = control.accept().unwrap().0;
            stream.set_read_timeout(Some(STALL_TIMEOUT)).unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            stream.write_all(b"220 ready\r\n").unwrap();
            assert!(lines.next().unwrap().unwrap().starts_with("AUTH"));
            stream.write_all(b"234 go ahead\r\n").unwrap();
            let mut tls = rustls::ServerConnection::new(config).unwrap();
            while tls.is_handshaking() {
                if tls.complete_io(&mut stream).is_err() {
                    break;
                }
            }
            let mut secured = rustls::Stream::new(&mut tls, &mut stream);
            let sent = matches!(secured.read(&mut [0; 64]), Ok(length) if length > 0);
            sender.send(sent).unwrap();
            drop(stream);
            // The plaintext retry: a new connection, with no `AUTH`.
            let Ok((mut stream, _)) = control.accept() else {
                return;
            };
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            stream.write_all(b"220 ready\r\n").unwrap();
            while let Some(Ok(line)) = lines.next() {
                let reply = match line.split(' ').next().unwrap_or("") {
                    "USER" => "230 in",
                    _ => "530 enough",
                };
                stream.write_all(format!("{reply}\r\n").as_bytes()).unwrap();
            }
        });
        (port, receiver)
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn a_bad_ftp_certificate_is_refused() {
        let (port, trusted) = ftp_server_with_a_bad_certificate();
        let err = get(&format!("ftp://u:p@localhost:{port}/f"))
            .await
            .unwrap_err();
        assert!(err.starts_with("Failed to secure FTP connection"), "{err}");
        assert!(!trusted.recv().unwrap(), "the certificate was accepted");
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn a_bad_ftp_certificate_is_what_the_plaintext_variant_gets_past() {
        let (port, trusted) = ftp_server_with_a_bad_certificate();
        let err = get_allowing_plaintext_ftp(&format!("ftp://u:p@localhost:{port}/f"))
            .await
            .unwrap_err();
        // It got as far as fetching, in plaintext, where this server gives up.
        assert!(err.starts_with("Error retrieving file"), "{err}");
        assert!(!trusted.recv().unwrap(), "the certificate was accepted");
    }
}
