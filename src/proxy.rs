use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::routing::Destination;

#[derive(Clone, Copy)]
pub(crate) enum Proxy {
    Http,
    Socks5,
    Forward(SocketAddr),
}

pub(crate) enum Reply {
    Connected,
    BadRequest,
    Timeout,
    Unreachable,
}

impl Proxy {
    pub(crate) async fn request(self, socket: &mut TcpStream) -> io::Result<Option<Destination>> {
        match self {
            Self::Http => http_request(socket).await.map(Some),
            Self::Socks5 => socks_request(socket).await,
            Self::Forward(target) => Ok(Some(Destination::Ip(target))),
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

async fn http_request(socket: &mut TcpStream) -> io::Result<Destination> {
    let mut header = Vec::new();
    while header.len() < 8192 {
        header.push(socket.read_u8().await?);
        if header.ends_with(b"\r\n\r\n") {
            let request = std::str::from_utf8(&header).map_err(|_| invalid_request())?;
            let first_line = request.split("\r\n").next().ok_or_else(invalid_request)?;
            let mut fields = first_line.split(' ');
            if let (Some("CONNECT"), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            {
                if let Ok(address) = target.parse::<SocketAddr>() {
                    return Ok(Destination::Ip(address));
                }
                let (host, port) = target.rsplit_once(':').ok_or_else(invalid_request)?;
                if host.contains(':') {
                    return Err(invalid_request());
                }
                return Destination::new(host, port.parse().map_err(|_| invalid_request())?);
            }
            break;
        }
    }
    Err(invalid_request())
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
