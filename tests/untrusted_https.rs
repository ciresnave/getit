//! Built without the unit tests' trust hook, so `get` sees only the system's certificates.

use std::sync::Arc;
use tokio_rustls::{rustls, TlsAcceptor};

#[tokio::test]
async fn an_https_server_the_system_does_not_trust_is_refused() {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key.into())
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (socket, _) = listener.accept().await.unwrap();
        let Ok(mut stream) = acceptor.accept(socket).await else {
            return;
        };
        let _ = stream.read(&mut [0; 4096]).await;
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody";
        let _ = stream.write_all(reply).await;
        let _ = stream.shutdown().await;
    });

    let err = getit::get(&format!("https://localhost:{port}/"))
        .await
        .unwrap_err();
    assert!(err.starts_with("Request failed"), "{err}");
    server.await.unwrap();
}
