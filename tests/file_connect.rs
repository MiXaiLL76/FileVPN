use std::io;
use std::path::PathBuf;
use std::time::Duration;

use filevpn::{Storage, protocol::ClientId, tunnel};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use uuid::Uuid;

struct TestDirectory(PathBuf);

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn connect_via_files_checks_target_and_preserves_half_close() -> io::Result<()> {
    timeout(Duration::from_secs(10), async {
        let directory = TestDirectory(std::env::temp_dir().join(Uuid::new_v4().to_string()));
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = target_listener.local_addr()?;
        let proxy_listener = TcpListener::bind("127.0.0.1:0").await?;
        let proxy = proxy_listener.local_addr()?;
        let client_id = ClientId(Uuid::new_v4());

        let server = async { tunnel::server(&directory.0, client_id, target).await };
        let client = async { tunnel::client(&directory.0, proxy_listener, client_id).await };
        let echo = async {
            let (mut socket, _) = target_listener.accept().await?;
            let mut input = Vec::new();
            // The target responds only after the proxy forwards the client's write shutdown.
            socket.read_to_end(&mut input).await?;
            socket.write_all(&input).await?;
            socket.shutdown().await
        };
        let app = async {
            let mut denied = TcpStream::connect(proxy).await?;
            denied
                .write_all(b"CONNECT 127.0.0.1:0 HTTP/1.1\r\n\r\n")
                .await?;
            let mut rejection = String::new();
            denied.read_to_string(&mut rejection).await?;
            assert_eq!(rejection, "HTTP/1.1 502 Bad Gateway\r\n\r\n");

            let mut socket = TcpStream::connect(proxy).await?;
            let payload = vec![0xA5; 48 * 1024];
            let mut first_write =
                format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").into_bytes();
            first_write.extend_from_slice(&payload[..32]);
            socket.write_all(&first_write).await?;
            let mut response = [0; 39];
            socket.read_exact(&mut response).await?;
            assert_eq!(
                &response[..],
                b"HTTP/1.1 200 Connection Established\r\n\r\n"
            );

            socket.write_all(&payload[32..]).await?;
            socket.shutdown().await?;
            let mut echoed = Vec::new();
            socket.read_to_end(&mut echoed).await?;
            assert_eq!(echoed, payload);
            Ok(())
        };

        tokio::select! {
            result = server => result,
            result = client => result,
            result = async { tokio::try_join!(echo, app).map(|_| ()) } => result,
        }
    })
    .await?
}

#[tokio::test]
async fn fixed_tcp_forward_relays_raw_bytes_and_preserves_half_close() -> io::Result<()> {
    timeout(Duration::from_secs(10), async {
        let directory = TestDirectory(std::env::temp_dir().join(Uuid::new_v4().to_string()));
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = target_listener.local_addr()?;
        let http = TcpListener::bind("127.0.0.1:0").await?;
        let forward = TcpListener::bind("127.0.0.1:0").await?;
        let address = forward.local_addr()?;
        let client_id = ClientId(Uuid::new_v4());

        let clients = [client_id];
        let server = tunnel::serve_storage_with_policy(Storage::file(&directory.0), &clients, None);
        let client = tunnel::proxy_storage_with_forward(
            Storage::file(&directory.0),
            http,
            None,
            Some((forward, target)),
            client_id,
            vec!["*.ai.example.com".parse().unwrap()],
        );
        let exchange = async {
            let echo = async {
                let (mut socket, _) = target_listener.accept().await?;
                let mut data = Vec::new();
                socket.read_to_end(&mut data).await?;
                socket.write_all(&data).await?;
                socket.shutdown().await
            };
            let app = async {
                let mut socket = TcpStream::connect(address).await?;
                socket.write_all(b"raw TCP payload").await?;
                socket.shutdown().await?;
                let mut response = Vec::new();
                socket.read_to_end(&mut response).await?;
                assert_eq!(response, b"raw TCP payload");
                Ok(())
            };
            tokio::try_join!(echo, app).map(|_| ())
        };
        tokio::select! {
            result = server => result,
            result = client => result,
            result = exchange => result,
        }
    })
    .await?
}

