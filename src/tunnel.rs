use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use hyper_util::client::proxy::matcher::Matcher;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

use crate::monitor::{Connection, Monitor};
use crate::protocol::{ClientId, Direction, MAX_DATA_LEN, Message, SessionId, StreamId};
use crate::proxy::{Proxy, Reply};
use crate::routing::{Destination, TunnelRule};
use crate::transport::{MessageSink, MessageSource, Storage, TransportSlot};

use crate::upstream_proxy::{self, DestinationStream};

const STREAM: StreamId = StreamId(1);
const CONNECTION_LIMIT: usize = 32;
const STREAM_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Default idle timeout for a relayed tunnel before it is closed gracefully.
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;

macro_rules! log {
    ($monitor:expr, $($arg:tt)*) => { $monitor.log(format_args!($($arg)*)) };
}

pub async fn server(
    root: &Path,
    allowed_client: ClientId,
    allowed_target: SocketAddr,
) -> io::Result<()> {
    server_with_targets(root, allowed_client, &[allowed_target]).await
}

pub async fn server_with_targets(
    root: &Path,
    allowed_client: ClientId,
    allowed_targets: &[SocketAddr],
) -> io::Result<()> {
    server_with_clients(root, &[allowed_client], allowed_targets).await
}

pub async fn server_with_clients(
    root: &Path,
    allowed_clients: &[ClientId],
    allowed_targets: &[SocketAddr],
) -> io::Result<()> {
    serve_storage(Storage::file(root), allowed_clients, allowed_targets).await
}

pub async fn serve_storage(
    storage: Storage,
    allowed_clients: &[ClientId],
    allowed_targets: &[SocketAddr],
) -> io::Result<()> {
    serve_storage_with_policy(storage, allowed_clients, Some(allowed_targets)).await
}

pub async fn serve_storage_with_policy(
    storage: Storage,
    allowed_clients: &[ClientId],
    allowed_targets: Option<&[SocketAddr]>,
) -> io::Result<()> {
    Box::pin(serve_monitored(
        storage,
        allowed_clients,
        allowed_targets,
        Monitor::default(),
    ))
    .await
}

pub async fn serve_monitored(
    storage: Storage,
    allowed_clients: &[ClientId],
    allowed_targets: Option<&[SocketAddr]>,
    monitor: Monitor,
) -> io::Result<()> {
    serve_monitored_with_idle_timeout(
        storage,
        allowed_clients,
        allowed_targets,
        monitor,
        Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS),
    )
    .await
}

pub async fn serve_monitored_with_idle_timeout(
    storage: Storage,
    allowed_clients: &[ClientId],
    allowed_targets: Option<&[SocketAddr]>,
    monitor: Monitor,
    idle_timeout: Duration,
) -> io::Result<()> {
    serve_monitored_with_proxy(
        storage,
        allowed_clients,
        allowed_targets,
        monitor,
        idle_timeout,
        false,
    )
    .await
}

