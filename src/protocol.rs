use std::net::SocketAddr;

use crate::routing::normalize_name;
use thiserror::Error;
use uuid::Uuid;

pub const VERSION: u8 = 1;
const HEADER_LEN: usize = 35;
pub const MAX_DATA_LEN: usize = 16 * 1024;
pub(crate) const MAX_FRAME_LEN: usize = HEADER_LEN + MAX_DATA_LEN;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClientId(pub Uuid);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SessionId(pub Uuid);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StreamId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Direction {
    ToServer = 0,
    ToClient = 1,
}

#[derive(PartialEq, Eq)]
pub enum Message {
    Hello(ClientId),
    Welcome,
    Ping,
    Pong,
    Data { stream: StreamId, bytes: Vec<u8> },
    Open(SocketAddr),
    OpenName { host: String, port: u16 },
    OpenResult(bool),
    HalfClose,
}

pub struct Frame {
    pub session: SessionId,
    pub direction: Direction,
    pub sequence: u64,
    pub message: Message,
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("invalid frame size")]
    Size,
    #[error("unsupported protocol version {0}")]
    Version(u8),
    #[error("invalid direction, message type, or payload")]
    Invalid,
}

impl Frame {
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let target;
        let (kind, stream, payload): (u8, u64, &[u8]) = match &self.message {
            Message::Hello(id) => (1, 0, id.0.as_bytes()),
            Message::Welcome => (2, 0, &[]),
            Message::Ping => (3, 0, &[]),
            Message::Pong => (4, 0, &[]),
            Message::Data { stream, bytes }
                if stream.0 != 0 && (1..=MAX_DATA_LEN).contains(&bytes.len()) =>
            {
                (5, stream.0, bytes)
            }
            Message::Open(address) => {
                target = address.to_string();
                (6, 1, target.as_bytes())
            }
            Message::OpenName { host, port } if normalize_name(host).is_some() => {
                target = format!("{host}:{port}");
                (9, 1, target.as_bytes())
            }
            Message::OpenResult(true) => (7, 1, &[1]),
            Message::OpenResult(false) => (7, 1, &[0]),
            Message::HalfClose => (8, 1, &[]),
            Message::Data { .. } | Message::OpenName { .. } => return Err(ProtocolError::Invalid),
        };
        let mut frame = Vec::with_capacity(HEADER_LEN + payload.len());
        frame.extend([VERSION, self.direction as u8]);
        frame.extend(self.session.0.as_bytes());
        frame.extend(self.sequence.to_be_bytes());
        frame.extend(stream.to_be_bytes());
        frame.push(kind);
        frame.extend(payload);
        Ok(frame)
    }

    pub fn decode(frame: &[u8]) -> Result<Self, ProtocolError> {
        if !(HEADER_LEN..=MAX_FRAME_LEN).contains(&frame.len()) {
            return Err(ProtocolError::Size);
        }
        let [version, direction, session @ ..] = &frame[..18] else {
            return Err(ProtocolError::Size);
        };
        if *version != VERSION {
            return Err(ProtocolError::Version(*version));
        }
        let direction = match direction {
            0 => Direction::ToServer,
            1 => Direction::ToClient,
            _ => return Err(ProtocolError::Invalid),
        };
        let session = Uuid::from_slice(session).map_err(|_| ProtocolError::Invalid)?;
        let sequence = read_u64(&frame[18..26])?;
        let stream = read_u64(&frame[26..34])?;
        let payload = &frame[HEADER_LEN..];
        let message = match (frame[34], stream, payload) {
            (1, 0, payload) => {
                let id = Uuid::from_slice(payload).map_err(|_| ProtocolError::Invalid)?;
                Message::Hello(ClientId(id))
            }
            (2, 0, []) => Message::Welcome,
            (3, 0, []) => Message::Ping,
            (4, 0, []) => Message::Pong,
            (5, 1.., [_, ..]) => Message::Data {
                stream: StreamId(stream),
                bytes: payload.to_vec(),
            },
            (6, 1, payload) if payload.len() <= 64 => {
                let address = std::str::from_utf8(payload).map_err(|_| ProtocolError::Invalid)?;
                Message::Open(address.parse().map_err(|_| ProtocolError::Invalid)?)
            }
            (7, 1, [1]) => Message::OpenResult(true),
            (7, 1, [0]) => Message::OpenResult(false),
            (8, 1, []) => Message::HalfClose,
            (9, 1, payload) if payload.len() <= 260 => {
                let target = std::str::from_utf8(payload).map_err(|_| ProtocolError::Invalid)?;
                let (host, port) = target.rsplit_once(':').ok_or(ProtocolError::Invalid)?;
                if normalize_name(host).is_none() {
                    return Err(ProtocolError::Invalid);
                }
                Message::OpenName {
                    host: host.to_owned(),
                    port: port.parse().map_err(|_| ProtocolError::Invalid)?,
                }
            }
            _ => return Err(ProtocolError::Invalid),
        };
        Ok(Self {
            session: SessionId(session),
            direction,
            sequence,
            message,
        })
    }
}

fn read_u64(bytes: &[u8]) -> Result<u64, ProtocolError> {
    let bytes = bytes.try_into().map_err(|_| ProtocolError::Size)?;
    Ok(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_round_trip_at_limit() {
        let frame = Frame {
            session: SessionId(Uuid::new_v4()),
            direction: Direction::ToClient,
            sequence: 23,
            message: Message::Data {
                stream: StreamId(4),
                bytes: vec![0xff; MAX_DATA_LEN],
            },
        };
        let encoded = frame.encode().unwrap();
        let decoded = Frame::decode(&encoded).unwrap();
        assert!(decoded.session == frame.session);
        assert!(decoded.direction == frame.direction);
        assert_eq!(decoded.sequence, frame.sequence);
        assert!(decoded.message == frame.message);
        assert!(matches!(
            Frame::decode(&[encoded.as_slice(), &[0]].concat()),
            Err(ProtocolError::Size)
        ));
    }

    #[test]
    fn rejects_invalid_control_frames() {
        let mut frame = Frame {
            session: SessionId(Uuid::new_v4()),
            direction: Direction::ToServer,
            sequence: 0,
            message: Message::Ping,
        }
        .encode()
        .unwrap();
        assert!(matches!(
            Frame::decode(&frame[..34]),
            Err(ProtocolError::Size)
        ));
        frame.push(1);
        assert!(matches!(Frame::decode(&frame), Err(ProtocolError::Invalid)));
        frame[0] = 2;
        assert!(matches!(
            Frame::decode(&frame),
            Err(ProtocolError::Version(2))
        ));
    }
}
