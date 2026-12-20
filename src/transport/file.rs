use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::fs::{self, File};
use tokio::io::AsyncReadExt;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::{MessageSink, MessageSource};
use crate::protocol::{Direction, Frame, MAX_FRAME_LEN, Message, SessionId};

pub(crate) const POLL: Duration = Duration::from_millis(10);
const IO_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct Slot {
    path: PathBuf,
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
            path: directory.join(name),
            session,
            direction,
            sequence: 0,
        }
    }
}

impl MessageSink for Slot {
    async fn send(&mut self, message: Message) -> io::Result<()> {
        self.flush().await?;
        let frame = Frame {
            session: self.session,
            direction: self.direction,
            sequence: self.sequence,
            message,
        };
        let bytes = frame.encode().map_err(invalid_data)?;
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, bytes).await?;
        fs::rename(temporary, &self.path).await?;
        self.sequence += 1;
        Ok(())
    }

    async fn flush(&self) -> io::Result<()> {
        timeout(IO_TIMEOUT, async {
            while fs::try_exists(&self.path).await? {
                sleep(POLL).await;
            }
            Ok(())
        })
        .await?
    }
}

impl MessageSource for Slot {
    async fn receive_with_wait(&mut self, wait: Option<Duration>) -> io::Result<Message> {
        let open = async {
            loop {
                match File::open(&self.path).await {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        let directory = self.path.parent().expect("slot has a session directory");
                        if !fs::try_exists(directory).await? {
                            return Err(io::Error::new(
                                io::ErrorKind::BrokenPipe,
                                "session directory closed",
                            ));
                        }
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
        fs::remove_file(&self.path).await?;
        self.sequence += 1;
        Ok(frame.message)
    }
}

pub(crate) async fn next_session(root: &Path) -> io::Result<SessionId> {
    loop {
        let mut entries = fs::read_dir(root).await?;
        while let Some(entry) = entries.next_entry().await? {
            let Ok(id) = Uuid::try_parse(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            if entry.file_name() != id.hyphenated().to_string().as_str()
                || !entry.file_type().await?.is_dir()
            {
                continue;
            }
            let directory = entry.path();
            match fs::remove_file(directory.join("ready")).await {
                Ok(()) => return Ok(SessionId(id)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        sleep(POLL).await;
    }
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