pub async fn serve_monitored_with_proxy(
    storage: Storage,
    allowed_clients: &[ClientId],
    allowed_targets: Option<&[SocketAddr]>,
    monitor: Monitor,
    idle_timeout: Duration,
    use_system_proxy: bool,
) -> io::Result<()> {
    let proxy = use_system_proxy.then(|| Arc::new(Matcher::from_env()));
    storage.initialize().await?;
    let target_policy = match allowed_targets {
        Some(targets) => format!("{targets:?}"),
        None => "any TCP destination".to_owned(),
    };
    log!(
        monitor,
        "filevpn: server ready for {} clients; allowed targets: {target_policy}",
        allowed_clients.len()
    );
    let allowed_clients: Arc<[ClientId]> = Arc::from(allowed_clients);
    let allowed_targets: Option<Arc<[SocketAddr]>> = allowed_targets.map(Arc::from);
    let mut sessions = JoinSet::new();
    loop {
        while let Some(result) = sessions.try_join_next() {
            if let Err(error) = result {
                log!(monitor, "filevpn: server task failed: {error}");
            }
        }
        if sessions.len() == CONNECTION_LIMIT {
            if let Some(Err(error)) = sessions.join_next().await {
                log!(monitor, "filevpn: server task failed: {error}");
            }
            continue;
        }
        // Claim the ready marker outside a select so cancellation can't lose it.
        let session = storage.next_session().await?;
        log!(monitor, "filevpn: server session {} claimed", session.0);
        let storage = storage.clone();
        let allowed_clients = Arc::clone(&allowed_clients);
        let allowed_targets = allowed_targets.clone();
        let proxy = proxy.clone();
        let monitor = monitor.clone();
        sessions.spawn(async move {
            let connection = monitor.connection("FileVPN/TCP");
            connection.route("Tunnel");
            match serve_session(
                &storage,
                session,
                &allowed_clients,
                (allowed_targets.as_deref(), proxy.as_deref()),
                &monitor,
                &connection,
                idle_timeout,
            )
            .await
            {
                Ok(()) => log!(monitor, "filevpn: server session {} closed", session.0),
                Err(error) if is_normal_close(&error) => {
                    log!(
                        monitor,
                        "filevpn: server session {} closed: {error}",
                        session.0
                    );
                }
                Err(error) => {
                    connection.failed();
                    log!(
                        monitor,
                        "filevpn: server session {} failed: {error}",
                        session.0
                    );
                }
            }
            cleanup(&storage, session, &monitor).await;
        });
    }
}

pub async fn client(root: &Path, listener: TcpListener, client_id: ClientId) -> io::Result<()> {
    client_with_routes(root, listener, None, client_id, Vec::new()).await
}

pub async fn client_with_routes(
    root: &Path,
    http: TcpListener,
    socks: Option<TcpListener>,
    client_id: ClientId,
    rules: Vec<TunnelRule>,
) -> io::Result<()> {
    proxy_storage(Storage::file(root), http, socks, client_id, rules).await
}

pub async fn proxy_storage(
    storage: Storage,
    http: TcpListener,
    socks: Option<TcpListener>,
    client_id: ClientId,
    rules: Vec<TunnelRule>,
) -> io::Result<()> {
    proxy_storage_with_forward(storage, http, socks, None, client_id, rules).await
}

pub async fn proxy_storage_with_forward(
    storage: Storage,
    http: TcpListener,
    socks: Option<TcpListener>,
    forward: Option<(TcpListener, SocketAddr)>,
    client_id: ClientId,
    rules: Vec<TunnelRule>,
) -> io::Result<()> {
    Box::pin(proxy_monitored(
        storage,
        http,
        socks,
        forward,
        client_id,
        rules,
        Monitor::default(),
    ))
    .await
}