#[tokio::test]
async fn split_routing_works_for_http_and_socks_without_direct_fallback() -> io::Result<()> {
    timeout(Duration::from_secs(10), async {
        let directory = TestDirectory(std::env::temp_dir().join(Uuid::new_v4().to_string()));
        let target_listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = target_listener.local_addr()?;
        let direct_listener = TcpListener::bind("127.0.0.1:0").await?;
        let direct_target = direct_listener.local_addr()?;
        let http = TcpListener::bind("127.0.0.1:0").await?;
        let http_address = http.local_addr()?;
        let socks = TcpListener::bind("127.0.0.1:0").await?;
        let socks_address = socks.local_addr()?;
        let client_id = ClientId(Uuid::new_v4());
        let server = tunnel::server(&directory.0, client_id, target);
        let client = tunnel::client_with_routes(
            &directory.0,
            http,
            Some(socks),
            client_id,
            vec!["localhost".parse().unwrap()],
        );

        let direct = async {
            let (mut socket, _) = direct_listener.accept().await?;
            let mut first = [0];
            socket.read_exact(&mut first).await?;
            assert_eq!(first, *b"D");
            socket.write_all(&first).await?;
            Ok::<_, io::Error>(())
        };
        let tunneled = async {
            let (mut socket, _) = target_listener.accept().await?;
            let mut first = [0];
            socket.read_exact(&mut first).await?;
            assert_eq!(first, *b"T");
            socket.write_all(&first).await?;
            Ok::<_, io::Error>(())
        };
        let app = async {
            let mut rejected = TcpStream::connect(http_address).await?;
            rejected
                .write_all(
                    format!(
                        "CONNECT localhost:{} HTTP/1.1\r\n\r\n",
                        direct_target.port()
                    )
                    .as_bytes(),
                )
                .await?;
            let mut response = String::new();
            rejected.read_to_string(&mut response).await?;
            assert_eq!(response, "HTTP/1.1 502 Bad Gateway\r\n\r\n");

            let mut direct = TcpStream::connect(http_address).await?;
            direct
                .write_all(format!("CONNECT {direct_target} HTTP/1.1\r\n\r\nD").as_bytes())
                .await?;
            let mut response = Vec::new();
            direct.read_to_end(&mut response).await?;
            assert_eq!(response, b"HTTP/1.1 200 Connection Established\r\n\r\nD");

            let mut via_socks = TcpStream::connect(socks_address).await?;
            via_socks.write_all(&[5, 1, 0]).await?;
            let mut method = [0; 2];
            via_socks.read_exact(&mut method).await?;
            assert_eq!(method, [5, 0]);
            via_socks
                .write_all(b"\x05\x01\x00\x03\x09localhost")
                .await?;
            via_socks.write_u16(target.port()).await?;
            let mut reply = [0; 10];
            via_socks.read_exact(&mut reply).await?;
            assert_eq!(&reply[..4], &[5, 0, 0, 1]);
            via_socks.write_all(b"T").await?;
            via_socks.shutdown().await?;
            let mut response = Vec::new();
            via_socks.read_to_end(&mut response).await?;
            assert_eq!(response, b"T");
            Ok(())
        };

        tokio::select! {
            result = server => result,
            result = client => result,
            result = async { tokio::try_join!(direct, tunneled, app).map(|_| ()) } => result,
        }
    })
    .await?
}

#[tokio::test]
async fn concurrent_clients_keep_two_streams_isolated() -> io::Result<()> {
    for count in [3, 5, 10] {
        timeout(Duration::from_secs(10), check_clients(count)).await??;
    }
    Ok(())
}

