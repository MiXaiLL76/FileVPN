use std::time::Duration;

use thiserror::Error;
use uuid::Uuid;

use crate::protocol::{ClientId, Direction, Frame, Message, ProtocolError, SessionId};
use crate::transport::MemoryTransport;

#[derive(Debug, Error)]
enum SessionError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("transport closed")]
    Closed,
    #[error("unexpected session, direction, sequence, or message")]
    Unexpected,
    #[error("local handshake timed out")]
    Timeout,
}

async fn handshake(
    allowed: ClientId,
    client: ClientId,
    timeout: Duration,
) -> Result<(), SessionError> {
    let (client_io, server_io) = MemoryTransport::pair();
    let session = SessionId(Uuid::new_v4());
    tokio::time::timeout(timeout, async {
        tokio::try_join!(
            exchange(
                client_io,
                session,
                Direction::ToServer,
                [
                    (Message::Hello(client), Message::Welcome),
                    (Message::Ping, Message::Pong)
                ],
            ),
            serve(server_io, allowed),
        )?;
        Ok(())
    })
    .await
    .map_err(|_| SessionError::Timeout)?
}

async fn exchange(
    mut io: MemoryTransport,
    session: SessionId,
    direction: Direction,
    steps: [(Message, Message); 2],
) -> Result<(), SessionError> {
    for (sequence, (request, response)) in (0..).zip(steps) {
        send(&io, session, direction, sequence, request).await?;
        check(
            receive(&mut io).await?,
            session,
            Direction::ToClient,
            sequence,
            response,
        )?;
    }
    Ok(())
}

async fn serve(mut io: MemoryTransport, allowed: ClientId) -> Result<(), SessionError> {
    let hello = receive(&mut io).await?;
    let session = hello.session;
    check(
        hello,
        session,
        Direction::ToServer,
        0,
        Message::Hello(allowed),
    )?;
    send(&io, session, Direction::ToClient, 0, Message::Welcome).await?;
    check(
        receive(&mut io).await?,
        session,
        Direction::ToServer,
        1,
        Message::Ping,
    )?;
    send(&io, session, Direction::ToClient, 1, Message::Pong).await
}

async fn send(
    io: &MemoryTransport,
    session: SessionId,
    direction: Direction,
    sequence: u64,
    message: Message,
) -> Result<(), SessionError> {
    let frame = Frame {
        session,
        direction,
        sequence,
        message,
    };
    io.outgoing
        .send(frame.encode()?)
        .await
        .map_err(|_| SessionError::Closed)
}

async fn receive(io: &mut MemoryTransport) -> Result<Frame, SessionError> {
    let bytes = io.incoming.recv().await.ok_or(SessionError::Closed)?;
    Ok(Frame::decode(&bytes)?)
}

fn check(
    frame: Frame,
    session: SessionId,
    direction: Direction,
    sequence: u64,
    message: Message,
) -> Result<(), SessionError> {
    if frame.session == session
        && frame.direction == direction
        && frame.sequence == sequence
        && frame.message == message
    {
        Ok(())
    } else {
        Err(SessionError::Unexpected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handshake_and_ping() {
        let client = ClientId(Uuid::new_v4());
        handshake(client, client, Duration::from_secs(1))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn rejects_different_client_id() {
        let allowed = ClientId(Uuid::new_v4());
        let client = ClientId(Uuid::new_v4());
        assert!(matches!(
            handshake(allowed, client, Duration::from_secs(1)).await,
            Err(SessionError::Unexpected)
        ));
    }
}