pub async fn proxy_monitored(
    storage: Storage,
    http: TcpListener,
    socks: Option<TcpListener>,
    forward: Option<(TcpListener, SocketAddr)>,
    client_id: ClientId,
    rules: Vec<TunnelRule>,
    monitor: Monitor,
) -> io::Result<()> {
    proxy_monitored_with_idle_timeout(
        storage,
        http,
        socks,
        forward,
        client_id,
        rules,
        monitor,
        Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn proxy_monitored_with_idle_timeout(
    storage: Storage,
    http: TcpListener,
    socks: Option<TcpListener>,
    forward: Option<(TcpListener, SocketAddr)>,
    client_id: ClientId,
    rules: Vec<TunnelRule>,
    monitor: Monitor,
    idle_timeout: Duration,
) -> io::Result<()> {
    let socks_address = socks.as_ref().map(TcpListener::local_addr).transpose()?;
    let forward_address = forward
        .as_ref()
        .map(|(listener, _)| listener.local_addr())
        .transpose()?;
    if !http.local_addr()?.ip().is_loopback()
        || socks_address.is_some_and(|address| !address.ip().is_loopback())
        || forward_address.is_some_and(|address| !address.ip().is_loopback())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "proxy listeners must use loopback",
        ));
    }
    storage.initialize().await?;
    let rules = Arc::new(rules);
    let mut connections = JoinSet::new();
    loop {
        let (socket, proxy) = tokio::select! {
            result = http.accept(), if connections.len() < CONNECTION_LIMIT => {
                (result?.0, Proxy::Http)
            }
            result = async {
                match &socks {
                    Some(listener) => listener.accept().await,
                    None => std::future::pending().await,
                }
            }, if connections.len() < CONNECTION_LIMIT => {
                (result?.0, Proxy::Socks5)
            }
            result = async {
                match &forward {
                    Some((listener, target)) => listener
                        .accept()
                        .await
                        .map(|(socket, _)| (socket, Proxy::Forward(*target))),
                    None => std::future::pending().await,
                }
            }, if connections.len() < CONNECTION_LIMIT => {
                result?
            }
            result = connections.join_next(), if !connections.is_empty() => {
                match result {
                    Some(Ok(Err(error))) if is_normal_close(&error) => {
                        log!(monitor, "filevpn: proxy session closed: {error}")
                    }
                    Some(Ok(Err(error))) => log!(monitor, "filevpn: proxy session ended: {error}"),
                    Some(Err(error)) => log!(monitor, "filevpn: proxy task failed: {error}"),
                    _ => {}
                }
                continue;
            }
        };
        let storage = storage.clone();
        let rules = Arc::clone(&rules);
        let monitor = monitor.clone();
        connections.spawn(async move {
            proxy_connection(
                &storage,
                &rules,
                client_id,
                socket,
                proxy,
                &monitor,
                idle_timeout,
            )
            .await
        });
    }
}

async fn proxy_connection(
    storage: &Storage,
    rules: &[TunnelRule],
    client: ClientId,
    mut socket: TcpStream,
    proxy: Proxy,
    monitor: &Monitor,
    idle_timeout: Duration,
) -> io::Result<()> {
    let (destination, forward) = match timeout(CONNECT_TIMEOUT, proxy.request(&mut socket)).await {
        Ok(Ok(Some(target))) => target,
        Ok(Ok(None)) => return Ok(()),
        result => {
            if matches!(proxy, Proxy::Http) {
                let reply = if result.is_err() {
                    Reply::Timeout
                } else {
                    Reply::BadRequest
                };
                reply_to(proxy, &mut socket, reply).await?;
            }
            return Ok(());
        }
    };
    let connection = monitor.connection(match proxy {
        Proxy::Http if forward.is_some() => "HTTP forward",
        Proxy::Http => "HTTP CONNECT",
        Proxy::Socks5 => "SOCKS5 CONNECT",
        Proxy::Forward(_) => "TCP forward",
    });
    connection.destination(&destination);
    let rules = if matches!(proxy, Proxy::Forward(_)) {
        &[]
    } else {
        rules
    };
    let by_name = destination.tunnel_by_name(rules);
    let (through_tunnel, addresses) = if by_name {
        (true, Vec::new())
    } else {
        match timeout(CONNECT_TIMEOUT, destination.route(rules))
            .await
            .map_err(io::Error::from)
            .and_then(|route| route)
        {
            Ok(route) => route,
            Err(error) => {
                log!(
                    monitor,
                    "filevpn: cannot resolve destination {destination:?}: {error}"
                );
                reply_to(proxy, &mut socket, Reply::Unreachable).await?;
                return Err(error);
            }
        }
    };
    connection.route(if through_tunnel { "Tunnel" } else { "Direct" });
    if !through_tunnel {
        let opening = timeout(CONNECT_TIMEOUT, TcpStream::connect(addresses.as_slice()))
            .await
            .map_err(io::Error::from)
            .and_then(|connection| connection);
        let mut direct = match opening {
            Ok(socket) => socket,
            Err(error) => {
                reply_to(proxy, &mut socket, Reply::Unreachable).await?;
                return Err(error);
            }
        };
        let mut socket = open_client_stream(proxy, socket, forward).await?;
        connection.connected();
        let result = tokio::io::copy_bidirectional(
            &mut MeteredSocket(&mut socket, &connection),
            &mut MeteredSocket(&mut direct, &connection),
        )
        .await
        .map(|_| ());
        if result.is_err() {
            connection.failed();
        }
        return result;
    }

    let targets = if by_name {
        vec![destination]
    } else {
        addresses.into_iter().map(Destination::Ip).collect()
    };
    for target in targets {
        let session = SessionId(Uuid::new_v4());
        log!(
            monitor,
            "filevpn: client session {} opening tunnel to {target:?}",
            session.0
        );
        if let Err(error) = storage.prepare(session).await {
            reply_to(proxy, &mut socket, Reply::Unreachable).await?;
            return Err(error);
        }
        let request = match &target {
            Destination::Ip(address) => Message::Open(*address),
            Destination::Name(host, port) => Message::OpenName {
                host: host.clone(),
                port: *port,
            },
        };
        let opening = open_tunnel(storage, session, client, request).await;
        let result = match opening {
            Ok((incoming, outgoing)) => {
                log!(
                    monitor,
                    "filevpn: client session {} connected to {target:?}",
                    session.0
                );
                let result = async {
                    let socket = open_client_stream(proxy, socket, forward).await?;
                    connection.connected();
                    relay(socket, incoming, outgoing, Some(&connection), idle_timeout).await
                }
                .await;
                if result.is_err() {
                    connection.failed();
                }
                cleanup(storage, session, monitor).await;
                return result;
            }
            Err(error) => error,
        };
        log!(
            monitor,
            "filevpn: client session {} opening failed: {result}",
            session.0
        );
        cleanup(storage, session, monitor).await;
        if result.kind() != io::ErrorKind::ConnectionRefused {
            reply_to(proxy, &mut socket, Reply::Unreachable).await?;
            return Err(result);
        }
    }
    reply_to(proxy, &mut socket, Reply::Unreachable).await
}

