use std::future::Future;
use std::io;
use std::time::Duration;

#[cfg(test)]
use tokio::sync::mpsc;

use crate::protocol::Message;

pub(crate) trait MessageSink {
    fn send(&mut self, message: Message) -> impl Future<Output = io::Result<()>> + Send;
    fn flush(&self) -> impl Future<Output = io::Result<()>> + Send;
}

pub(crate) trait MessageSource {
    fn receive(&mut self) -> impl Future<Output = io::Result<Message>> + Send {
        self.receive_with_wait(Some(Duration::from_secs(30)))
    }

    fn receive_with_wait(
        &mut self,
        wait: Option<Duration>,
    ) -> impl Future<Output = io::Result<Message>> + Send;
}

#[cfg(test)]
pub(crate) struct MemoryTransport {
    pub(crate) outgoing: mpsc::Sender<Vec<u8>>,
    pub(crate) incoming: mpsc::Receiver<Vec<u8>>,
}

#[cfg(test)]
impl MemoryTransport {
    pub(crate) fn pair() -> (Self, Self) {
        let (client_tx, server_rx) = mpsc::channel(8);
        let (server_tx, client_rx) = mpsc::channel(8);
        (
            Self {
                outgoing: client_tx,
                incoming: client_rx,
            },
            Self {
                outgoing: server_tx,
                incoming: server_rx,
            },
        )
    }
}

pub(crate) mod file;

mod remote;
mod s3;
mod webdav;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::protocol::{Direction, SessionId};
use file::Slot;
use remote::{Remote, RemoteSlot};

/// Shared storage used by FileVPN session endpoints.
#[derive(Clone)]
pub struct Storage(Backend);

#[derive(Clone)]
enum Backend {
    File(Arc<PathBuf>),
    Remote(Arc<Remote>),
}

impl Storage {
    pub fn file(directory: impl Into<PathBuf>) -> Self {
        Self(Backend::File(Arc::new(directory.into())))
    }

    pub async fn s3(
        bucket: String,
        prefix: String,
        endpoint: Option<&str>,
        region: Option<String>,
        path_style: bool,
    ) -> io::Result<Self> {
        Self::s3_with_credentials(bucket, prefix, endpoint, region, path_style, None).await
    }

    pub async fn s3_with_credentials(
        bucket: String,
        prefix: String,
        endpoint: Option<&str>,
        region: Option<String>,
        path_style: bool,
        credentials: Option<aws_sdk_s3::config::Credentials>,
    ) -> io::Result<Self> {
        validate_prefix(&prefix)?;
        let s3 = s3::S3::new(bucket, prefix, endpoint, region, path_style, credentials).await?;
        Ok(Self(Backend::Remote(Arc::new(Remote::S3(s3)))))
    }

    pub async fn webdav(
        endpoint: &str,
        prefix: &str,
        credentials: Option<(String, String)>,
    ) -> io::Result<Self> {
        validate_prefix(prefix)?;
        let dav = webdav::WebDav::new(endpoint, prefix, credentials).await?;
        Ok(Self(Backend::Remote(Arc::new(Remote::WebDav(dav)))))
    }

    pub async fn initialize(&self) -> io::Result<()> {
        match &self.0 {
            Backend::File(root) => tokio::fs::create_dir_all(root.as_ref()).await,
            Backend::Remote(storage) => storage.validate().await,
        }
    }

    /// Validate a custom endpoint without contacting storage.
    pub fn validate_endpoint(endpoint: &str, webdav: bool) -> io::Result<()> {
        if webdav {
            remote::webdav_endpoint_url(endpoint)?;
        } else {
            remote::endpoint_url(endpoint)?;
        }
        Ok(())
    }

    /// Verify storage access by writing and removing a temporary object.
    pub async fn verify(&self) -> io::Result<()> {
        match &self.0 {
            Backend::File(root) => {
                let metadata = tokio::fs::metadata(root.as_ref()).await.map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("shared directory {}: {error}", root.display()),
                    )
                })?;
                if !metadata.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{} is not a directory", root.display()),
                    ));
                }
                let mut entries = tokio::fs::read_dir(root.as_ref()).await?;
                entries.next_entry().await?;
                drop(entries);

                let id = uuid::Uuid::new_v4();
                let temporary = root.join(format!(".filevpn-check-{id}.tmp"));
                let published = root.join(format!(".filevpn-check-{id}"));
                tokio::fs::write(&temporary, b"filevpn check").await?;
                match tokio::fs::rename(&temporary, &published).await {
                    Ok(()) => tokio::fs::remove_file(&published).await,
                    Err(error) => {
                        let _ = tokio::fs::remove_file(&temporary).await;
                        Err(error)
                    }
                }
            }
            Backend::Remote(storage) => storage.verify().await,
        }
    }

    pub(crate) async fn next_session(&self) -> io::Result<SessionId> {
        match &self.0 {
            Backend::File(root) => file::next_session(root).await,
            Backend::Remote(storage) => storage.next_session().await,
        }
    }

    pub(crate) async fn prepare(&self, session: SessionId) -> io::Result<()> {
        match &self.0 {
            Backend::File(root) => tokio::fs::create_dir(session_path(root, session)).await,
            Backend::Remote(storage) => storage.prepare(session).await,
        }
    }

    pub(crate) async fn publish(&self, session: SessionId) -> io::Result<()> {
        match &self.0 {
            Backend::File(root) => {
                tokio::fs::write(session_path(root, session).join("ready"), []).await
            }
            Backend::Remote(storage) => storage.publish(session).await,
        }
    }

    pub(crate) async fn cleanup(&self, session: SessionId) -> io::Result<()> {
        match &self.0 {
            Backend::File(root) => file::cleanup(root, session).await,
            Backend::Remote(storage) => storage.cleanup(session).await,
        }
    }

    pub(crate) fn slot(&self, session: SessionId, direction: Direction) -> TransportSlot {
        match &self.0 {
            Backend::File(root) => {
                TransportSlot::File(Slot::new(&session_path(root, session), session, direction))
            }
            Backend::Remote(storage) => {
                TransportSlot::Remote(RemoteSlot::new(Arc::clone(storage), session, direction))
            }
        }
    }
}

fn session_path(root: &Path, session: SessionId) -> PathBuf {
    root.join(session.0.to_string())
}

fn validate_prefix(prefix: &str) -> io::Result<()> {
    if prefix.is_empty()
        || prefix.len() > 128
        || !prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transport prefix must contain 1–128 ASCII letters, digits, hyphens, or underscores",
        ));
    }
    Ok(())
}

pub(crate) enum TransportSlot {
    File(Slot),
    Remote(RemoteSlot),
}

impl MessageSink for TransportSlot {
    async fn send(&mut self, message: Message) -> io::Result<()> {
        match self {
            Self::File(slot) => slot.send(message).await,
            Self::Remote(slot) => slot.send(message).await,
        }
    }

    async fn flush(&self) -> io::Result<()> {
        match self {
            Self::File(slot) => slot.flush().await,
            Self::Remote(slot) => slot.flush().await,
        }
    }
}

impl MessageSource for TransportSlot {
    async fn receive_with_wait(&mut self, wait: Option<Duration>) -> io::Result<Message> {
        match self {
            Self::File(slot) => slot.receive_with_wait(wait).await,
            Self::Remote(slot) => slot.receive_with_wait(wait).await,
        }
    }
}
