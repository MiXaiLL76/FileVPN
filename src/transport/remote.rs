use std::io;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Url;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::{MessageSink, MessageSource, s3::S3, webdav::WebDav};
use crate::protocol::{Direction, Frame, Message, SessionId};

const SLOT_TIMEOUT: Duration = Duration::from_secs(30);
const DISCOVERY_POLL: Duration = Duration::from_millis(250);
const MIN_POLL: Duration = Duration::from_millis(25);
const MAX_POLL: Duration = Duration::from_millis(400);

pub(super) enum Remote {
    S3(S3),
    WebDav(WebDav),
}

impl Remote {
    pub(super) async fn validate(&self) -> io::Result<()> {
        wait_ready(matches!(self, Self::S3(_)), || self.ready_keys())
            .await
            .map(|_| ())
    }

    pub(super) async fn verify(&self) -> io::Result<()> {
        self.validate().await?;
        let session = SessionId(Uuid::new_v4());
        let prefix = session_prefix(session);
        let key = format!("{prefix}to-server-0");
        let payload = b"filevpn check";

        let probe = async {
            self.prepare(session).await?;
            self.put(&key, payload.to_vec()).await?;
            if !self.exists(&key).await? || self.get(&key).await?.as_deref() != Some(payload) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "storage probe could not read back the expected data",
                ));
            }
            Ok(())
        }
        .await;

        // A failed request may have succeeded on the server. Still attempt cleanup.
        let deleted = self.delete(&key).await;
        let cleanup = match self {
            Self::S3(_) => deleted,
            Self::WebDav(storage) => deleted.and(storage.delete(&prefix).await),
        };
        match (probe, cleanup) {
            (Err(error), Err(cleanup)) => Err(io::Error::new(
                error.kind(),
                format!("{error}; storage probe cleanup failed: {cleanup}"),
            )),
            (result, cleanup) => result.and(cleanup),
        }
    }

    pub(super) async fn prepare(&self, session: SessionId) -> io::Result<()> {
        match self {
            Self::S3(_) => Ok(()),
            Self::WebDav(storage) => storage.ensure_collection(&session_prefix(session)).await,
        }
    }

    async fn ready_keys(&self) -> io::Result<Vec<String>> {
        match self {
            Self::S3(storage) => storage.list("ready-").await,
            Self::WebDav(storage) => storage.ready_keys().await,
        }
    }

    pub(super) async fn next_session(&self) -> io::Result<SessionId> {
        loop {
            let keys = match self.ready_keys().await {
                Ok(keys) => keys,
                Err(error) if retryable(&error) => {
                    sleep(DISCOVERY_POLL).await;
                    continue;
                }
                Err(error) => return Err(error),
            };
            for key in keys {
                let Some(session) = ready_session(&key) else {
                    continue;
                };
                match self.exists(&key).await {
                    Ok(false) => continue,
                    Ok(true) => {}
                    Err(error) if retryable(&error) => continue,
                    Err(error) => return Err(error),
                }
                match self.delete(&key).await {
                    Ok(()) => return Ok(session),
                    Err(error) if retryable(&error) => {
                        // A timed-out DELETE may have succeeded. Leave the session
                        // unopened instead of risking a second claim.
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            sleep(DISCOVERY_POLL).await;
        }
    }

    pub(super) async fn publish(&self, session: SessionId) -> io::Result<()> {
        self.put(&ready_key(session), Vec::new()).await
    }

    pub(super) async fn cleanup(&self, session: SessionId) -> io::Result<()> {
        let marker = self.delete(&ready_key(session)).await;
        let prefix = session_prefix(session);
        let frames = match self {
            Self::S3(storage) => {
                let mut result = Ok(());
                for key in storage.list(&prefix).await? {
                    if let Err(error) = storage.delete(&key).await {
                        result = Err(error);
                    }
                }
                result
            }
            Self::WebDav(storage) => storage.delete(&prefix).await,
        };
        marker.and(frames)
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        match self {
            Self::S3(storage) => storage.put(key, bytes).await,
            Self::WebDav(storage) => storage.put(key, bytes).await,
        }
    }

    async fn get(&self, key: &str) -> io::Result<Option<Vec<u8>>> {
        match self {
            Self::S3(storage) => storage.get(key).await,
            Self::WebDav(storage) => storage.get(key).await,
        }
    }

    async fn exists(&self, key: &str) -> io::Result<bool> {
        match self {
            Self::S3(storage) => storage.exists(key).await,
            Self::WebDav(storage) => storage.exists(key).await,
        }
    }

    async fn delete(&self, key: &str) -> io::Result<()> {
        match self {
            Self::S3(storage) => storage.delete(key).await,
            Self::WebDav(storage) => storage.delete(key).await,
        }
    }
}

pub(crate) struct RemoteSlot {
    storage: Arc<Remote>,
    session: SessionId,
    direction: Direction,
    sequence: u64,
}

impl RemoteSlot {
    pub(super) fn new(storage: Arc<Remote>, session: SessionId, direction: Direction) -> Self {
        Self {
            storage,
            session,
            direction,
            sequence: 0,
        }
    }

    fn key(&self, sequence: u64) -> String {
        let direction = match self.direction {
            Direction::ToServer => "to-server",
            Direction::ToClient => "to-client",
        };
        format!("{}{direction}-{sequence}", session_prefix(self.session))
    }
}

impl MessageSink for RemoteSlot {
    async fn send(&mut self, message: Message) -> io::Result<()> {
        self.flush().await?;
        let frame = Frame {
            session: self.session,
            direction: self.direction,
            sequence: self.sequence,
            message,
        };
        let bytes = frame.encode().map_err(io::Error::other)?;
        self.storage.put(&self.key(self.sequence), bytes).await?;
        self.sequence += 1;
        Ok(())
    }

    async fn flush(&self) -> io::Result<()> {
        let Some(previous) = self.sequence.checked_sub(1) else {
            return Ok(());
        };
        let key = self.key(previous);
        timeout(SLOT_TIMEOUT, async {
            let mut delay = MIN_POLL;
            loop {
                match self.storage.exists(&key).await {
                    Ok(false) => return Ok(()),
                    Ok(true) => {}
                    Err(error) if retryable(&error) => {}
                    Err(error) => return Err(error),
                }
                backoff(&mut delay).await;
            }
        })
        .await?
    }
}

impl MessageSource for RemoteSlot {
    async fn receive_with_wait(&mut self, wait: Option<Duration>) -> io::Result<Message> {
        let key = self.key(self.sequence);
        let fetch = async {
            let mut delay = MIN_POLL;
            loop {
                match self.storage.get(&key).await {
                    Ok(Some(bytes)) => return Ok(bytes),
                    Ok(None) => {}
                    Err(error) if retryable(&error) => {}
                    Err(error) => return Err(error),
                }
                backoff(&mut delay).await;
            }
        };
        let bytes = match wait {
            Some(wait) => timeout(wait, fetch).await??,
            None => fetch.await?,
        };
        let frame = Frame::decode(&bytes).map_err(io::Error::other)?;
        if frame.session != self.session
            || frame.direction != self.direction
            || frame.sequence != self.sequence
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected session, direction, or sequence",
            ));
        }
        // The key is immutable and unique, so retrying its removal cannot
        // acknowledge a subsequent frame.
        timeout(SLOT_TIMEOUT, async {
            let mut delay = MIN_POLL;
            loop {
                match self.storage.delete(&key).await {
                    Ok(()) => break Ok(()),
                    Err(error) if retryable(&error) => backoff(&mut delay).await,
                    Err(error) => break Err(error),
                }
            }
        })
        .await??;
        self.sequence += 1;
        Ok(frame.message)
    }
}