async fn open_client_stream(
    proxy: Proxy,
    mut socket: TcpStream,
    forward: Option<crate::proxy::ForwardRequest>,
) -> io::Result<Box<dyn DestinationStream>> {
    if let Some(forward) = forward {
        let (read, write) = socket.into_split();
        let request = std::io::Cursor::new(forward.head).chain(read.take(forward.content_length));
        return Ok(Box::new(tokio::io::join(request, write)));
    }
    reply_to(proxy, &mut socket, Reply::Connected).await?;
    Ok(Box::new(socket))
}

async fn cleanup(storage: &Storage, session: SessionId, monitor: &Monitor) {
    if let Err(error) = storage.cleanup(session).await
        && error.kind() != io::ErrorKind::NotFound
    {
        log!(monitor, "filevpn: session cleanup failed: {error}");
    }
}

async fn serve_session(
    storage: &Storage,
    session: SessionId,
    allowed_clients: &[ClientId],
    (allowed_targets, proxy): (Option<&[SocketAddr]>, Option<&Matcher>),
    monitor: &Monitor,
    connection: &Connection,
    idle_timeout: Duration,
) -> io::Result<()> {
    let mut incoming = storage.slot(session, Direction::ToServer);
    let mut outgoing = storage.slot(session, Direction::ToClient);
    let Message::Hello(client) = incoming.receive().await? else {
        log!(
            monitor,
            "filevpn: server session {} expected Hello",
            session.0
        );
        return reject(&mut outgoing).await;
    };
    if !allowed_clients.contains(&client) {
        log!(
            monitor,
            "filevpn: server session {} denied client {}",
            session.0,
            client.0
        );
        return reject(&mut outgoing).await;
    }
    outgoing.send(Message::Welcome).await?;
    let target = match incoming.receive().await? {
        Message::Open(address) => Destination::Ip(address),
        Message::OpenName { host, port } => Destination::new(&host, port)?,
        _ => {
            log!(
                monitor,
                "filevpn: server session {} expected Open or OpenName",
                session.0
            );
            return reject(&mut outgoing).await;
        }
    };
    connection.destination(&target);
    let socket = match connect_destination(&target, allowed_targets, proxy).await {
        Ok(socket) => socket,
        Err(error) => {
            log!(
                monitor,
                "filevpn: server session {} could not connect to {target:?}: {error}",
                session.0
            );
            return reject(&mut outgoing).await;
        }
    };
    log!(
        monitor,
        "filevpn: server session {} connected to {target:?}",
        session.0
    );
    outgoing.send(Message::OpenResult(true)).await?;
    connection.connected();
    relay(socket, incoming, outgoing, Some(connection), idle_timeout).await
}

