use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::fs::{self, File};
use tokio::io::AsyncReadExt;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

use super::{MessageSink, MessageSource};
use crate::protocol::{Direction, Frame, MAX_FRAME_LEN, Message, SessionId};

pub(crate) const POLL: Duration = Duration::from_millis(10);
const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// SMB and antivirus scanners may briefly deny access while the other endpoint
/// renames, opens, or removes a frame file. Retry those transient races instead
/// of aborting an active tunnel.
const TRANSIENT_RETRY: Duration = Duration::from_secs(5);

fn is_transient(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
}

fn is_cleanup_transient(error: &io::Error) -> bool {
    is_transient(error)
        || matches!(
            error.raw_os_error(),
            // Windows: sharing violation, access denied, path not found,
            // directory not empty while the peer is still removing a frame.
            Some(3 | 5 | 32 | 145)
        )
}

fn session_closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "session directory closed")
}

macro_rules! retry_transient {
    ($operation:expr) => {
        retry_transient!($operation, is_transient)
    };
    ($operation:expr, $retry:expr) => {{
        let deadline = Instant::now() + TRANSIENT_RETRY;
        loop {
            match $operation.await {
                Ok(value) => break Ok(value),
                Err(error) if $retry(&error) && Instant::now() < deadline => {
                    sleep(POLL).await;
                }
                Err(error) => break Err(error),
            }
        }
    }};
}

pub(crate) struct Slot {
    directory: PathBuf,
    name: &'static str,
    session: SessionId,
    direction: Direction,
    sequence: u64,
}

impl Slot {
    pub(crate) fn new(directory: &Path, session: SessionId, direction: Direction) -> Self {
        let name = match direction {
            Direction::ToServer => "to-server",
            Direction::ToClient => "to-client",
        };
        Self {
            directory: directory.to_owned(),
            name,
            session,
            direction,
            sequence: 0,
        }
    }

    fn frame_path(&self, sequence: u64) -> PathBuf {
        self.directory.join(format!("{}.{sequence}", self.name))
    }

    fn temporary_path(&self, sequence: u64) -> PathBuf {
        self.directory.join(format!("{}.{sequence}.tmp", self.name))
    }

    async fn directory_exists(&self) -> io::Result<bool> {
        match retry_transient!(fs::try_exists(&self.directory)) {
            Ok(exists) => Ok(exists),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(true),
            Err(error) => Err(error),
        }
    }
}

impl MessageSink for Slot {
    async fn send(&mut self, message: Message) -> io::Result<()> {
        // Wait until the peer consumed the previous frame before publishing the next one.
        self.flush().await?;
        let frame = Frame {
            session: self.session,
            direction: self.direction,
            sequence: self.sequence,
            message,
        };
        let bytes = frame.encode().map_err(invalid_data)?;
        let temporary = self.temporary_path(self.sequence);
        let written = retry_transient!(fs::write(&temporary, &bytes));
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary).await;
            return Err(map_missing_directory(self, error).await);
        }
        let published = self.frame_path(self.sequence);
        let renamed = retry_transient!(fs::rename(&temporary, &published));
        if let Err(error) = renamed {
            let _ = fs::remove_file(&temporary).await;
            return Err(map_missing_directory(self, error).await);
        }
        self.sequence += 1;
        Ok(())
    }

    async fn flush(&self) -> io::Result<()> {
        let Some(previous) = self.sequence.checked_sub(1) else {
            return Ok(());
        };
        let path = self.frame_path(previous);
        timeout(IO_TIMEOUT, async {
            loop {
                if !self.directory_exists().await? {
                    return Err(session_closed());
                }
                match retry_transient!(fs::try_exists(&path)) {
                    Ok(false) => return Ok(()),
                    Ok(true) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                    Err(error) => return Err(error),
                }
                sleep(POLL).await;
            }
        })
        .await?
    }
}

async fn map_missing_directory(slot: &Slot, error: io::Error) -> io::Error {
    if matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) && !slot.directory_exists().await.unwrap_or(true)
    {
        return session_closed();
    }
    error
}

impl MessageSource for Slot {
    async fn receive_with_wait(&mut self, wait: Option<Duration>) -> io::Result<Message> {
        let path = self.frame_path(self.sequence);
        let open = async {
            loop {
                if !self.directory_exists().await? {
                    return Err(session_closed());
                }
                match File::open(&path).await {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => sleep(POLL).await,
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        sleep(POLL).await;
                    }
                    result => return result,
                }
            }
        };
        let file = match wait {
            Some(wait) => timeout(wait, open).await??,
            None => open.await?,
        };

        let mut reader = file.take((MAX_FRAME_LEN + 1) as u64);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        drop(reader);
        let frame = Frame::decode(&bytes).map_err(invalid_data)?;
        if frame.session != self.session
            || frame.direction != self.direction
            || frame.sequence != self.sequence
        {
            return Err(invalid_data("unexpected session, direction, or sequence"));
        }
        match retry_transient!(fs::remove_file(&path)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        self.sequence += 1;
        Ok(frame.message)
    }
}

pub(crate) async fn next_session(root: &Path) -> io::Result<SessionId> {
    loop {
        let mut entries = match retry_transient!(fs::read_dir(root)) {
            Ok(entries) => entries,
            Err(error) if is_transient(&error) => {
                sleep(POLL).await;
                continue;
            }
            Err(error) => return Err(error),
        };
        loop {
            let entry = match entries.next_entry().await {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(error) if is_transient(&error) => break,
                Err(error) => return Err(error),
            };
            let Ok(id) = Uuid::try_parse(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            if entry.file_name() != id.hyphenated().to_string().as_str() {
                continue;
            }
            let is_directory = match retry_transient!(entry.file_type()) {
                Ok(file_type) => file_type.is_dir(),
                Err(error) if is_transient(&error) => continue,
                Err(error) => return Err(error),
            };
            if !is_directory {
                continue;
            }
            let directory = entry.path();
            match fs::remove_file(directory.join("ready")).await {
                Ok(()) => return Ok(SessionId(id)),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        sleep(POLL).await;
    }
}

pub(crate) async fn cleanup(root: &Path, session: SessionId) -> io::Result<()> {
    let directory = root.join(session.0.hyphenated().to_string());
    match retry_transient!(fs::remove_dir_all(&directory), is_cleanup_transient) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
