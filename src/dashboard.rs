use std::collections::BTreeMap;
use std::future::Future;
use std::io::{self, IsTerminal};
use std::time::{Duration, Instant};

use filevpn::monitor::{Monitor, Snapshot};
use filevpn::protocol;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table};

const REFRESH: Duration = Duration::from_millis(250);

struct RestoreTerminal;

#[derive(Default)]
struct View {
    offset: usize,
    top: bool,
}

impl Drop for RestoreTerminal {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

pub fn is_interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

pub async fn run(
    enabled: bool,
    title: &str,
    monitor: &Monitor,
    service: impl Future<Output = io::Result<()>>,
) -> io::Result<()> {
    if !enabled {
        return service.await;
    }
    if !is_interactive() {
        return Err(io::Error::other("TUI requires an interactive terminal"));
    }
    let _restore = RestoreTerminal;
    let mut terminal = ratatui::try_init()?;
    let mut refresh = tokio::time::interval(REFRESH);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut previous = Snapshot::default();
    let mut sampled_at = Instant::now();
    let mut view = View::default();
    tokio::pin!(service);

    loop {
        tokio::select! {
            result = &mut service => return result,
            _ = refresh.tick() => {
                if event::poll(Duration::ZERO)?
                    && let Event::Key(key) = event::read()?
                    && key.kind != KeyEventKind::Release
                {
                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                        KeyCode::Up => view.offset = view.offset.saturating_sub(1),
                        KeyCode::Down => view.offset += 1,
                        KeyCode::Tab => {
                            view.top = !view.top;
                            view.offset = 0;
                        }
                        _ => {}
                    }
                }
                let mut snapshot = monitor.snapshot();
                view.offset = view.offset.min(snapshot.connections.len().saturating_sub(1));
                let elapsed = sampled_at.elapsed().as_secs_f64().max(0.001);
                let rate = ((snapshot.bytes - previous.bytes) as f64 / elapsed) as u64;
                let previous_bytes: BTreeMap<_, _> = previous.connections.iter()
                    .map(|connection| (connection.id, connection.bytes))
                    .collect();
                if view.top {
                    snapshot.connections.sort_by_key(|connection| std::cmp::Reverse(connection.bytes));
                }
                terminal.draw(|frame| {
                    render(frame, title, &snapshot, &previous_bytes, elapsed, rate, &view);
                })?;
                previous = snapshot;
                sampled_at = Instant::now();
            }
        }
    }
}

fn render(
    frame: &mut Frame<'_>,
    title: &str,
    snapshot: &Snapshot,
    previous_bytes: &BTreeMap<u64, u64>,
    elapsed: f64,
    rate: u64,
    view: &View,
) {
    let [heading, totals, connections, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(2),
    ])
    .areas(frame.area());
    let accent = Style::default().fg(Color::Cyan);
    frame.render_widget(
        Paragraph::new(title).block(
            Block::default()
                .title(format!(" FileVPN · wire v{} ", protocol::VERSION))
                .title_style(accent.add_modifier(Modifier::BOLD))
                .borders(Borders::ALL),
        ),
        heading,
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!(" {} active", snapshot.active), accent),
            Span::raw(format!(
                "   {} total   {} relayed   {}/s",
                snapshot.total,
                size(snapshot.bytes),
                size(rate)
            )),
        ])),
        totals,
    );
    let rows = snapshot
        .connections
        .iter()
        .skip(view.offset)
        .take(connections.height as usize)
        .map(|connection| {
            let throughput = if connection.status == "Open" {
                let before = previous_bytes.get(&connection.id).copied().unwrap_or(0);
                format!(
                    "{}/s",
                    size((connection.bytes.saturating_sub(before) as f64 / elapsed) as u64)
                )
            } else {
                "—".into()
            };
            let setup = connection.setup.map_or_else(
                || "—".into(),
                |duration| format!("{} ms", duration.as_millis()),
            );
            let style = match connection.status {
                "Open" => Style::default().fg(Color::Green),
                "Failed" => Style::default().fg(Color::LightRed),
                _ => Style::default(),
            };
            Row::new([
                connection.destination.clone(),
                connection.route.into(),
                connection.protocol.into(),
                connection.status.into(),
                setup,
                size(connection.bytes),
                throughput,
            ])
            .style(style)
        });
    frame.render_widget(
        Table::new(
            rows,
            [
                Constraint::Fill(1),
                Constraint::Length(6),
                Constraint::Length(14),
                Constraint::Length(7),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(11),
            ],
        )
        .header(
            Row::new([
                "Destination",
                "Route",
                "Protocol",
                "Status",
                "Connect",
                "Payload",
                "Rate",
            ])
            .style(accent),
        )
        .block(
            Block::default()
                .title(if view.top {
                    " Top by payload "
                } else {
                    " Active and recent connections "
                })
                .borders(Borders::ALL),
        ),
        connections,
    );
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(snapshot.last_event.as_str()),
            Line::styled(" ↑/↓ Scroll   Tab Sort   Q Quit", accent),
        ]),
        footer,
    );
}

fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 || unit == "TiB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.0;
    }
    unreachable!()
}