async fn connect_destination(
    target: &Destination,
    allowed_targets: Option<&[SocketAddr]>,
    matcher: Option<&Matcher>,
) -> io::Result<Box<dyn DestinationStream>> {
    let proxy = matcher
        .map(|matcher| upstream_proxy::intercept(matcher, target))
        .transpose()?
        .flatten();
    let addresses = if allowed_targets.is_some() || proxy.is_none() {
        let (_, mut addresses) = timeout(CONNECT_TIMEOUT, target.route(&[])).await??;
        if let Some(allowed_targets) = allowed_targets {
            addresses.retain(|address| allowed_targets.contains(address));
        }
        if addresses.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "target denied",
            ));
        }
        addresses
    } else {
        Vec::new()
    };

    timeout(CONNECT_TIMEOUT, async {
        if let Some(proxy) = proxy {
            // Pin restricted targets to an approved IP so the proxy cannot re-resolve them.
            let mut last_error = None;
            let authorities = if allowed_targets.is_some() {
                addresses.iter().map(ToString::to_string).collect()
            } else {
                vec![target.to_string()]
            };
            for authority in authorities {
                match upstream_proxy::connect(&proxy, authority).await {
                    Ok(stream) => return Ok(stream),
                    Err(error) => last_error = Some(error),
                }
            }
            return Err(last_error.expect("at least one proxy authority"));
        }
        Ok(Box::new(TcpStream::connect(addresses.as_slice()).await?) as Box<dyn DestinationStream>)
    })
    .await?
}

async fn reject(outgoing: &mut impl MessageSink) -> io::Result<()> {
    outgoing.send(Message::OpenResult(false)).await?;
    outgoing.flush().await
}

async fn open_tunnel(
    storage: &Storage,
    session: SessionId,
    client: ClientId,
    request: Message,
) -> io::Result<(TransportSlot, TransportSlot)> {
    let mut outgoing = storage.slot(session, Direction::ToServer);
    let mut incoming = storage.slot(session, Direction::ToClient);
    outgoing.send(Message::Hello(client)).await?;
    storage.publish(session).await?;
    if incoming.receive().await? != Message::Welcome {
        return Err(unexpected());
    }
    outgoing.send(request).await?;
    match incoming.receive().await? {
        Message::OpenResult(true) => Ok((incoming, outgoing)),
        Message::OpenResult(false) => Err(io::ErrorKind::ConnectionRefused.into()),
        _ => Err(unexpected()),
    }
}

async fn relay(
    socket: impl DestinationStream,
    mut incoming: impl MessageSource,
    mut outgoing: impl MessageSink,
    connection: Option<&Connection>,
    idle_timeout: Duration,
) -> io::Result<()> {
    let (mut read, mut write) = tokio::io::split(socket);
    let last_activity = Mutex::new(Instant::now());
    let upload = async {
        let mut buffer = vec![0; MAX_DATA_LEN];
        loop {
            let count = read.read(&mut buffer).await?;
            if count == 0 {
                outgoing.send(Message::HalfClose).await?;
                return outgoing.flush().await;
            }
            outgoing
                .send(Message::Data {
                    stream: STREAM,
                    bytes: buffer[..count].to_vec(),
                })
                .await?;
            *last_activity.lock().expect("relay activity lock") = Instant::now();
            if let Some(connection) = connection {
                connection.record(count);
            }
        }
    };
    let download = async {
        loop {
            match incoming.receive_with_wait(None).await? {
                Message::Data { stream, bytes } if stream == STREAM => {
                    timeout(STREAM_TIMEOUT, write.write_all(&bytes)).await??;
                    *last_activity.lock().expect("relay activity lock") = Instant::now();
                    if let Some(connection) = connection {
                        connection.record(bytes.len());
                    }
                }
                Message::HalfClose => return write.shutdown().await,
                _ => return Err(unexpected()),
            }
        }
    };
    let idle = async {
        loop {
            let elapsed = last_activity.lock().expect("relay activity lock").elapsed();
            let remaining = idle_timeout.saturating_sub(elapsed);
            if remaining.is_zero() {
                return Ok(());
            }
            // Bound each sleep so even very large configured durations fit in an Instant.
            sleep(remaining.min(Duration::from_secs(86_400))).await;
        }
    };
    tokio::select! {
        result = async { tokio::try_join!(upload, download).map(|_| ()) } => result,
        result = idle => result,
    }
}