async fn check_clients(count: usize) -> io::Result<()> {
    use std::sync::Arc;
    use tokio::sync::Barrier;
    use tokio::task::JoinSet;

    let directory = TestDirectory(std::env::temp_dir().join(Uuid::new_v4().to_string()));
    let echo = TcpListener::bind("127.0.0.1:0").await?;
    let target = echo.local_addr()?;
    let ids: Vec<_> = (0..count).map(|_| ClientId(Uuid::new_v4())).collect();

    let mut fixtures = JoinSet::new();
    let root = directory.0.clone();
    let server_ids = ids.clone();
    fixtures.spawn(async move { tunnel::server_with_clients(&root, &server_ids, &[target]).await });
    fixtures.spawn(async move {
        let mut echoes = JoinSet::new();
        loop {
            tokio::select! {
                connection = echo.accept() => {
                    let (mut socket, _) = connection?;
                    echoes.spawn(async move {
                        let mut data = Vec::new();
                        socket.read_to_end(&mut data).await?;
                        socket.write_all(&data).await?;
                        socket.shutdown().await
                    });
                }
                result = echoes.join_next(), if !echoes.is_empty() => {
                    if let Some(result) = result {
                        result.map_err(io::Error::other)??;
                    }
                }
            }
        }
    });

    let mut addresses = Vec::new();
    let mut handles = Vec::new();
    for id in ids {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        addresses.push(listener.local_addr()?);
        let root = directory.0.clone();
        handles.push(fixtures.spawn(async move { tunnel::client(&root, listener, id).await }));
    }
    let unregistered = TcpListener::bind("127.0.0.1:0").await?;
    let unregistered_address = unregistered.local_addr()?;
    let root = directory.0.clone();
    fixtures
        .spawn(async move { tunnel::client(&root, unregistered, ClientId(Uuid::new_v4())).await });
    let application = async {
        let barrier = Arc::new(Barrier::new(count * 2));
        let mut application_streams = JoinSet::new();
        for (index, proxy) in addresses.iter().copied().enumerate() {
            for stream in 0..2 {
                let barrier = Arc::clone(&barrier);
                application_streams.spawn(async move {
                    let socket = open_connect(proxy, target).await?;
                    // Every stream must open before any echo is allowed to finish.
                    barrier.wait().await;
                    let payload = vec![(index * 2 + stream) as u8; 20 * 1024 + index + stream];
                    check_echo(socket, &payload).await
                });
            }
        }
        let mut denied = TcpStream::connect(unregistered_address).await?;
        denied
            .write_all(format!("CONNECT {target} HTTP/1.1\r\n\r\n").as_bytes())
            .await?;
        let mut response = Vec::new();
        denied.read_to_end(&mut response).await?;
        assert_eq!(response, b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
        while let Some(result) = application_streams.join_next().await {
            result.map_err(io::Error::other)??;
        }
        while tokio::fs::read_dir(&directory.0)
            .await?
            .next_entry()
            .await?
            .is_some()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let abandoned = open_connect(addresses[0], target).await?;
        handles[0].abort();
        let healthy = open_connect(addresses[1], target).await?;
        check_echo(healthy, b"client remains connected").await?;
        drop(abandoned);
        Ok(())
    };

    tokio::pin!(application);
    loop {
        tokio::select! {
            result = &mut application => return result,
            result = fixtures.join_next() => match result {
                Some(Ok(Err(error))) => return Err(error),
                Some(Err(error)) if error.is_cancelled() => {}
                Some(Err(error)) => return Err(io::Error::other(error)),
                _ => return Err(io::Error::other("test fixture stopped unexpectedly")),
            },
        }
    }
}

async fn open_connect(
    proxy: std::net::SocketAddr,
    target: std::net::SocketAddr,
) -> io::Result<TcpStream> {
    let mut socket = TcpStream::connect(proxy).await?;
    socket
        .write_all(format!("CONNECT {target} HTTP/1.1\r\n\r\n").as_bytes())
        .await?;
    let mut response = [0; 39];
    socket.read_exact(&mut response).await?;
    assert_eq!(&response, b"HTTP/1.1 200 Connection Established\r\n\r\n");
    Ok(socket)
}

async fn check_echo(mut socket: TcpStream, payload: &[u8]) -> io::Result<()> {
    socket.write_all(payload).await?;
    socket.shutdown().await?;
    let mut response = Vec::new();
    socket.read_to_end(&mut response).await?;
    assert_eq!(response, payload);
    Ok(())
}

#[tokio::test]
async fn absolute_form_http_forwards_get_and_post_over_the_shared_folder() -> io::Result<()> {
    timeout(Duration::from_secs(10), async {
        let directory = TestDirectory(std::env::temp_dir().join(Uuid::new_v4().to_string()));
        let origin = TcpListener::bind("127.0.0.1:0").await?;
        let target = origin.local_addr()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let proxy = listener.local_addr()?;
        let client_id = ClientId(Uuid::new_v4());
        let server = tunnel::server(&directory.0, client_id, target);
        let client = tunnel::client(&directory.0, listener, client_id);

        let origin = async {
            for (method, body) in [("GET", ""), ("POST", "ocsp")] {
                let (mut socket, _) = origin.accept().await?;
                let mut request = String::new();
                socket.read_to_string(&mut request).await?;
                assert!(request.starts_with(&format!(
                    "{method} /pki?issuer=1 HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\n"
                )));
                assert!(!request.contains("Proxy-Authorization"));
                assert!(!request.contains("unexpected.example"));
                assert_eq!(request.split_once("\r\n\r\n").unwrap().1, body);
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\npki").await?;
                socket.shutdown().await?;
            }
            Ok(())
        };
        let app = async {
            for (method, body) in [("GET", ""), ("POST", "ocsp")] {
                let mut socket = TcpStream::connect(proxy).await?;
                socket.write_all(format!(
                    "{method} http://{target}/pki?issuer=1 HTTP/1.1\r\nHost: unexpected.example\r\nProxy-Authorization: Basic test\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ).as_bytes()).await?;
                let mut response = String::new();
                socket.read_to_string(&mut response).await?;
                assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
                assert!(response.ends_with("\r\n\r\npki"));
            }
            Ok(())
        };
        tokio::select! {
            result = server => result,
            result = client => result,
            result = async { tokio::try_join!(origin, app).map(|_| ()) } => result,
        }
    })
    .await?
}
