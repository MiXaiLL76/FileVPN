use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HISTORY_LIMIT: usize = 100;

#[derive(Clone, Default)]
pub struct Monitor {
    log: Option<Arc<Mutex<File>>>,
    stats: Option<Arc<Mutex<Stats>>>,
}

#[derive(Clone)]
pub struct ConnectionInfo {
    pub id: u64,
    pub destination: String,
    pub protocol: &'static str,
    pub route: &'static str,
    pub status: &'static str,
    pub setup: Option<Duration>,
    pub bytes: u64,
}

#[derive(Default)]
struct Stats {
    total: u64,
    bytes: u64,
    active: BTreeMap<u64, ConnectionInfo>,
    recent: VecDeque<ConnectionInfo>,
    last_event: String,
}

#[derive(Default)]
pub struct Snapshot {
    pub active: usize,
    pub total: u64,
    pub bytes: u64,
    pub connections: Vec<ConnectionInfo>,
    pub last_event: String,
}

impl Monitor {
    pub fn new(path: &Path, dashboard: bool) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            log: Some(Arc::new(Mutex::new(file))),
            stats: dashboard.then(Default::default),
        })
    }

    pub fn log(&self, message: fmt::Arguments<'_>) {
        let error = self.log.as_ref().and_then(|file| {
            let age = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            writeln!(
                file.lock().expect("log lock"),
                "[{}.{:03} UTC epoch] {message}",
                age.as_secs(),
                age.subsec_millis()
            )
            .err()
        });
        if let Some(stats) = &self.stats {
            stats.lock().expect("stats lock").last_event = match error {
                Some(error) => format!("Log write failed: {error}"),
                None => message.to_string(),
            };
        } else {
            eprintln!("{message}");
            if let Some(error) = error {
                eprintln!("filevpn: log write failed: {error}");
            }
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let Some(stats) = &self.stats else {
            return Snapshot::default();
        };
        let stats = stats.lock().expect("stats lock");
        Snapshot {
            active: stats.active.len(),
            total: stats.total,
            bytes: stats.bytes,
            connections: stats
                .active
                .values()
                .rev()
                .chain(&stats.recent)
                .cloned()
                .collect(),
            last_event: stats.last_event.clone(),
        }
    }

    pub(crate) fn connection(&self, protocol: &'static str) -> Connection {
        let tracked = self.stats.as_ref().map(|stats| {
            let mut state = stats.lock().expect("stats lock");
            state.total += 1;
            let id = state.total;
            state.active.insert(
                id,
                ConnectionInfo {
                    id,
                    destination: String::new(),
                    protocol,
                    route: "—",
                    status: "Opening",
                    setup: None,
                    bytes: 0,
                },
            );
            (Arc::clone(stats), id)
        });
        Connection {
            tracked,
            started: Instant::now(),
        }
    }
}

pub(crate) struct Connection {
    tracked: Option<(Arc<Mutex<Stats>>, u64)>,
    started: Instant,
}

impl Connection {
    fn update(&self, update: impl FnOnce(&mut ConnectionInfo)) {
        if let Some((stats, id)) = &self.tracked {
            update(
                stats
                    .lock()
                    .expect("stats lock")
                    .active
                    .get_mut(id)
                    .expect("active connection"),
            );
        }
    }

    pub(crate) fn destination(&self, destination: impl fmt::Display) {
        self.update(|info| info.destination = destination.to_string());
    }

    pub(crate) fn route(&self, route: &'static str) {
        self.update(|info| info.route = route);
    }

    pub(crate) fn connected(&self) {
        self.update(|info| {
            info.status = "Open";
            info.setup = Some(self.started.elapsed());
        });
    }

    pub(crate) fn failed(&self) {
        self.update(|info| {
            // A tunnel that was already open has transferred application data;
            // a later reset or timeout closes it rather than failing the setup.
            if info.status != "Open" {
                info.status = "Failed";
            }
        });
    }

    pub(crate) fn record(&self, bytes: usize) {
        if let Some((stats, id)) = &self.tracked {
            let mut stats = stats.lock().expect("stats lock");
            stats.bytes += bytes as u64;
            stats.active.get_mut(id).expect("active connection").bytes += bytes as u64;
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some((stats, id)) = &self.tracked {
            let mut stats = stats.lock().expect("stats lock");
            let mut info = stats.active.remove(id).expect("active connection");
            info.status = if info.status == "Open" {
                "Closed"
            } else {
                "Failed"
            };
            stats.recent.push_front(info);
            stats.recent.truncate(HISTORY_LIMIT);
        }
    }
}