struct MeteredSocket<'a, T>(&'a mut T, &'a Connection);

impl<T: AsyncRead + Unpin> AsyncRead for MeteredSocket<'_, T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.0).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for MeteredSocket<'_, T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut *self.0).poll_write(cx, buf);
        if let Poll::Ready(Ok(bytes)) = result {
            self.1.record(bytes);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.0).poll_shutdown(cx)
    }
}

async fn reply_to(proxy: Proxy, socket: &mut TcpStream, reply: Reply) -> io::Result<()> {
    timeout(CONNECT_TIMEOUT, proxy.reply(socket, reply)).await?
}

fn unexpected() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unexpected message or CONNECT request",
    )
}

fn is_normal_close(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::UnexpectedEof
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Frame;
    use crate::transport::MemoryTransport;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn upstream_connect_preserves_early_bytes_and_pins_allowed_ip() -> io::Result<()> {
        timeout(CONNECT_TIMEOUT, async {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let matcher = Matcher::builder()
                .http(format!("http://{}", listener.local_addr()?))
                .build();
            let target = Destination::new("localhost", 9000)?;
            let allowed = ["127.0.0.1:9000".parse().unwrap()];
            let proxy = async {
                let (mut socket, _) = listener.accept().await?;
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await?);
                }
                assert!(request.starts_with(b"CONNECT 127.0.0.1:9000 HTTP/1.1\r\n"));
                socket
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nhello")
                    .await
            };
            let client = async {
                let mut stream =
                    connect_destination(&target, Some(&allowed), Some(&matcher)).await?;
                let mut greeting = [0; 5];
                stream.read_exact(&mut greeting).await?;
                assert_eq!(&greeting, b"hello");
                Ok(())
            };
            tokio::try_join!(proxy, client)?;
            Ok(())
        })
        .await?
    }

    #[tokio::test]
    async fn wildcard_sends_hostname_to_server_without_client_dns() -> io::Result<()> {
        assert_hostname_sent_without_client_dns(vec!["*.internal.invalid".parse().unwrap()]).await
    }

    #[tokio::test]
    async fn default_routing_sends_hostname_to_server_without_client_dns() -> io::Result<()> {
        assert_hostname_sent_without_client_dns(Vec::new()).await
    }

    async fn assert_hostname_sent_without_client_dns(rules: Vec<TunnelRule>) -> io::Result<()> {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let result = timeout(Duration::from_secs(10), async {
            let storage = Storage::file(&directory);
            storage.initialize().await?;
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let address = listener.local_addr()?;
            let client_id = ClientId(Uuid::new_v4());
            let client = proxy_storage(storage.clone(), listener, None, client_id, rules);
            let server = async {
                let session = storage.next_session().await?;
                let mut incoming = storage.slot(session, Direction::ToServer);
                let mut outgoing = storage.slot(session, Direction::ToClient);
                assert!(incoming.receive().await? == Message::Hello(client_id));
                outgoing.send(Message::Welcome).await?;
                assert!(
                    incoming.receive().await?
                        == Message::OpenName {
                            host: "api.internal.invalid".into(),
                            port: 443
                        }
                );
                outgoing.send(Message::OpenResult(false)).await
            };
            let app = async {
                let mut socket = TcpStream::connect(address).await?;
                socket
                    .write_all(b"CONNECT api.internal.invalid:443 HTTP/1.1\r\n\r\n")
                    .await?;
                let mut response = String::new();
                socket.read_to_string(&mut response).await?;
                assert_eq!(response, "HTTP/1.1 502 Bad Gateway\r\n\r\n");
                Ok(())
            };
            tokio::select! {
                result = client => result,
                result = async { tokio::try_join!(server, app).map(|_| ()) } => result,
            }
        })
        .await;
        let _ = tokio::fs::remove_dir_all(&directory).await;
        result?
    }

    struct MemorySink {
        tx: mpsc::Sender<Vec<u8>>,
        session: SessionId,
        direction: Direction,
        sequence: u64,
    }

    impl MessageSink for MemorySink {
        async fn send(&mut self, message: Message) -> io::Result<()> {
            let frame = Frame {
                session: self.session,
                direction: self.direction,
                sequence: self.sequence,
                message,
            };
            let bytes = frame.encode().map_err(io::Error::other)?;
            self.tx
                .send(bytes)
                .await
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
            self.sequence += 1;
            Ok(())
        }

        async fn flush(&self) -> io::Result<()> {
            Ok(())
        }
    }

    struct MemorySource {
        rx: mpsc::Receiver<Vec<u8>>,
        session: SessionId,
        direction: Direction,
        sequence: u64,
    }

    impl MessageSource for MemorySource {
        async fn receive_with_wait(&mut self, _wait: Option<Duration>) -> io::Result<Message> {
            let bytes = self.rx.recv().await.ok_or(io::ErrorKind::UnexpectedEof)?;
            let frame = Frame::decode(&bytes).map_err(io::Error::other)?;
            if frame.session != self.session
                || frame.direction != self.direction
                || frame.sequence != self.sequence
            {
                return Err(unexpected());
            }
            self.sequence += 1;
            Ok(frame.message)
        }
    }

    #[tokio::test]
    async fn tcp_echo_via_memory_transport_preserves_data_and_half_close() -> io::Result<()> {
        timeout(Duration::from_secs(5), async {
            let proxy = TcpListener::bind("127.0.0.1:0").await?;
            let target = TcpListener::bind("127.0.0.1:0").await?;
            let mut app = TcpStream::connect(proxy.local_addr()?).await?;
            let exit_socket = TcpStream::connect(target.local_addr()?).await?;
            let (proxy_socket, _) = proxy.accept().await?;
            let (mut echo, _) = target.accept().await?;

            let session = SessionId(Uuid::new_v4());
            let (client, server) = MemoryTransport::pair();
            let client_relay = relay(
                proxy_socket,
                MemorySource {
                    rx: client.incoming,
                    session,
                    direction: Direction::ToClient,
                    sequence: 0,
                },
                MemorySink {
                    tx: client.outgoing,
                    session,
                    direction: Direction::ToServer,
                    sequence: 0,
                },
                None,
                // Exercise the largest timeout accepted by the CLI.
                Duration::from_secs(u64::MAX),
            );
            let server_relay = relay(
                exit_socket,
                MemorySource {
                    rx: server.incoming,
                    session,
                    direction: Direction::ToServer,
                    sequence: 0,
                },
                MemorySink {
                    tx: server.outgoing,
                    session,
                    direction: Direction::ToClient,
                    sequence: 0,
                },
                None,
                Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECS),
            );
            let payload: Vec<u8> = (0_u8..=250).cycle().take(MAX_DATA_LEN * 12 + 19).collect();
            let application = async {
                app.write_all(&payload).await?;
                app.shutdown().await?;
                let mut echoed = Vec::new();
                app.read_to_end(&mut echoed).await?;
                assert_eq!(echoed, payload);
                Ok(())
            };
            let echo_server = async {
                let mut data = Vec::new();
                echo.read_to_end(&mut data).await?;
                echo.write_all(&data).await?;
                echo.shutdown().await
            };
            tokio::try_join!(client_relay, server_relay, application, echo_server)?;
            Ok(())
        })
        .await?
    }
}
