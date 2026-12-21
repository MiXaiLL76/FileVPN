use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use http::{Method, Uri};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::routing::Destination;

#[derive(Clone, Copy)]
pub(crate) enum Proxy {
    Http,
    Socks5,
    Forward(SocketAddr),
}

pub(crate) struct ForwardRequest {
    pub(crate) head: Vec<u8>,
    pub(crate) content_length: u64,
}

pub(crate) enum Reply {
    Connected,
    BadRequest,
    Timeout,
    Unreachable,
}

impl Proxy {
    pub(crate) async fn request(
        self,
        socket: &mut TcpStream,
    ) -> io::Result<Option<(Destination, Option<ForwardRequest>)>> {
        match self {
            Self::Http => http_request(socket).await.map(Some),
            Self::Socks5 => Ok(socks_request(socket).await?.map(|target| (target, None))),
            Self::Forward(target) => Ok(Some((Destination::Ip(target), None))),
        }
    }

    pub(crate) async fn reply(self, socket: &mut TcpStream, reply: Reply) -> io::Result<()> {
        match self {
            Self::Http => {
                let status = match reply {
                    Reply::Connected => "200 Connection Established",
                    Reply::BadRequest => "400 Bad Request",
                    Reply::Timeout => "408 Request Timeout",
                    Reply::Unreachable => "502 Bad Gateway",
                };
                socket
                    .write_all(format!("HTTP/1.1 {status}\r\n\r\n").as_bytes())
                    .await
            }
            Self::Socks5 => {
                let status = match reply {
                    Reply::Connected => 0,
                    Reply::Unreachable | Reply::Timeout => 4,
                    Reply::BadRequest => 1,
                };
                socks_reply(socket, status).await
            }
            Self::Forward(_) => Ok(()),
        }
    }
}

async fn http_request(socket: &mut TcpStream) -> io::Result<(Destination, Option<ForwardRequest>)> {
    let mut head = Vec::new();
    while head.len() < 8192 {
        head.push(socket.read_u8().await?);
        if head.ends_with(b"\r\n\r\n") {
            return parse_http_request(&head);
        }
    }
    Err(invalid_request())
}

fn parse_http_request(head: &[u8]) -> io::Result<(Destination, Option<ForwardRequest>)> {
    let mut headers = [httparse::EMPTY_HEADER; 100];
    let mut request = httparse::Request::new(&mut headers);
    if !request
        .parse(head)
        .map_err(|_| invalid_request())?
        .is_complete()
    {
        return Err(invalid_request());
    }
    let method = request.method.ok_or_else(invalid_request)?;
    let target = request.path.ok_or_else(invalid_request)?;
    if method == "CONNECT" {
        if let Ok(address) = target.parse::<SocketAddr>() {
            return Ok((Destination::Ip(address), None));
        }
        let (host, port) = target.rsplit_once(':').ok_or_else(invalid_request)?;
        if host.contains(':') {
            return Err(invalid_request());
        }
        let destination = Destination::new(host, port.parse().map_err(|_| invalid_request())?)?;
        return Ok((destination, None));
    }

    let method = Method::from_bytes(method.as_bytes()).map_err(|_| invalid_request())?;
    let uri = target.parse::<Uri>().map_err(|_| invalid_request())?;
    let authority = uri.authority().ok_or_else(invalid_request)?;
    if uri.scheme_str() != Some("http") || target.contains('#') || authority.as_str().contains('@')
    {
        return Err(invalid_request());
    }
    let authority_host = uri.host().ok_or_else(invalid_request)?;
    let port = match authority.as_str().strip_prefix(authority_host) {
        Some("") => 80,
        Some(suffix) => suffix
            .strip_prefix(':')
            .filter(|port| port.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|port| port.parse::<u16>().ok())
            .ok_or_else(invalid_request)?,
        None => return Err(invalid_request()),
    };
    let host = authority_host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(authority_host);
    let destination = Destination::new(host, port)?;
    let path = uri.path_and_query().map_or("/", |path| path.as_str());
    let path_prefix = if path.starts_with('?') { "/" } else { "" };
    let mut forwarded = format!(
        "{method} {path_prefix}{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n"
    )
    .into_bytes();
    let mut content_length = None;
    let mut connection_headers = Vec::new();

    for header in request.headers.iter() {
        if header.name.eq_ignore_ascii_case("connection") {
            let value = std::str::from_utf8(header.value).map_err(|_| invalid_request())?;
            connection_headers.extend(value.split(',').map(str::trim));
        }
        if header.name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(invalid_request());
        }
        if header.name.eq_ignore_ascii_case("content-length") {
            let value = std::str::from_utf8(header.value)
                .map_err(|_| invalid_request())?
                .trim();
            if content_length.is_some() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid_request());
            }
            content_length = Some(value.parse::<u64>().map_err(|_| invalid_request())?);
        }
    }
    for header in request.headers.iter() {
        if [
            "host",
            "connection",
            "proxy-connection",
            "proxy-authorization",
            "proxy-authenticate",
            "keep-alive",
            "te",
            "trailer",
            "upgrade",
            "content-length",
        ]
        .iter()
        .chain(connection_headers.iter())
        .any(|name| header.name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        forwarded.extend_from_slice(header.name.as_bytes());
        forwarded.extend_from_slice(b": ");
        forwarded.extend_from_slice(header.value);
        forwarded.extend_from_slice(b"\r\n");
    }
    if let Some(length) = content_length {
        forwarded.extend_from_slice(format!("Content-Length: {length}\r\n").as_bytes());
    }
    forwarded.extend_from_slice(b"\r\n");
    Ok((
        destination,
        Some(ForwardRequest {
            head: forwarded,
            content_length: content_length.unwrap_or(0),
        }),
    ))
}

async fn socks_request(socket: &mut TcpStream) -> io::Result<Option<Destination>> {
    if socket.read_u8().await? != 5 {
        return Ok(None);
    }
    let count = socket.read_u8().await?;
    let mut methods = vec![0; usize::from(count)];
    socket.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        socket.write_all(&[5, 0xff]).await?;
        return Ok(None);
    }
    socket.write_all(&[5, 0]).await?;

    let mut request = [0; 4];
    socket.read_exact(&mut request).await?;
    let host = match request {
        [5, 1, 0, 1] => Ipv4Addr::from(socket.read_u32().await?).to_string(),
        [5, 1, 0, 4] => Ipv6Addr::from(socket.read_u128().await?).to_string(),
        [5, 1, 0, 3] => {
            let length = socket.read_u8().await?;
            let mut name = vec![0; usize::from(length)];
            socket.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| invalid_request())?
        }
        [5, 1, 0, _] => {
            socks_reply(socket, 8).await?;
            return Ok(None);
        }
        [5, _, 0, _] => {
            socks_reply(socket, 7).await?;
            return Ok(None);
        }
        _ => return Err(invalid_request()),
    };
    let port = socket.read_u16().await?;
    Destination::new(&host, port).map(Some)
}

async fn socks_reply(socket: &mut TcpStream, status: u8) -> io::Result<()> {
    // The local proxy cannot report the remote bound address for FileTransport.
    socket.write_all(&[5, status, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

fn invalid_request() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid proxy request")
}
