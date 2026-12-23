use bytes::Bytes;
use std::fs;
use std::io::prelude::*;
use std::path::Path;
use url::Url;

pub async fn get(url_str: &str) -> Result<Bytes, String> {
    if let Ok(url) = Url::parse(url_str) {
        match url.scheme() {
            "http" | "https" => get_http(url_str).await,
            #[cfg(feature = "ftp")]
            "ftp" | "ftps" => get_ftp(url_str).await,
            "file" => match url.to_file_path() {
                Ok(path) => get_file(&path).await,
                Err(()) => Err(format!("Not a local file URL: {}", url.path())),
            },
            _ => Err(format!("Unsupported scheme: {}", url.scheme())),
        }
    } else {
        get_file(Path::new(url_str)).await
    }
}

async fn get_file(path: &Path) -> Result<Bytes, String> {
    if !path.exists() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) => return Err(format!("Failed to open file: {}", err)),
    };

    let mut contents = Vec::new();
    match file.read_to_end(&mut contents) {
        Ok(_) => Ok(Bytes::copy_from_slice(&contents)),
        Err(err) => Err(format!("Failed to read file: {}", err)),
    }
}

async fn get_http(url: &str) -> Result<Bytes, String> {
    let response = match reqwest::get(url).await {
        Ok(response) => response,
        Err(err) => return Err(format!("Request failed: {}", err)),
    };
    response
        .bytes()
        .await
        .map_err(|err| format!("Failed to read response: {}", err))
}

#[cfg(feature = "ftp")]
async fn get_ftp(url: &str) -> Result<Bytes, String> {
    let url_parts = Url::parse(url).map_err(|err| format!("Invalid URL: {}", err))?;
    let path = &url_parts.path();

    use suppaftp::native_tls::TlsConnector;
    use suppaftp::{NativeTlsConnector, NativeTlsFtpStream};

    if url_parts.host().is_none() {
        return Err("Invalid FTP URL: missing host".to_string());
    }
    let host;
    if let url::Host::Domain(inner_host) = url_parts.host().unwrap() {
        host = inner_host;
    } else {
        return Err("Invalid FTP URL: missing host".to_string());
    }

    let port;
    if let Some(port_result) = url_parts.port() {
        port = port_result;
    } else {
        port = 21;
    }

    let ftp_stream = NativeTlsFtpStream::connect(format!("{}:{}", host, port))
        .map_err(|err| format!("Failed to connect to FTP server: {}", err))?;

    let tls_connector = NativeTlsConnector::from(TlsConnector::new().unwrap());

    let secured_ftp_stream = ftp_stream.into_secure(tls_connector, host);
    let mut ftp_stream = match secured_ftp_stream {
        Ok(secured_ftp_stream) => secured_ftp_stream,
        Err(err) => {
            println!("Failed to secure FTP connection: {}", err);
            println!("Attempting unsecured connection...");
            NativeTlsFtpStream::connect(format!("{}:{}", host, port))
                .map_err(|err| format!("Failed to connect to FTP server: {}", err))?
        }
    };

    let _ = ftp_stream.login(url_parts.username(), url_parts.password().unwrap_or(""));

    let data = ftp_stream
        .retr_as_buffer(path)
        .map_err(|err| format!("Error retrieving file: {}", err))?;

    if ftp_stream.quit().is_err() {
        Err("Failed to close FTP connection".to_string())
    } else {
        Ok(Bytes::from(data.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    #[tokio::test]
    async fn get_http_test() {
        let url = "http://example.com";
        println!("url: {}", url);
        let result = get(url).await;
        match result {
            Ok(bytes) => assert!(!bytes.is_empty()),
            Err(err) => panic!("Error: {}", err),
        }
    }

    #[tokio::test]
    async fn get_https_test() {
        let url = "https://example.com";
        println!("url: {}", url);
        let result = get(url).await;
        match result {
            Ok(bytes) => assert!(!bytes.is_empty()),
            Err(err) => panic!("Error: {}", err),
        }
    }

    /// A local FTP server good for one download. It refuses `AUTH TLS`, so the
    /// client reconnects without TLS, then logs in and retrieves over passive mode.
    #[cfg(feature = "ftp")]
    fn mock_ftp_server(body: &'static [u8]) -> u16 {
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = control.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in control.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                stream.write_all(b"220 ready\r\n").unwrap();
                let mut data = None;
                while let Some(Ok(line)) = lines.next() {
                    let reply = match line.split(' ').next().unwrap_or("") {
                        "AUTH" => "502 no TLS here".to_string(),
                        "USER" => "331 password please".to_string(),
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
        port
    }

    #[cfg(feature = "ftp")]
    #[tokio::test]
    async fn get_ftp_test() {
        let port = mock_ftp_server(b"hello over ftp");
        let url = format!("ftp://anonymous:guest@localhost:{port}/pub/index.html");
        let result = get(&url).await;
        match result {
            Ok(bytes) => assert_eq!(&bytes[..], b"hello over ftp"),
            Err(err) => panic!("Error: {}", err),
        }
    }

    #[tokio::test]
    async fn get_file_test() {
        let result = get("Cargo.toml").await;
        if result.is_err() {
            panic!("Error: {}", result.err().unwrap());
        }
    }

    #[tokio::test]
    async fn get_file_url_test() {
        let current_directory = env::current_dir().unwrap();
        let path = current_directory.join("Cargo.toml");
        let url = Url::from_file_path(path.as_path()).unwrap();
        let result = get(url.as_ref()).await;
        if result.is_err() {
            panic!("Error: {}", result.err().unwrap());
        }
    }
}