fn ready_key(session: SessionId) -> String {
    format!("ready-{}", session.0)
}

pub(super) fn ready_session(key: &str) -> Option<SessionId> {
    let value = key.strip_prefix("ready-")?;
    let id = Uuid::try_parse(value).ok()?;
    (value == id.hyphenated().to_string()).then_some(SessionId(id))
}

fn session_prefix(session: SessionId) -> String {
    format!("session-{}/", session.0)
}

async fn backoff(delay: &mut Duration) {
    sleep(*delay).await;
    *delay = (*delay * 2).min(MAX_POLL);
}

pub(super) async fn wait_ready<T, F>(
    retry_missing: bool,
    mut probe: impl FnMut() -> F,
) -> io::Result<T>
where
    F: std::future::Future<Output = io::Result<T>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        match probe().await {
            Err(error)
                if (retryable(&error)
                    || (retry_missing && error.kind() == io::ErrorKind::NotFound))
                    && tokio::time::Instant::now() < deadline =>
            {
                sleep(DISCOVERY_POLL).await;
            }
            result => return result,
        }
    }
}

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionAborted
    )
}

pub(super) fn http_error(operation: &str, status: u16) -> io::Error {
    let kind = match status {
        401..=403 => io::ErrorKind::PermissionDenied,
        404 => io::ErrorKind::NotFound,
        409 | 412 => io::ErrorKind::AlreadyExists,
        408 | 504 => io::ErrorKind::TimedOut,
        429 | 500..=599 => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("{operation} returned HTTP {status}"))
}

pub(super) fn webdav_endpoint_url(value: &str) -> io::Result<Url> {
    match value.strip_prefix("davs://") {
        Some(address) => endpoint_url(&format!("https://{address}")),
        None => endpoint_url(value),
    }
}

pub(super) fn endpoint_url(value: &str) -> io::Result<Url> {
    let mut url = Url::parse(value).map_err(io::Error::other)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected an HTTP(S) endpoint without embedded credentials, query, or fragment",
        ));
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "endpoint has no path"))?
            .push("");
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_discovery_keys_and_endpoint_urls() {
        let session = SessionId(Uuid::new_v4());
        assert!(ready_session(&ready_key(session)).is_some_and(|id| id == session));
        assert!(
            ready_session(&format!("{}/ready-{}", session_prefix(session), session.0)).is_none()
        );
        assert!(ready_session(&format!("ready-{}/", session.0)).is_none());
        assert_eq!(
            endpoint_url("https://dav.example/shared").unwrap().path(),
            "/shared/"
        );
        assert!(endpoint_url("https://user@dav.example/").is_err());
        assert!(endpoint_url("https://dav.example/?token=sample").is_err());
    }
}
